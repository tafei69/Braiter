use crate::ast::{Expr, MatchArm, MatchPattern, Stmt, TypeName};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

type ModuleCacheKey = (PathBuf, u64);
static MODULE_PARSE_CACHE: OnceLock<Mutex<HashMap<ModuleCacheKey, Vec<Stmt>>>> = OnceLock::new();

fn fnv1a_hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn cache() -> &'static Mutex<HashMap<ModuleCacheKey, Vec<Stmt>>> {
    MODULE_PARSE_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn parse_module_cached(full: &Path, doc_type: crate::token::DocType) -> Result<Vec<Stmt>, Vec<String>> {
    let canon = fs::canonicalize(full).unwrap_or_else(|_| full.to_path_buf());
    let raw_src = fs::read_to_string(full).map_err(|e| {
        vec![format!("Module error: failed to read '{}': {e}", full.display())]
    })?;
    let hash = fnv1a_hash(&raw_src);
    if let Some(cached) = cache().lock().unwrap_or_else(|e| e.into_inner()).get(&(canon.clone(), hash)) {
        return Ok(cached.clone());
    }
    let wrapped = if raw_src.trim_start().starts_with("<!DOCTYPE") {
        raw_src
    } else {
        format!("<!DOCTYPE {}>\n{raw_src}", doc_type.as_str())
    };
    let tokens = crate::lexer::tokenize(&wrapped).map_err(|e| {
        vec![format!("In module '{}': {e}", full.display())]
    })?;
    let partial = crate::parser::parse(&tokens).map_err(|e| {
        vec![format!("In module '{}': {e}", full.display())]
    })?;
    cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert((canon, hash), partial.stmts.clone());
    Ok(partial.stmts)
}

fn decl_name(stmt: &Stmt) -> Option<String> {
    match stmt {
        Stmt::Pub(inner) => decl_name(inner),
        Stmt::FuncDecl { name, .. }
        | Stmt::TypeDecl { name, .. }
        | Stmt::EnumDecl { name, .. }
        | Stmt::VarDecl { name, .. }
        | Stmt::ListDecl { name, .. }
        | Stmt::MapDecl { name, .. } => Some(name.clone()),
        _ => None,
    }
}

fn mangle_mod(alias: &str, name: &str) -> String {
    format!("__mod_{alias}__{name}")
}

fn rewrite_type_ns(ty: TypeName, map: &HashMap<String, String>) -> TypeName {
    match ty {
        TypeName::Custom(n) => {
            if let Some(m) = map.get(&n) {
                TypeName::Custom(m.clone())
            } else {
                TypeName::Custom(n)
            }
        }
        TypeName::List(i) => TypeName::List(Box::new(rewrite_type_ns(*i, map))),
        TypeName::Map(i) => TypeName::Map(Box::new(rewrite_type_ns(*i, map))),
        TypeName::Optional(i) => TypeName::Optional(Box::new(rewrite_type_ns(*i, map))),
        TypeName::Weak(i) => TypeName::Weak(Box::new(rewrite_type_ns(*i, map))),
        TypeName::Generic(b, args) => TypeName::Generic(
            map.get(&b).cloned().unwrap_or(b),
            args.into_iter().map(|a| rewrite_type_ns(a, map)).collect(),
        ),
        TypeName::Func(ps, r) => TypeName::Func(
            ps.into_iter().map(|p| rewrite_type_ns(p, map)).collect(),
            Box::new(rewrite_type_ns(*r, map)),
        ),
        other => other,
    }
}

fn rewrite_expr_ns(expr: Expr, map: &HashMap<String, String>, locals: &HashSet<String>) -> Expr {
    match expr {
        Expr::Ident(n) => {
            if !locals.contains(&n) {
                if let Some(m) = map.get(&n) {
                    return Expr::Ident(m.clone());
                }
            }
            Expr::Ident(n)
        }
        Expr::Str(s) if s.contains('{') => {
            // Rewrite `{sym}` references inside string interpolations when referencing module-private/mangled symbols
            let mut out = String::with_capacity(s.len());
            let mut chars = s.chars();
            while let Some(c) = chars.next() {
                if c == '{' {
                    let mut depth = 1usize;
                    let mut seg = String::new();
                    for ic in chars.by_ref() {
                        if ic == '{' {
                            depth += 1;
                            seg.push(ic);
                        } else if ic == '}' {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                            seg.push(ic);
                        } else {
                            seg.push(ic);
                        }
                    }
                    let mut replaced = seg.clone();
                    for (orig, mangled) in map {
                        if !locals.contains(orig) && replaced.contains(orig.as_str()) {
                            replaced = replace_ident_word(&replaced, orig, mangled);
                        }
                    }
                    out.push('{');
                    out.push_str(&replaced);
                    out.push('}');
                } else {
                    out.push(c);
                }
            }
            Expr::Str(out)
        }
        Expr::Binary { left, op, right } => Expr::Binary {
            left: Box::new(rewrite_expr_ns(*left, map, locals)),
            op,
            right: Box::new(rewrite_expr_ns(*right, map, locals)),
        },
        Expr::Unary { op, operand } => Expr::Unary {
            op,
            operand: Box::new(rewrite_expr_ns(*operand, map, locals)),
        },
        Expr::Weak(inner) => Expr::Weak(Box::new(rewrite_expr_ns(*inner, map, locals))),
        Expr::Await(inner) => Expr::Await(Box::new(rewrite_expr_ns(*inner, map, locals))),
        Expr::Spawn(inner) => Expr::Spawn(Box::new(rewrite_expr_ns(*inner, map, locals))),
        Expr::Member { object, name } => Expr::Member {
            object: Box::new(rewrite_expr_ns(*object, map, locals)),
            name,
        },
        Expr::Index { object, index } => Expr::Index {
            object: Box::new(rewrite_expr_ns(*object, map, locals)),
            index: Box::new(rewrite_expr_ns(*index, map, locals)),
        },
        Expr::Call { callee, type_args, args } => Expr::Call {
            callee: Box::new(rewrite_expr_ns(*callee, map, locals)),
            type_args: type_args.into_iter().map(|t| rewrite_type_ns(t, map)).collect(),
            args: args
                .into_iter()
                .map(|a| crate::ast::CallArg {
                    name: a.name,
                    value: rewrite_expr_ns(a.value, map, locals),
                })
                .collect(),
        },
        Expr::Ternary { cond, then_expr, else_expr } => Expr::Ternary {
            cond: Box::new(rewrite_expr_ns(*cond, map, locals)),
            then_expr: Box::new(rewrite_expr_ns(*then_expr, map, locals)),
            else_expr: Box::new(rewrite_expr_ns(*else_expr, map, locals)),
        },
        Expr::ListLiteral(items) => {
            Expr::ListLiteral(items.into_iter().map(|e| rewrite_expr_ns(e, map, locals)).collect())
        }
        Expr::ObjectLiteral(pairs) => Expr::ObjectLiteral(
            pairs
                .into_iter()
                .map(|(k, v)| (k, rewrite_expr_ns(v, map, locals)))
                .collect(),
        ),
        Expr::ArrowFn { params, body, span } => {
            let mut l2 = locals.clone();
            for p in &params { l2.insert(p.clone()); }
            Expr::ArrowFn {
                params,
                body: Box::new(rewrite_expr_ns(*body, map, &l2)),
                span,
            }
        }
        Expr::Closure { params, ret_ty, body, span } => {
            let mut l2 = locals.clone();
            let params = params
                .into_iter()
                .map(|(n, t)| {
                    l2.insert(n.clone());
                    (n, t.map(|x| rewrite_type_ns(x, map)))
                })
                .collect();
            let body = body.into_iter().map(|s| rewrite_stmt_ns(s, map, &mut l2)).collect();
            Expr::Closure {
                params,
                ret_ty: ret_ty.map(|x| rewrite_type_ns(x, map)),
                body,
                span,
            }
        }
        other => other,
    }
}

fn replace_ident_word(input: &str, needle: &str, replacement: &str) -> String {
    let is_id = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let nchars: Vec<char> = needle.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if i + nchars.len() <= chars.len() && chars[i..i + nchars.len()] == nchars[..] {
            let prev_ok = i == 0 || !is_id(chars[i - 1]);
            let next_ok = i + nchars.len() == chars.len() || !is_id(chars[i + nchars.len()]);
            if prev_ok && next_ok {
                out.push_str(replacement);
                i += nchars.len();
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn rewrite_stmt_ns(stmt: Stmt, map: &HashMap<String, String>, locals: &mut HashSet<String>) -> Stmt {
    match stmt {
        Stmt::Pub(inner) => rewrite_stmt_ns(*inner, map, locals),
        Stmt::VarDecl { is_const, name, ty, init, span } => {
            let new_init = init.map(|e| rewrite_expr_ns(e, map, locals));
            let new_name = if locals.is_empty() {
                map.get(&name).cloned().unwrap_or_else(|| name.clone())
            } else {
                locals.insert(name.clone());
                name
            };
            Stmt::VarDecl {
                is_const,
                name: new_name,
                ty: ty.map(|t| rewrite_type_ns(t, map)),
                init: new_init,
                span,
            }
        }
        Stmt::ListDecl { name, elem_ty, init, span } => {
            let new_init = init.into_iter().map(|e| rewrite_expr_ns(e, map, locals)).collect();
            let new_name = if locals.is_empty() {
                map.get(&name).cloned().unwrap_or_else(|| name.clone())
            } else {
                locals.insert(name.clone());
                name
            };
            Stmt::ListDecl {
                name: new_name,
                elem_ty: rewrite_type_ns(elem_ty, map),
                init: new_init,
                span,
            }
        }
        Stmt::MapDecl { name, val_ty, init, span } => {
            let new_init = init
                .into_iter()
                .map(|(k, v)| (rewrite_expr_ns(k, map, locals), rewrite_expr_ns(v, map, locals)))
                .collect();
            let new_name = if locals.is_empty() {
                map.get(&name).cloned().unwrap_or_else(|| name.clone())
            } else {
                locals.insert(name.clone());
                name
            };
            Stmt::MapDecl {
                name: new_name,
                val_ty: rewrite_type_ns(val_ty, map),
                init: new_init,
                span,
            }
        }
        Stmt::FuncDecl { name, type_params, params, ret_ty, body, span } => {
            let new_name = map.get(&name).cloned().unwrap_or(name);
            let mut inner_locals = locals.clone();
            inner_locals.insert("this".to_string());
            let new_params = params
                .into_iter()
                .map(|(pn, pt, pd)| {
                    inner_locals.insert(pn.clone());
                    (
                        pn,
                        pt.map(|t| rewrite_type_ns(t, map)),
                        pd.map(|e| rewrite_expr_ns(e, map, &inner_locals)),
                    )
                })
                .collect();
            let new_body = body
                .into_iter()
                .map(|s| rewrite_stmt_ns(s, map, &mut inner_locals))
                .collect();
            Stmt::FuncDecl {
                name: new_name,
                type_params,
                params: new_params,
                ret_ty: ret_ty.map(|t| rewrite_type_ns(t, map)),
                body: new_body,
                span,
            }
        }
        Stmt::TypeDecl { name, type_params, fields, span } => Stmt::TypeDecl {
            name: map.get(&name).cloned().unwrap_or(name),
            type_params,
            fields: fields.into_iter().map(|(fn_, ft)| (fn_, rewrite_type_ns(ft, map))).collect(),
            span,
        },
        Stmt::EnumDecl { name, type_params, variants, span } => Stmt::EnumDecl {
            name: map.get(&name).cloned().unwrap_or(name),
            type_params,
            variants: variants
                .into_iter()
                .map(|v| crate::ast::EnumVariant {
                    name: v.name,
                    fields: v.fields.into_iter().map(|(fn_, ft)| (fn_, rewrite_type_ns(ft, map))).collect(),
                })
                .collect(),
            span,
        },
        Stmt::ExtendDecl { type_name, type_params, methods, span } => Stmt::ExtendDecl {
            type_name: map.get(&type_name).cloned().unwrap_or(type_name),
            type_params,
            methods: methods
                .into_iter()
                .map(|m| {
                    // Do NOT mangle method names; only rewrite bodies and types
                    if let Stmt::FuncDecl { name, type_params: tp, params, ret_ty, body, span: ms } = m {
                        let mut il = locals.clone();
                        il.insert("this".to_string());
                        let new_params = params
                            .into_iter()
                            .map(|(pn, pt, pd)| {
                                il.insert(pn.clone());
                                (pn, pt.map(|t| rewrite_type_ns(t, map)), pd.map(|e| rewrite_expr_ns(e, map, &il)))
                            })
                            .collect();
                        let new_body = body.into_iter().map(|s| rewrite_stmt_ns(s, map, &mut il)).collect();
                        Stmt::FuncDecl {
                            name,
                            type_params: tp,
                            params: new_params,
                            ret_ty: ret_ty.map(|t| rewrite_type_ns(t, map)),
                            body: new_body,
                            span: ms,
                        }
                    } else {
                        m
                    }
                })
                .collect(),
            span,
        },
        Stmt::Assign { name, op, value, span } => {
            let new_name = if !locals.contains(&name) {
                map.get(&name).cloned().unwrap_or(name)
            } else {
                name
            };
            Stmt::Assign { name: new_name, op, value: rewrite_expr_ns(value, map, locals), span }
        }
        Stmt::FieldAssign { object, field, op, value, span } => Stmt::FieldAssign {
            object,
            field,
            op,
            value: rewrite_expr_ns(value, map, locals),
            span,
        },
        Stmt::ChainFieldAssign { target, field, op, value, span } => Stmt::ChainFieldAssign {
            target: rewrite_expr_ns(target, map, locals),
            field,
            op,
            value: rewrite_expr_ns(value, map, locals),
            span,
        },
        Stmt::IndexAssign { name, index, value, span } => Stmt::IndexAssign {
            name,
            index: rewrite_expr_ns(index, map, locals),
            value: rewrite_expr_ns(value, map, locals),
            span,
        },
        Stmt::ChainIndexAssign { target, index, value, span } => Stmt::ChainIndexAssign {
            target: rewrite_expr_ns(target, map, locals),
            index: rewrite_expr_ns(index, map, locals),
            value: rewrite_expr_ns(value, map, locals),
            span,
        },
        Stmt::If { cond, then_body, else_body, span } => {
            let mut tl = locals.clone();
            let mut el = locals.clone();
            Stmt::If {
                cond: rewrite_expr_ns(cond, map, locals),
                then_body: then_body.into_iter().map(|s| rewrite_stmt_ns(s, map, &mut tl)).collect(),
                else_body: else_body.into_iter().map(|s| rewrite_stmt_ns(s, map, &mut el)).collect(),
                span,
            }
        }
        Stmt::Match { subject, arms, span } => Stmt::Match {
            subject: rewrite_expr_ns(subject, map, locals),
            arms: arms
                .into_iter()
                .map(|a| {
                    let mut al = locals.clone();
                    let pat = match a.pattern {
                        MatchPattern::Expr(e) => MatchPattern::Expr(rewrite_expr_ns(e, map, locals)),
                        MatchPattern::Variant { enum_name, variant, bindings } => {
                            for b in &bindings { al.insert(b.clone()); }
                            MatchPattern::Variant {
                                enum_name: enum_name.map(|en| map.get(&en).cloned().unwrap_or(en)),
                                variant,
                                bindings,
                            }
                        }
                        MatchPattern::Wildcard => MatchPattern::Wildcard,
                    };
                    MatchArm {
                        pattern: pat,
                        body: a.body.into_iter().map(|s| rewrite_stmt_ns(s, map, &mut al)).collect(),
                    }
                })
                .collect(),
            span,
        },
        Stmt::ForRange { var, start, end, step, body, span } => {
            let mut bl = locals.clone();
            bl.insert(var.clone());
            Stmt::ForRange {
                var,
                start: rewrite_expr_ns(start, map, locals),
                end: rewrite_expr_ns(end, map, locals),
                step: rewrite_expr_ns(step, map, locals),
                body: body.into_iter().map(|s| rewrite_stmt_ns(s, map, &mut bl)).collect(),
                span,
            }
        }
        Stmt::ForIn { var, iter, body, span } => {
            let mut bl = locals.clone();
            bl.insert(var.clone());
            Stmt::ForIn {
                var,
                iter: rewrite_expr_ns(iter, map, locals),
                body: body.into_iter().map(|s| rewrite_stmt_ns(s, map, &mut bl)).collect(),
                span,
            }
        }
        Stmt::While { cond, body, span } => {
            let mut bl = locals.clone();
            Stmt::While {
                cond: rewrite_expr_ns(cond, map, locals),
                body: body.into_iter().map(|s| rewrite_stmt_ns(s, map, &mut bl)).collect(),
                span,
            }
        }
        Stmt::Loop { body, span } => {
            let mut bl = locals.clone();
            Stmt::Loop {
                body: body.into_iter().map(|s| rewrite_stmt_ns(s, map, &mut bl)).collect(),
                span,
            }
        }
        Stmt::TryCatch { try_body, catch_var, catch_body, finally_body, span } => {
            let mut tl = locals.clone();
            let mut cl = locals.clone();
            if let Some(ref cv) = catch_var { cl.insert(cv.clone()); }
            let mut fl = locals.clone();
            Stmt::TryCatch {
                try_body: try_body.into_iter().map(|s| rewrite_stmt_ns(s, map, &mut tl)).collect(),
                catch_var,
                catch_body: catch_body.into_iter().map(|s| rewrite_stmt_ns(s, map, &mut cl)).collect(),
                finally_body: finally_body.into_iter().map(|s| rewrite_stmt_ns(s, map, &mut fl)).collect(),
                span,
            }
        }
        Stmt::Return(e, span) => Stmt::Return(e.map(|x| rewrite_expr_ns(x, map, locals)), span),
        Stmt::Throw { value, span } => Stmt::Throw { value: rewrite_expr_ns(value, map, locals), span },
        Stmt::Expr(e, span) => Stmt::Expr(rewrite_expr_ns(e, map, locals), span),
        other => other,
    }
}

struct ModExports {
    pub_names: HashSet<String>,
    all_names: HashSet<String>,
}

fn qualify_type(ty: TypeName, ns: &HashMap<String, ModExports>, span: crate::token::Span, errs: &mut Vec<String>) -> TypeName {
    match ty {
        TypeName::Custom(n) => {
            if let Some((alias, sym)) = n.split_once('.') {
                if let Some(exp) = ns.get(alias) {
                    if exp.pub_names.contains(sym) {
                        return TypeName::Custom(mangle_mod(alias, sym));
                    } else if exp.all_names.contains(sym) {
                        errs.push(format!(
                            "Visibility error at {}:{}: '{}' in module '{}' is private (mark it with 'pub' to export)",
                            span.line, span.col, sym, alias
                        ));
                    }
                }
            }
            TypeName::Custom(n)
        }
        TypeName::List(i) => TypeName::List(Box::new(qualify_type(*i, ns, span, errs))),
        TypeName::Map(i) => TypeName::Map(Box::new(qualify_type(*i, ns, span, errs))),
        TypeName::Optional(i) => TypeName::Optional(Box::new(qualify_type(*i, ns, span, errs))),
        TypeName::Weak(i) => TypeName::Weak(Box::new(qualify_type(*i, ns, span, errs))),
        TypeName::Generic(b, args) => {
            let nb = if let Some((alias, sym)) = b.split_once('.') {
                if let Some(exp) = ns.get(alias) {
                    if exp.pub_names.contains(sym) {
                        mangle_mod(alias, sym)
                    } else {
                        if exp.all_names.contains(sym) {
                            errs.push(format!(
                                "Visibility error at {}:{}: '{}' in module '{}' is private (mark it with 'pub' to export)",
                                span.line, span.col, sym, alias
                            ));
                        }
                        b
                    }
                } else { b }
            } else { b };
            TypeName::Generic(nb, args.into_iter().map(|a| qualify_type(a, ns, span, errs)).collect())
        }
        TypeName::Func(ps, r) => TypeName::Func(
            ps.into_iter().map(|p| qualify_type(p, ns, span, errs)).collect(),
            Box::new(qualify_type(*r, ns, span, errs)),
        ),
        other => other,
    }
}

fn qualify_expr(expr: Expr, ns: &HashMap<String, ModExports>, span: crate::token::Span, errs: &mut Vec<String>) -> Expr {
    match expr {
        Expr::Member { object, name } => {
            if let Expr::Ident(ref alias) = *object {
                if let Some(exp) = ns.get(alias) {
                    if exp.pub_names.contains(&name) {
                        return Expr::Ident(mangle_mod(alias, &name));
                    } else {
                        let kind = if exp.all_names.contains(&name) { "private (mark it with 'pub' to export)" } else { "not found" };
                        errs.push(format!(
                            "Visibility error at {}:{}: '{}' in module '{}' is {}",
                            span.line, span.col, name, alias, kind
                        ));
                        return Expr::Ident(mangle_mod(alias, &name));
                    }
                }
            }
            Expr::Member {
                object: Box::new(qualify_expr(*object, ns, span, errs)),
                name,
            }
        }
        Expr::Str(s) if s.contains('{') => {
            let mut out = String::with_capacity(s.len());
            let mut chars = s.chars();
            while let Some(c) = chars.next() {
                if c == '{' {
                    let mut depth = 1usize;
                    let mut seg = String::new();
                    for ic in chars.by_ref() {
                        if ic == '{' { depth += 1; seg.push(ic); }
                        else if ic == '}' { depth -= 1; if depth == 0 { break; } seg.push(ic); }
                        else { seg.push(ic); }
                    }
                    let mut replaced = seg;
                    for (alias, exp) in ns {
                        let prefix = format!("{alias}.");
                        if replaced.contains(&prefix) {
                            for sym in &exp.all_names {
                                let pat = format!("{alias}.{sym}");
                                if replaced.contains(&pat) {
                                    if exp.pub_names.contains(sym) {
                                        replaced = replaced.replace(&pat, &mangle_mod(alias, sym));
                                    } else {
                                        errs.push(format!(
                                            "Visibility error at {}:{}: '{}' in module '{}' is private (mark it with 'pub' to export)",
                                            span.line, span.col, sym, alias
                                        ));
                                    }
                                }
                            }
                        }
                    }
                    out.push('{');
                    out.push_str(&replaced);
                    out.push('}');
                } else {
                    out.push(c);
                }
            }
            Expr::Str(out)
        }
        Expr::Binary { left, op, right } => Expr::Binary {
            left: Box::new(qualify_expr(*left, ns, span, errs)),
            op,
            right: Box::new(qualify_expr(*right, ns, span, errs)),
        },
        Expr::Unary { op, operand } => Expr::Unary {
            op,
            operand: Box::new(qualify_expr(*operand, ns, span, errs)),
        },
        Expr::Weak(i) => Expr::Weak(Box::new(qualify_expr(*i, ns, span, errs))),
        Expr::Index { object, index } => Expr::Index {
            object: Box::new(qualify_expr(*object, ns, span, errs)),
            index: Box::new(qualify_expr(*index, ns, span, errs)),
        },
        Expr::Call { callee, type_args, args } => Expr::Call {
            callee: Box::new(qualify_expr(*callee, ns, span, errs)),
            type_args: type_args.into_iter().map(|t| qualify_type(t, ns, span, errs)).collect(),
            args: args.into_iter().map(|a| crate::ast::CallArg { name: a.name, value: qualify_expr(a.value, ns, span, errs) }).collect(),
        },
        Expr::Ternary { cond, then_expr, else_expr } => Expr::Ternary {
            cond: Box::new(qualify_expr(*cond, ns, span, errs)),
            then_expr: Box::new(qualify_expr(*then_expr, ns, span, errs)),
            else_expr: Box::new(qualify_expr(*else_expr, ns, span, errs)),
        },
        Expr::ListLiteral(items) => Expr::ListLiteral(items.into_iter().map(|e| qualify_expr(e, ns, span, errs)).collect()),
        Expr::ObjectLiteral(pairs) => Expr::ObjectLiteral(pairs.into_iter().map(|(k, v)| (k, qualify_expr(v, ns, span, errs))).collect()),
        Expr::ArrowFn { params, body, span: sp } => Expr::ArrowFn { params, body: Box::new(qualify_expr(*body, ns, sp, errs)), span: sp },
        Expr::Closure { params, ret_ty, body, span: sp } => Expr::Closure {
            params: params.into_iter().map(|(n, t)| (n, t.map(|x| qualify_type(x, ns, sp, errs)))).collect(),
            ret_ty: ret_ty.map(|x| qualify_type(x, ns, sp, errs)),
            body: body.into_iter().map(|s| qualify_stmt(s, ns, errs)).collect(),
            span: sp,
        },
        other => other,
    }
}

fn qualify_stmt(stmt: Stmt, ns: &HashMap<String, ModExports>, errs: &mut Vec<String>) -> Stmt {
    match stmt {
        Stmt::Pub(inner) => Stmt::Pub(Box::new(qualify_stmt(*inner, ns, errs))),
        Stmt::VarDecl { is_const, name, ty, init, span } => Stmt::VarDecl {
            is_const,
            name,
            ty: ty.map(|t| qualify_type(t, ns, span, errs)),
            init: init.map(|e| qualify_expr(e, ns, span, errs)),
            span,
        },
        Stmt::ListDecl { name, elem_ty, init, span } => Stmt::ListDecl {
            name,
            elem_ty: qualify_type(elem_ty, ns, span, errs),
            init: init.into_iter().map(|e| qualify_expr(e, ns, span, errs)).collect(),
            span,
        },
        Stmt::MapDecl { name, val_ty, init, span } => Stmt::MapDecl {
            name,
            val_ty: qualify_type(val_ty, ns, span, errs),
            init: init.into_iter().map(|(k, v)| (qualify_expr(k, ns, span, errs), qualify_expr(v, ns, span, errs))).collect(),
            span,
        },
        Stmt::FuncDecl { name, type_params, params, ret_ty, body, span } => Stmt::FuncDecl {
            name,
            type_params,
            params: params.into_iter().map(|(pn, pt, pd)| (pn, pt.map(|t| qualify_type(t, ns, span, errs)), pd.map(|e| qualify_expr(e, ns, span, errs)))).collect(),
            ret_ty: ret_ty.map(|t| qualify_type(t, ns, span, errs)),
            body: body.into_iter().map(|s| qualify_stmt(s, ns, errs)).collect(),
            span,
        },
        Stmt::TypeDecl { name, type_params, fields, span } => Stmt::TypeDecl {
            name,
            type_params,
            fields: fields.into_iter().map(|(fn_, ft)| (fn_, qualify_type(ft, ns, span, errs))).collect(),
            span,
        },
        Stmt::EnumDecl { name, type_params, variants, span } => Stmt::EnumDecl {
            name,
            type_params,
            variants: variants.into_iter().map(|v| crate::ast::EnumVariant {
                name: v.name,
                fields: v.fields.into_iter().map(|(fn_, ft)| (fn_, qualify_type(ft, ns, span, errs))).collect(),
            }).collect(),
            span,
        },
        Stmt::ExtendDecl { type_name, type_params, methods, span } => {
            let nt = if let Some((alias, sym)) = type_name.split_once('.') {
                if let Some(exp) = ns.get(alias) {
                    if exp.pub_names.contains(sym) { mangle_mod(alias, sym) } else { type_name }
                } else { type_name }
            } else { type_name };
            Stmt::ExtendDecl {
                type_name: nt,
                type_params,
                methods: methods.into_iter().map(|m| qualify_stmt(m, ns, errs)).collect(),
                span,
            }
        }
        Stmt::Assign { name, op, value, span } => Stmt::Assign { name, op, value: qualify_expr(value, ns, span, errs), span },
        Stmt::FieldAssign { object, field, op, value, span } => Stmt::FieldAssign { object, field, op, value: qualify_expr(value, ns, span, errs), span },
        Stmt::ChainFieldAssign { target, field, op, value, span } => Stmt::ChainFieldAssign {
            target: qualify_expr(target, ns, span, errs),
            field,
            op,
            value: qualify_expr(value, ns, span, errs),
            span,
        },
        Stmt::IndexAssign { name, index, value, span } => Stmt::IndexAssign {
            name,
            index: qualify_expr(index, ns, span, errs),
            value: qualify_expr(value, ns, span, errs),
            span,
        },
        Stmt::ChainIndexAssign { target, index, value, span } => Stmt::ChainIndexAssign {
            target: qualify_expr(target, ns, span, errs),
            index: qualify_expr(index, ns, span, errs),
            value: qualify_expr(value, ns, span, errs),
            span,
        },
        Stmt::If { cond, then_body, else_body, span } => Stmt::If {
            cond: qualify_expr(cond, ns, span, errs),
            then_body: then_body.into_iter().map(|s| qualify_stmt(s, ns, errs)).collect(),
            else_body: else_body.into_iter().map(|s| qualify_stmt(s, ns, errs)).collect(),
            span,
        },
        Stmt::Match { subject, arms, span } => Stmt::Match {
            subject: qualify_expr(subject, ns, span, errs),
            arms: arms.into_iter().map(|a| MatchArm {
                pattern: match a.pattern {
                    MatchPattern::Expr(e) => MatchPattern::Expr(qualify_expr(e, ns, span, errs)),
                    MatchPattern::Variant { enum_name, variant, bindings } => MatchPattern::Variant {
                        enum_name: enum_name.map(|en| {
                            if let Some((alias, sym)) = en.split_once('.') {
                                if let Some(exp) = ns.get(alias) {
                                    if exp.pub_names.contains(sym) { return mangle_mod(alias, sym); }
                                }
                            }
                            en
                        }),
                        variant,
                        bindings,
                    },
                    MatchPattern::Wildcard => MatchPattern::Wildcard,
                },
                body: a.body.into_iter().map(|s| qualify_stmt(s, ns, errs)).collect(),
            }).collect(),
            span,
        },
        Stmt::ForRange { var, start, end, step, body, span } => Stmt::ForRange {
            var,
            start: qualify_expr(start, ns, span, errs),
            end: qualify_expr(end, ns, span, errs),
            step: qualify_expr(step, ns, span, errs),
            body: body.into_iter().map(|s| qualify_stmt(s, ns, errs)).collect(),
            span,
        },
        Stmt::ForIn { var, iter, body, span } => Stmt::ForIn {
            var,
            iter: qualify_expr(iter, ns, span, errs),
            body: body.into_iter().map(|s| qualify_stmt(s, ns, errs)).collect(),
            span,
        },
        Stmt::While { cond, body, span } => Stmt::While {
            cond: qualify_expr(cond, ns, span, errs),
            body: body.into_iter().map(|s| qualify_stmt(s, ns, errs)).collect(),
            span,
        },
        Stmt::Loop { body, span } => Stmt::Loop { body: body.into_iter().map(|s| qualify_stmt(s, ns, errs)).collect(), span },
        Stmt::TryCatch { try_body, catch_var, catch_body, finally_body, span } => Stmt::TryCatch {
            try_body: try_body.into_iter().map(|s| qualify_stmt(s, ns, errs)).collect(),
            catch_var,
            catch_body: catch_body.into_iter().map(|s| qualify_stmt(s, ns, errs)).collect(),
            finally_body: finally_body.into_iter().map(|s| qualify_stmt(s, ns, errs)).collect(),
            span,
        },
        Stmt::Return(e, span) => Stmt::Return(e.map(|x| qualify_expr(x, ns, span, errs)), span),
        Stmt::Throw { value, span } => Stmt::Throw { value: qualify_expr(value, ns, span, errs), span },
        Stmt::Expr(e, span) => Stmt::Expr(qualify_expr(e, ns, span, errs), span),
        other => other,
    }
}

pub fn expand_uses(
    stmts: Vec<Stmt>,
    base_dir: Option<&Path>,
    doc_type: crate::token::DocType,
    deps: &HashMap<String, PathBuf>,
) -> Result<Vec<Stmt>, Vec<String>> {
    let mut active_stack = Vec::new();
    let mut loaded_wildcards = HashSet::new();
    expand_uses_inner(stmts, base_dir, doc_type, deps, &mut active_stack, &mut loaded_wildcards, true)
}

fn expand_uses_inner(
    stmts: Vec<Stmt>,
    base_dir: Option<&Path>,
    doc_type: crate::token::DocType,
    deps: &HashMap<String, PathBuf>,
    active_stack: &mut Vec<PathBuf>,
    loaded_wildcards: &mut HashSet<PathBuf>,
    is_root: bool,
) -> Result<Vec<Stmt>, Vec<String>> {
    let mut out = Vec::new();
    let mut namespaces: HashMap<String, ModExports> = HashMap::new();
    let mut errs = Vec::new();

    for stmt in stmts {
        if let Stmt::Use { ref path, ref alias, span } = stmt {
            let full = if let Some(dep_path) = deps.get(path) {
                if dep_path.is_dir() {
                    let lib = dep_path.join("lib.bag");
                    if lib.exists() { lib } else { dep_path.join("main.bag") }
                } else {
                    dep_path.clone()
                }
            } else if let Some((pkg, rest)) = path.split_once('/') {
                if let Some(dep_path) = deps.get(pkg) {
                    if dep_path.is_dir() {
                        dep_path.join(rest)
                    } else if let Some(dir) = base_dir {
                        dir.join(path)
                    } else {
                        PathBuf::from(path)
                    }
                } else if let Some(dir) = base_dir {
                    dir.join(path)
                } else {
                    PathBuf::from(path)
                }
            } else if let Some(dir) = base_dir {
                dir.join(path)
            } else {
                PathBuf::from(path)
            };
            let canon = fs::canonicalize(&full).unwrap_or_else(|_| full.clone());
            if active_stack.contains(&canon) {
                return Err(vec![format!(
                    "Circular module dependency detected at {}:{}: '{}'",
                    span.line,
                    span.col,
                    full.display()
                )]);
            }
            if alias.is_none() && loaded_wildcards.contains(&canon) {
                continue;
            }
            active_stack.push(canon.clone());
            let raw_stmts = parse_module_cached(&full, doc_type)?;
            let expanded = expand_uses_inner(raw_stmts, full.parent(), doc_type, deps, active_stack, loaded_wildcards, false)?;
            active_stack.pop();

            if let Some(ref alias_name) = alias {
                let mut pub_names = HashSet::new();
                let mut all_names = HashSet::new();
                let mut mangle_map = HashMap::new();
                for ms in &expanded {
                    let is_pub = matches!(ms, Stmt::Pub(_));
                    if let Some(n) = decl_name(ms) {
                        all_names.insert(n.clone());
                        if is_pub {
                            pub_names.insert(n.clone());
                        }
                        mangle_map.insert(n.clone(), mangle_mod(alias_name, &n));
                    }
                }
                for ms in expanded {
                    let mut locals = HashSet::new();
                    out.push(rewrite_stmt_ns(ms, &mangle_map, &mut locals));
                }
                namespaces.insert(alias_name.clone(), ModExports { pub_names, all_names });
            } else {
                loaded_wildcards.insert(canon);
                for ms in expanded {
                    let unwrapped = match ms {
                        Stmt::Pub(inner) => *inner,
                        other => other,
                    };
                    out.push(unwrapped);
                }
            }
            continue;
        }
        let s = if namespaces.is_empty() {
            stmt
        } else {
            qualify_stmt(stmt, &namespaces, &mut errs)
        };
        let s = if is_root {
            match s {
                Stmt::Pub(inner) => *inner,
                other => other,
            }
        } else {
            s
        };
        out.push(s);
    }

    if !errs.is_empty() {
        return Err(errs);
    }
    Ok(out)
}
