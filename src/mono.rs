use crate::ast::{
    EnumVariant, Expr, MatchArm, MatchPattern, Program, Stmt, TypeName,
};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
struct GenericCatalog {
    structs: HashMap<String, (Vec<String>, Vec<(String, TypeName)>)>,
    enums: HashMap<String, (Vec<String>, Vec<EnumVariant>)>,
    funcs: HashMap<String, Stmt>,
    extends: HashMap<String, Vec<(Vec<String>, Vec<Stmt>)>>,
}

pub fn mangle_name(base: &str, args: &[TypeName]) -> String {
    let mut parts = vec![base.to_string()];
    for a in args {
        parts.push(mangle_ty(a));
    }
    parts.join("__")
}

fn mangle_ty(ty: &TypeName) -> String {
    match ty {
        TypeName::Num => "num".to_string(),
        TypeName::Int => "int".to_string(),
        TypeName::Text => "text".to_string(),
        TypeName::Bool => "bool".to_string(),
        TypeName::Null => "null".to_string(),
        TypeName::Undefined => "undef".to_string(),
        TypeName::NaN => "nan".to_string(),
        TypeName::Any => "any".to_string(),
        TypeName::Custom(s) => s.clone(),
        TypeName::List(inner) => format!("list_{}", mangle_ty(inner)),
        TypeName::Map(inner) => format!("map_{}", mangle_ty(inner)),
        TypeName::Optional(inner) => format!("opt_{}", mangle_ty(inner)),
        TypeName::Weak(inner) => format!("weak_{}", mangle_ty(inner)),
        TypeName::Generic(base, args) => mangle_name(base, args),
        TypeName::Func(ps, r) => {
            let pstr: Vec<String> = ps.iter().map(mangle_ty).collect();
            format!("fn_{}_to_{}", pstr.join("_"), mangle_ty(r))
        }
    }
}

pub fn subst_type(ty: &TypeName, map: &HashMap<String, TypeName>) -> TypeName {
    match ty {
        TypeName::Custom(n) => map.get(n).cloned().unwrap_or_else(|| ty.clone()),
        TypeName::List(inner) => TypeName::List(Box::new(subst_type(inner, map))),
        TypeName::Map(inner) => TypeName::Map(Box::new(subst_type(inner, map))),
        TypeName::Optional(inner) => TypeName::Optional(Box::new(subst_type(inner, map))),
        TypeName::Weak(inner) => TypeName::Weak(Box::new(subst_type(inner, map))),
        TypeName::Generic(base, args) => {
            let new_args = args.iter().map(|a| subst_type(a, map)).collect();
            TypeName::Generic(base.clone(), new_args)
        }
        TypeName::Func(ps, r) => TypeName::Func(
            ps.iter().map(|p| subst_type(p, map)).collect(),
            Box::new(subst_type(r, map)),
        ),
        _ => ty.clone(),
    }
}

fn unify_type(pat: &TypeName, concrete: &TypeName, out: &mut HashMap<String, TypeName>) {
    match (pat, concrete) {
        (TypeName::Custom(p), c) if !matches!(c, TypeName::Any) => {
            // Only bind single-letter / unknown type params already seeded as keys or uppercase short names
            if out.contains_key(p) {
                return;
            }
            out.insert(p.clone(), c.clone());
        }
        (TypeName::List(p), TypeName::List(c)) => unify_type(p, c, out),
        (TypeName::Map(p), TypeName::Map(c)) => unify_type(p, c, out),
        (TypeName::Optional(p), TypeName::Optional(c)) => unify_type(p, c, out),
        (TypeName::Optional(p), c) => unify_type(p, c, out),
        (TypeName::Generic(pb, pa), TypeName::Generic(cb, ca)) if pb == cb && pa.len() == ca.len() => {
            for (p, c) in pa.iter().zip(ca.iter()) {
                unify_type(p, c, out);
            }
        }
        _ => {}
    }
}

struct MonoCtx {
    catalog: GenericCatalog,
    inst_structs: HashSet<String>,
    inst_enums: HashSet<String>,
    inst_funcs: HashSet<String>,
    generated: Vec<Stmt>,
    pending_structs: Vec<(String, Vec<TypeName>)>,
    pending_enums: Vec<(String, Vec<TypeName>)>,
    pending_funcs: Vec<(String, Vec<TypeName>)>,
    env_types: HashMap<String, TypeName>,
}

impl MonoCtx {
    fn queue_struct(&mut self, base: &str, args: &[TypeName]) -> String {
        let concrete_args: Vec<TypeName> = args.iter().map(|a| self.rewrite_type(a)).collect();
        let mangled = mangle_name(base, &concrete_args);
        if self.inst_structs.insert(mangled.clone()) {
            self.pending_structs.push((base.to_string(), concrete_args));
        }
        mangled
    }

    fn queue_enum(&mut self, base: &str, args: &[TypeName]) -> String {
        let concrete_args: Vec<TypeName> = args.iter().map(|a| self.rewrite_type(a)).collect();
        let mangled = mangle_name(base, &concrete_args);
        if self.inst_enums.insert(mangled.clone()) {
            self.pending_enums.push((base.to_string(), concrete_args));
        }
        mangled
    }

    fn queue_func(&mut self, base: &str, args: &[TypeName]) -> String {
        let concrete_args: Vec<TypeName> = args.iter().map(|a| self.rewrite_type(a)).collect();
        let mangled = mangle_name(base, &concrete_args);
        if self.inst_funcs.insert(mangled.clone()) {
            self.pending_funcs.push((base.to_string(), concrete_args));
        }
        mangled
    }

    fn rewrite_type(&mut self, ty: &TypeName) -> TypeName {
        match ty {
            TypeName::List(inner) => TypeName::List(Box::new(self.rewrite_type(inner))),
            TypeName::Map(inner) => TypeName::Map(Box::new(self.rewrite_type(inner))),
            TypeName::Optional(inner) => TypeName::Optional(Box::new(self.rewrite_type(inner))),
            TypeName::Weak(inner) => TypeName::Weak(Box::new(self.rewrite_type(inner))),
            TypeName::Func(ps, r) => TypeName::Func(
                ps.iter().map(|p| self.rewrite_type(p)).collect(),
                Box::new(self.rewrite_type(r)),
            ),
            TypeName::Generic(base, args) => {
                if self.catalog.structs.contains_key(base) {
                    let mangled = self.queue_struct(base, args);
                    TypeName::Custom(mangled)
                } else if self.catalog.enums.contains_key(base) {
                    let mangled = self.queue_enum(base, args);
                    TypeName::Custom(mangled)
                } else {
                    let new_args = args.iter().map(|a| self.rewrite_type(a)).collect();
                    TypeName::Generic(base.clone(), new_args)
                }
            }
            _ => ty.clone(),
        }
    }

    fn infer_simple_type(&self, expr: &Expr) -> TypeName {
        match expr {
            Expr::Number(_, _) => TypeName::Num,
            Expr::Str(_) => TypeName::Text,
            Expr::Bool(_) => TypeName::Bool,
            Expr::Null => TypeName::Null,
            Expr::Ident(n) => self.env_types.get(n).cloned().unwrap_or(TypeName::Any),
            Expr::ListLiteral(items) => {
                let inner = items
                    .first()
                    .map(|e| self.infer_simple_type(e))
                    .unwrap_or(TypeName::Num);
                TypeName::List(Box::new(inner))
            }
            Expr::Call { callee, type_args, .. } => {
                if let Expr::Ident(n) = callee.as_ref() {
                    if !type_args.is_empty() {
                        return TypeName::Custom(mangle_name(n, type_args));
                    }
                    if n == "toText" || n == "typeof" {
                        return TypeName::Text;
                    }
                    if n == "toNum" || n == "random" {
                        return TypeName::Num;
                    }
                }
                TypeName::Any
            }
            _ => TypeName::Any,
        }
    }

    fn rewrite_expr(&mut self, expr: &Expr) -> Expr {
        match expr {
            Expr::Str(s) if s.contains('{') => {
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
                        let trimmed = seg.trim();
                        if !trimmed.is_empty() {
                            let wrapped = format!("<!DOCTYPE app.windows>\nvar _z = {trimmed}\n");
                            if let Ok(toks) = crate::lexer::tokenize(&wrapped) {
                                if let Ok(prog) = crate::parser::parse(&toks) {
                                    if let Some(Stmt::VarDecl { init: Some(sub), .. }) = prog.stmts.first() {
                                        let _ = self.rewrite_expr(sub);
                                    }
                                }
                            }
                        }
                    }
                }
                expr.clone()
            }
            Expr::Binary { left, op, right } => Expr::Binary {
                left: Box::new(self.rewrite_expr(left)),
                op: *op,
                right: Box::new(self.rewrite_expr(right)),
            },
            Expr::Unary { op, operand } => Expr::Unary {
                op: *op,
                operand: Box::new(self.rewrite_expr(operand)),
            },
            Expr::Weak(inner) => Expr::Weak(Box::new(self.rewrite_expr(inner))),
            Expr::Await(inner) => Expr::Await(Box::new(self.rewrite_expr(inner))),
            Expr::Spawn(inner) => Expr::Spawn(Box::new(self.rewrite_expr(inner))),
            Expr::Member { object, name } => Expr::Member {
                object: Box::new(self.rewrite_expr(object)),
                name: name.clone(),
            },
            Expr::Index { object, index } => Expr::Index {
                object: Box::new(self.rewrite_expr(object)),
                index: Box::new(self.rewrite_expr(index)),
            },
            Expr::Ternary { cond, then_expr, else_expr } => Expr::Ternary {
                cond: Box::new(self.rewrite_expr(cond)),
                then_expr: Box::new(self.rewrite_expr(then_expr)),
                else_expr: Box::new(self.rewrite_expr(else_expr)),
            },
            Expr::ListLiteral(items) => Expr::ListLiteral(items.iter().map(|e| self.rewrite_expr(e)).collect()),
            Expr::ObjectLiteral(pairs) => {
                Expr::ObjectLiteral(pairs.iter().map(|(k, v)| (k.clone(), self.rewrite_expr(v))).collect())
            }
            Expr::ArrowFn { params, body, span } => Expr::ArrowFn {
                params: params.clone(),
                body: Box::new(self.rewrite_expr(body)),
                span: *span,
            },
            Expr::Closure { params, ret_ty, body, span } => {
                let params = params
                    .iter()
                    .map(|(n, t)| (n.clone(), t.as_ref().map(|x| self.rewrite_type(x))))
                    .collect();
                let ret_ty = ret_ty.as_ref().map(|x| self.rewrite_type(x));
                let body = self.rewrite_stmts(body);
                Expr::Closure { params, ret_ty, body, span: *span }
            }
            Expr::AsyncCallback { callee, args, params, body } => Expr::AsyncCallback {
                callee: Box::new(self.rewrite_expr(callee)),
                args: args
                    .iter()
                    .map(|a| crate::ast::CallArg { name: a.name.clone(), value: self.rewrite_expr(&a.value) })
                    .collect(),
                params: params.clone(),
                body: self.rewrite_stmts(body),
            },
            Expr::Call { callee, type_args, args } => {
                let new_args: Vec<crate::ast::CallArg> = args
                    .iter()
                    .map(|a| crate::ast::CallArg { name: a.name.clone(), value: self.rewrite_expr(&a.value) })
                    .collect();
                let new_targs: Vec<TypeName> = type_args.iter().map(|t| self.rewrite_type(t)).collect();
                if let Expr::Ident(fn_name) = callee.as_ref() {
                    if let Some(Stmt::FuncDecl { type_params, params, .. }) = self.catalog.funcs.get(fn_name).cloned() {
                        let resolved = if !new_targs.is_empty() {
                            new_targs
                        } else {
                            let mut bind = HashMap::new();
                            for (i, (_, pty_opt, _)) in params.iter().enumerate() {
                                if let (Some(pty), Some(arg)) = (pty_opt, new_args.get(i)) {
                                    let aty = self.infer_simple_type(&arg.value);
                                    unify_type(pty, &aty, &mut bind);
                                }
                            }
                            type_params
                                .iter()
                                .map(|tp| bind.get(tp).cloned().unwrap_or(TypeName::Num))
                                .collect()
                        };
                        let mangled = self.queue_func(fn_name, &resolved);
                        return Expr::Call {
                            callee: Box::new(Expr::Ident(mangled)),
                            type_args: Vec::new(),
                            args: new_args,
                        };
                    }
                    if let Some((type_params, fields)) = self.catalog.structs.get(fn_name).cloned() {
                        let resolved = if !new_targs.is_empty() {
                            new_targs
                        } else {
                            let mut bind = HashMap::new();
                            for (i, arg) in new_args.iter().enumerate() {
                                let fty = if let Some(ref aname) = arg.name {
                                    fields.iter().find(|(fn_, _)| fn_ == aname).map(|(_, ft)| ft)
                                } else {
                                    fields.get(i).map(|(_, ft)| ft)
                                };
                                if let Some(ft) = fty {
                                    let aty = self.infer_simple_type(&arg.value);
                                    unify_type(ft, &aty, &mut bind);
                                }
                            }
                            type_params
                                .iter()
                                .map(|tp| bind.get(tp).cloned().unwrap_or(TypeName::Num))
                                .collect()
                        };
                        let mangled = self.queue_struct(fn_name, &resolved);
                        return Expr::Call {
                            callee: Box::new(Expr::Ident(mangled)),
                            type_args: Vec::new(),
                            args: new_args,
                        };
                    }
                }
                Expr::Call {
                    callee: Box::new(self.rewrite_expr(callee)),
                    type_args: new_targs,
                    args: new_args,
                }
            }
            _ => expr.clone(),
        }
    }

    fn rewrite_stmts(&mut self, stmts: &[Stmt]) -> Vec<Stmt> {
        stmts.iter().filter_map(|s| self.rewrite_stmt(s)).collect()
    }

    fn rewrite_stmt(&mut self, stmt: &Stmt) -> Option<Stmt> {
        match stmt {
            Stmt::TypeDecl { type_params, .. } if !type_params.is_empty() => None,
            Stmt::EnumDecl { type_params, .. } if !type_params.is_empty() => None,
            Stmt::FuncDecl { type_params, .. } if !type_params.is_empty() => None,
            Stmt::ExtendDecl { type_params, .. } if !type_params.is_empty() => None,
            Stmt::VarDecl { is_const, name, ty, init, span } => {
                let mut new_ty = ty.as_ref().map(|t| self.rewrite_type(t));
                let mut new_init = init.as_ref().map(|e| self.rewrite_expr(e));
                // Rewrite generic enum constructor Result.Ok(42) or Result.None using expected var type Result__num__text
                if let (Some(TypeName::Custom(mangled_enum)), Some(init_e)) = (&new_ty, &mut new_init) {
                    if let Expr::Call { callee, .. } = init_e {
                        if let Expr::Member { object, name: vname } = callee.as_ref() {
                            if let Expr::Ident(base) = object.as_ref() {
                                if self.catalog.enums.contains_key(base) && mangled_enum.starts_with(&format!("{base}__")) {
                                    *callee = Box::new(Expr::Member {
                                        object: Box::new(Expr::Ident(mangled_enum.clone())),
                                        name: vname.clone(),
                                    });
                                }
                            }
                        }
                    } else if let Expr::Member { object, name: vname } = init_e {
                        if let Expr::Ident(base) = object.as_ref() {
                            if self.catalog.enums.contains_key(base) && mangled_enum.starts_with(&format!("{base}__")) {
                                *init_e = Expr::Member {
                                    object: Box::new(Expr::Ident(mangled_enum.clone())),
                                    name: vname.clone(),
                                };
                            }
                        }
                    }
                }
                if let Some(ref t) = new_ty {
                    self.env_types.insert(name.clone(), t.clone());
                } else if let Some(ref e) = new_init {
                    let t = self.infer_simple_type(e);
                    if !matches!(t, TypeName::Any) {
                        self.env_types.insert(name.clone(), t);
                    }
                }
                let _ = &mut new_ty;
                Some(Stmt::VarDecl {
                    is_const: *is_const,
                    name: name.clone(),
                    ty: new_ty,
                    init: new_init,
                    span: *span,
                })
            }
            Stmt::ListDecl { name, elem_ty, init, span } => {
                let new_elem = self.rewrite_type(elem_ty);
                self.env_types.insert(name.clone(), TypeName::List(Box::new(new_elem.clone())));
                Some(Stmt::ListDecl {
                    name: name.clone(),
                    elem_ty: new_elem,
                    init: init.iter().map(|e| self.rewrite_expr(e)).collect(),
                    span: *span,
                })
            }
            Stmt::MapDecl { name, val_ty, init, span } => {
                let new_val = self.rewrite_type(val_ty);
                self.env_types.insert(name.clone(), TypeName::Map(Box::new(new_val.clone())));
                Some(Stmt::MapDecl {
                    name: name.clone(),
                    val_ty: new_val,
                    init: init.iter().map(|(k, v)| (self.rewrite_expr(k), self.rewrite_expr(v))).collect(),
                    span: *span,
                })
            }
            Stmt::FuncDecl { name, params, ret_ty, body, span, .. } => {
                let new_params = params
                    .iter()
                    .map(|(pn, pt, pd)| (pn.clone(), pt.as_ref().map(|t| self.rewrite_type(t)), pd.as_ref().map(|e| self.rewrite_expr(e))))
                    .collect();
                let new_ret = ret_ty.as_ref().map(|t| self.rewrite_type(t));
                Some(Stmt::FuncDecl {
                    name: name.clone(),
                    type_params: Vec::new(),
                    params: new_params,
                    ret_ty: new_ret,
                    body: self.rewrite_stmts(body),
                    span: *span,
                })
            }
            Stmt::TypeDecl { name, fields, span, .. } => Some(Stmt::TypeDecl {
                name: name.clone(),
                type_params: Vec::new(),
                fields: fields.iter().map(|(fn_, ft)| (fn_.clone(), self.rewrite_type(ft))).collect(),
                span: *span,
            }),
            Stmt::EnumDecl { name, variants, span, .. } => Some(Stmt::EnumDecl {
                name: name.clone(),
                type_params: Vec::new(),
                variants: variants
                    .iter()
                    .map(|v| EnumVariant {
                        name: v.name.clone(),
                        fields: v.fields.iter().map(|(fn_, ft)| (fn_.clone(), self.rewrite_type(ft))).collect(),
                    })
                    .collect(),
                span: *span,
            }),
            Stmt::ExtendDecl { type_name, methods, span, .. } => Some(Stmt::ExtendDecl {
                type_name: type_name.clone(),
                type_params: Vec::new(),
                methods: self.rewrite_stmts(methods),
                span: *span,
            }),
            Stmt::Assign { name, op, value, span } => Some(Stmt::Assign {
                name: name.clone(),
                op: *op,
                value: self.rewrite_expr(value),
                span: *span,
            }),
            Stmt::IndexAssign { name, index, value, span } => Some(Stmt::IndexAssign {
                name: name.clone(),
                index: self.rewrite_expr(index),
                value: self.rewrite_expr(value),
                span: *span,
            }),
            Stmt::ChainIndexAssign { target, index, value, span } => Some(Stmt::ChainIndexAssign {
                target: self.rewrite_expr(target),
                index: self.rewrite_expr(index),
                value: self.rewrite_expr(value),
                span: *span,
            }),
            Stmt::FieldAssign { object, field, op, value, span } => Some(Stmt::FieldAssign {
                object: object.clone(),
                field: field.clone(),
                op: *op,
                value: self.rewrite_expr(value),
                span: *span,
            }),
            Stmt::ChainFieldAssign { target, field, op, value, span } => Some(Stmt::ChainFieldAssign {
                target: self.rewrite_expr(target),
                field: field.clone(),
                op: *op,
                value: self.rewrite_expr(value),
                span: *span,
            }),
            Stmt::If { cond, then_body, else_body, span } => Some(Stmt::If {
                cond: self.rewrite_expr(cond),
                then_body: self.rewrite_stmts(then_body),
                else_body: self.rewrite_stmts(else_body),
                span: *span,
            }),
            Stmt::Match { subject, arms, span } => Some(Stmt::Match {
                subject: self.rewrite_expr(subject),
                arms: arms
                    .iter()
                    .map(|a| MatchArm {
                        pattern: match &a.pattern {
                            MatchPattern::Expr(e) => MatchPattern::Expr(self.rewrite_expr(e)),
                            other => other.clone(),
                        },
                        body: self.rewrite_stmts(&a.body),
                    })
                    .collect(),
                span: *span,
            }),
            Stmt::ForRange { var, start, end, step, body, span } => Some(Stmt::ForRange {
                var: var.clone(),
                start: self.rewrite_expr(start),
                end: self.rewrite_expr(end),
                step: self.rewrite_expr(step),
                body: self.rewrite_stmts(body),
                span: *span,
            }),
            Stmt::ForIn { var, iter, body, span } => Some(Stmt::ForIn {
                var: var.clone(),
                iter: self.rewrite_expr(iter),
                body: self.rewrite_stmts(body),
                span: *span,
            }),
            Stmt::While { cond, body, span } => Some(Stmt::While {
                cond: self.rewrite_expr(cond),
                body: self.rewrite_stmts(body),
                span: *span,
            }),
            Stmt::Loop { body, span } => Some(Stmt::Loop { body: self.rewrite_stmts(body), span: *span }),
            Stmt::Return(e, span) => Some(Stmt::Return(e.as_ref().map(|x| self.rewrite_expr(x)), *span)),
            Stmt::Throw { value, span } => Some(Stmt::Throw { value: self.rewrite_expr(value), span: *span }),
            Stmt::TryCatch { try_body, catch_var, catch_body, finally_body, span } => Some(Stmt::TryCatch {
                try_body: self.rewrite_stmts(try_body),
                catch_var: catch_var.clone(),
                catch_body: self.rewrite_stmts(catch_body),
                finally_body: self.rewrite_stmts(finally_body),
                span: *span,
            }),
            Stmt::Expr(e, span) => Some(Stmt::Expr(self.rewrite_expr(e), *span)),
            other => Some(other.clone()),
        }
    }

    fn subst_stmt(&mut self, stmt: &Stmt, map: &HashMap<String, TypeName>) -> Stmt {
        match stmt {
            Stmt::VarDecl { is_const, name, ty, init, span } => {
                let st = ty.as_ref().map(|t| subst_type(t, map));
                let si = init.as_ref().map(|e| self.subst_expr(e, map));
                Stmt::VarDecl { is_const: *is_const, name: name.clone(), ty: st, init: si, span: *span }
            }
            Stmt::FuncDecl { name, params, ret_ty, body, span, .. } => Stmt::FuncDecl {
                name: name.clone(),
                type_params: Vec::new(),
                params: params
                    .iter()
                    .map(|(pn, pt, pd)| (pn.clone(), pt.as_ref().map(|t| subst_type(t, map)), pd.as_ref().map(|e| self.subst_expr(e, map))))
                    .collect(),
                ret_ty: ret_ty.as_ref().map(|t| subst_type(t, map)),
                body: body.iter().map(|s| self.subst_stmt(s, map)).collect(),
                span: *span,
            },
            Stmt::Return(e, span) => Stmt::Return(e.as_ref().map(|x| self.subst_expr(x, map)), *span),
            Stmt::Assign { name, op, value, span } => Stmt::Assign {
                name: name.clone(),
                op: *op,
                value: self.subst_expr(value, map),
                span: *span,
            },
            Stmt::FieldAssign { object, field, op, value, span } => Stmt::FieldAssign {
                object: object.clone(),
                field: field.clone(),
                op: *op,
                value: self.subst_expr(value, map),
                span: *span,
            },
            Stmt::ChainFieldAssign { target, field, op, value, span } => Stmt::ChainFieldAssign {
                target: self.subst_expr(target, map),
                field: field.clone(),
                op: *op,
                value: self.subst_expr(value, map),
                span: *span,
            },
            Stmt::IndexAssign { name, index, value, span } => Stmt::IndexAssign {
                name: name.clone(),
                index: self.subst_expr(index, map),
                value: self.subst_expr(value, map),
                span: *span,
            },
            Stmt::ChainIndexAssign { target, index, value, span } => Stmt::ChainIndexAssign {
                target: self.subst_expr(target, map),
                index: self.subst_expr(index, map),
                value: self.subst_expr(value, map),
                span: *span,
            },
            Stmt::ListDecl { name, elem_ty, init, span } => Stmt::ListDecl {
                name: name.clone(),
                elem_ty: subst_type(elem_ty, map),
                init: init.iter().map(|e| self.subst_expr(e, map)).collect(),
                span: *span,
            },
            Stmt::MapDecl { name, val_ty, init, span } => Stmt::MapDecl {
                name: name.clone(),
                val_ty: subst_type(val_ty, map),
                init: init.iter().map(|(k, v)| (self.subst_expr(k, map), self.subst_expr(v, map))).collect(),
                span: *span,
            },
            Stmt::If { cond, then_body, else_body, span } => Stmt::If {
                cond: self.subst_expr(cond, map),
                then_body: then_body.iter().map(|s| self.subst_stmt(s, map)).collect(),
                else_body: else_body.iter().map(|s| self.subst_stmt(s, map)).collect(),
                span: *span,
            },
            Stmt::Match { subject, arms, span } => Stmt::Match {
                subject: self.subst_expr(subject, map),
                arms: arms
                    .iter()
                    .map(|a| MatchArm {
                        pattern: match &a.pattern {
                            MatchPattern::Expr(e) => MatchPattern::Expr(self.subst_expr(e, map)),
                            other => other.clone(),
                        },
                        body: a.body.iter().map(|s| self.subst_stmt(s, map)).collect(),
                    })
                    .collect(),
                span: *span,
            },
            Stmt::While { cond, body, span } => Stmt::While {
                cond: self.subst_expr(cond, map),
                body: body.iter().map(|s| self.subst_stmt(s, map)).collect(),
                span: *span,
            },
            Stmt::ForRange { var, start, end, step, body, span } => Stmt::ForRange {
                var: var.clone(),
                start: self.subst_expr(start, map),
                end: self.subst_expr(end, map),
                step: self.subst_expr(step, map),
                body: body.iter().map(|s| self.subst_stmt(s, map)).collect(),
                span: *span,
            },
            Stmt::ForIn { var, iter, body, span } => Stmt::ForIn {
                var: var.clone(),
                iter: self.subst_expr(iter, map),
                body: body.iter().map(|s| self.subst_stmt(s, map)).collect(),
                span: *span,
            },
            Stmt::Loop { body, span } => Stmt::Loop {
                body: body.iter().map(|s| self.subst_stmt(s, map)).collect(),
                span: *span,
            },
            Stmt::Expr(e, span) => Stmt::Expr(self.subst_expr(e, map), *span),
            other => other.clone(),
        }
    }

    fn subst_expr(&mut self, expr: &Expr, map: &HashMap<String, TypeName>) -> Expr {
        match expr {
            Expr::Binary { left, op, right } => Expr::Binary {
                left: Box::new(self.subst_expr(left, map)),
                op: *op,
                right: Box::new(self.subst_expr(right, map)),
            },
            Expr::Unary { op, operand } => Expr::Unary { op: *op, operand: Box::new(self.subst_expr(operand, map)) },
            Expr::Member { object, name } => Expr::Member { object: Box::new(self.subst_expr(object, map)), name: name.clone() },
            Expr::Index { object, index } => Expr::Index { object: Box::new(self.subst_expr(object, map)), index: Box::new(self.subst_expr(index, map)) },
            Expr::Call { callee, type_args, args } => Expr::Call {
                callee: Box::new(self.subst_expr(callee, map)),
                type_args: type_args.iter().map(|t| subst_type(t, map)).collect(),
                args: args.iter().map(|a| crate::ast::CallArg { name: a.name.clone(), value: self.subst_expr(&a.value, map) }).collect(),
            },
            Expr::Ternary { cond, then_expr, else_expr } => Expr::Ternary {
                cond: Box::new(self.subst_expr(cond, map)),
                then_expr: Box::new(self.subst_expr(then_expr, map)),
                else_expr: Box::new(self.subst_expr(else_expr, map)),
            },
            Expr::ListLiteral(items) => Expr::ListLiteral(items.iter().map(|e| self.subst_expr(e, map)).collect()),
            Expr::ArrowFn { params, body, span } => Expr::ArrowFn {
                params: params.clone(),
                body: Box::new(self.subst_expr(body, map)),
                span: *span,
            },
            Expr::Closure { params, ret_ty, body, span } => Expr::Closure {
                params: params.iter().map(|(n, t)| (n.clone(), t.as_ref().map(|x| subst_type(x, map)))).collect(),
                ret_ty: ret_ty.as_ref().map(|x| subst_type(x, map)),
                body: body.iter().map(|s| self.subst_stmt(s, map)).collect(),
                span: *span,
            },
            other => other.clone(),
        }
    }

    fn flush_worklist(&mut self) {
        let mut guard = 0usize;
        while (!self.pending_structs.is_empty()
            || !self.pending_enums.is_empty()
            || !self.pending_funcs.is_empty())
            && guard < 256
        {
            guard += 1;
            while let Some((base, args)) = self.pending_structs.pop() {
                let Some((tparams, fields)) = self.catalog.structs.get(&base).cloned() else { continue };
                let mangled = mangle_name(&base, &args);
                let map: HashMap<String, TypeName> = tparams.into_iter().zip(args.into_iter()).collect();
                let new_fields: Vec<(String, TypeName)> = fields
                    .into_iter()
                    .map(|(fn_, ft)| {
                        let sub = subst_type(&ft, &map);
                        (fn_, self.rewrite_type(&sub))
                    })
                    .collect();
                self.generated.push(Stmt::TypeDecl {
                    name: mangled.clone(),
                    type_params: Vec::new(),
                    fields: new_fields,
                    span: crate::token::Span::new(1, 1),
                });
                if let Some(exts) = self.catalog.extends.get(&base).cloned() {
                    for (etp, methods) in exts {
                        let emap: HashMap<String, TypeName> = etp.into_iter().zip(map.values().cloned()).collect();
                        let emap = if emap.is_empty() { map.clone() } else { emap };
                        let sub_methods: Vec<Stmt> = methods
                            .iter()
                            .map(|m| {
                                let sm = self.subst_stmt(m, &emap);
                                self.rewrite_stmt(&sm).unwrap_or(sm)
                            })
                            .collect();
                        self.generated.push(Stmt::ExtendDecl {
                            type_name: mangled.clone(),
                            type_params: Vec::new(),
                            methods: sub_methods,
                            span: crate::token::Span::new(1, 1),
                        });
                    }
                }
            }
            while let Some((base, args)) = self.pending_enums.pop() {
                let Some((tparams, variants)) = self.catalog.enums.get(&base).cloned() else { continue };
                let mangled = mangle_name(&base, &args);
                let map: HashMap<String, TypeName> = tparams.into_iter().zip(args.into_iter()).collect();
                let new_variants = variants
                    .into_iter()
                    .map(|v| EnumVariant {
                        name: v.name,
                        fields: v
                            .fields
                            .into_iter()
                            .map(|(fn_, ft)| {
                                let sub = subst_type(&ft, &map);
                                (fn_, self.rewrite_type(&sub))
                            })
                            .collect(),
                    })
                    .collect();
                self.generated.push(Stmt::EnumDecl {
                    name: mangled,
                    type_params: Vec::new(),
                    variants: new_variants,
                    span: crate::token::Span::new(1, 1),
                });
            }
            while let Some((base, args)) = self.pending_funcs.pop() {
                let Some(func_stmt) = self.catalog.funcs.get(&base).cloned() else { continue };
                let mangled = mangle_name(&base, &args);
                if let Stmt::FuncDecl { type_params, params, ret_ty, body, span, .. } = func_stmt {
                    let map: HashMap<String, TypeName> = type_params.into_iter().zip(args.into_iter()).collect();
                    let new_params = params
                        .into_iter()
                        .map(|(pn, pt, pd)| {
                            let st = pt.map(|t| {
                                let sub = subst_type(&t, &map);
                                self.rewrite_type(&sub)
                            });
                            let sd = pd.map(|e| {
                                let se = self.subst_expr(&e, &map);
                                self.rewrite_expr(&se)
                            });
                            (pn, st, sd)
                        })
                        .collect();
                    let new_ret = ret_ty.map(|t| {
                        let sub = subst_type(&t, &map);
                        self.rewrite_type(&sub)
                    });
                    let new_body: Vec<Stmt> = body
                        .iter()
                        .filter_map(|s| {
                            let ss = self.subst_stmt(s, &map);
                            self.rewrite_stmt(&ss)
                        })
                        .collect();
                    self.generated.push(Stmt::FuncDecl {
                        name: mangled,
                        type_params: Vec::new(),
                        params: new_params,
                        ret_ty: new_ret,
                        body: new_body,
                        span,
                    });
                }
            }
        }
    }
}

pub fn monomorphize(program: &Program) -> Program {
    let mut catalog = GenericCatalog::default();
    let mut has_generics = false;
    for stmt in &program.stmts {
        match stmt {
            Stmt::TypeDecl { name, type_params, fields, .. } if !type_params.is_empty() => {
                has_generics = true;
                catalog.structs.insert(name.clone(), (type_params.clone(), fields.clone()));
            }
            Stmt::EnumDecl { name, type_params, variants, .. } if !type_params.is_empty() => {
                has_generics = true;
                catalog.enums.insert(name.clone(), (type_params.clone(), variants.clone()));
            }
            Stmt::FuncDecl { name, type_params, .. } if !type_params.is_empty() => {
                has_generics = true;
                catalog.funcs.insert(name.clone(), stmt.clone());
            }
            Stmt::ExtendDecl { type_name, type_params, methods, .. } if !type_params.is_empty() => {
                has_generics = true;
                catalog.extends.entry(type_name.clone()).or_default().push((type_params.clone(), methods.clone()));
            }
            _ => {}
        }
    }
    if !has_generics {
        return program.clone();
    }
    let mut ctx = MonoCtx {
        catalog,
        inst_structs: HashSet::new(),
        inst_enums: HashSet::new(),
        inst_funcs: HashSet::new(),
        generated: Vec::new(),
        pending_structs: Vec::new(),
        pending_enums: Vec::new(),
        pending_funcs: Vec::new(),
        env_types: HashMap::new(),
    };
    let rewritten = ctx.rewrite_stmts(&program.stmts);
    ctx.flush_worklist();
    let mut out_stmts = Vec::with_capacity(ctx.generated.len() + rewritten.len());
    out_stmts.extend(ctx.generated);
    out_stmts.extend(rewritten);
    Program {
        doc_type: program.doc_type,
        source_file: program.source_file.clone(),
        web_meta: program.web_meta.clone(),
        stmts: out_stmts,
        web_nodes: program.web_nodes.clone(),
    }
}
