use crate::ast::{AssignOp, BinOp, Expr, Program, Stmt, TypeName, UnaryOp};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

#[derive(Debug, Clone, PartialEq, Eq)]
enum CType {
    Num,
    Int,
    Text,
    NumList,
    ByteList,
    StrList,
    NumMap,
    StrMap,
    Struct(String),
    Weak,
    Void,
}

impl CType {
    fn c_decl(&self) -> String {
        match self {
            CType::Num => "double".to_string(),
            CType::Int => "int64_t".to_string(),
            CType::Text => "ZgStr*".to_string(),
            CType::NumList => "ZgList*".to_string(),
            CType::ByteList => "ZgBList*".to_string(),
            CType::StrList => "ZgSList*".to_string(),
            CType::NumMap => "ZgMap*".to_string(),
            CType::StrMap => "ZgSMap*".to_string(),
            CType::Struct(n) => format!("ZgStruct_{}*", mangle_raw(n)),
            CType::Weak => "ZgWeak*".to_string(),
            CType::Void => "void".to_string(),
        }
    }

    fn from_type_name(ty: &TypeName, structs: &HashSet<String>) -> Self {
        match ty {
            TypeName::Text => CType::Text,
            TypeName::Int => CType::Int,
            TypeName::Num | TypeName::Bool | TypeName::Any | TypeName::Null | TypeName::Undefined | TypeName::NaN => CType::Num,
            TypeName::List(inner) => match inner.as_ref() {
                TypeName::Text => CType::StrList,
                TypeName::Bool => CType::ByteList,
                _ => CType::NumList,
            },
            TypeName::Map(val) => match val.as_ref() {
                TypeName::Text => CType::StrMap,
                _ => CType::NumMap,
            },
            TypeName::Weak(_) => CType::Weak,
            TypeName::Optional(inner) => Self::from_type_name(inner, structs),
            TypeName::Custom(n) if structs.contains(n) => CType::Struct(n.clone()),
            _ => CType::Num,
        }
    }

    fn is_ref(&self) -> bool {
        matches!(self, CType::Text | CType::NumList | CType::ByteList | CType::StrList | CType::NumMap | CType::StrMap | CType::Struct(_))
    }
}

fn mangle_raw(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            out.push(c);
        } else {
            let _ = write!(out, "_u{:x}_", c as u32);
        }
    }
    out
}

fn mangle_var(name: &str) -> String {
    format!("z_{}", mangle_raw(name))
}

fn mangle_fn(name: &str) -> String {
    format!("zf_{}", mangle_raw(name))
}

fn c_escape_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    out.push('"');
    for b in s.bytes() {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            b'\0' => out.push_str("\\0"),
            0x20..=0x7E => out.push(b as char),
            _ => {
                // Emit UTF-8 bytes directly (valid in MSVC /utf-8 and GCC/Clang UTF-8)
                let _ = write!(out, "\\x{:02x}", b);
            }
        }
    }
    out.push('"');
    out
}

#[derive(Clone)]
struct FnSig {
    params: Vec<(String, CType)>,
    ret: CType,
}

struct C99Gen {
    structs: HashSet<String>,
    struct_fields: HashMap<String, Vec<(String, CType)>>,
    fn_sigs: HashMap<String, FnSig>,
    globals: HashMap<String, CType>,
    locals: Vec<HashMap<String, CType>>,
    str_pool: HashMap<String, String>,
    str_defs: Vec<String>,
    fn_local_nlists: Vec<String>,
    fn_manually_released: HashSet<String>,
    fn_local_blists: HashSet<String>,
    fn_local_ints: HashSet<String>,
    fn_stack_structs: HashSet<String>,
    fast_blist_ptrs: HashMap<String, String>,
    out: String,
    indent: usize,
    tmp_id: usize,
    in_main: bool,
    cur_ret: CType,
}

impl C99Gen {
    fn new() -> Self {
        Self {
            structs: HashSet::new(),
            struct_fields: HashMap::new(),
            fn_sigs: HashMap::new(),
            globals: HashMap::new(),
            locals: Vec::new(),
            str_pool: HashMap::new(),
            str_defs: Vec::new(),
            fn_local_nlists: Vec::new(),
            fn_manually_released: HashSet::new(),
            fn_local_blists: HashSet::new(),
            fn_local_ints: HashSet::new(),
            fn_stack_structs: HashSet::new(),
            fast_blist_ptrs: HashMap::new(),
            out: String::new(),
            indent: 0,
            tmp_id: 0,
            in_main: false,
            cur_ret: CType::Num,
        }
    }

    fn is_byte_lit(e: &Expr) -> bool {
        matches!(e, Expr::Number(v, _) if *v >= 0.0 && *v <= 255.0 && v.fract() == 0.0)
            || matches!(e, Expr::Bool(_))
    }

    fn is_int_lit(e: &Expr) -> bool {
        matches!(e, Expr::Number(v, _) if v.fract() == 0.0 && v.abs() < 9e15)
            || matches!(e, Expr::Bool(_))
    }

    fn expr_is_pure_int(&self, e: &Expr, int_vars: &HashSet<String>, blist_vars: &HashSet<String>) -> bool {
        match e {
            Expr::Number(v, _) => v.fract() == 0.0 && v.abs() < 9e15,
            Expr::Bool(_) => true,
            Expr::Ident(n) => int_vars.contains(n),
            Expr::Unary { op: UnaryOp::Neg, operand } => self.expr_is_pure_int(operand, int_vars, blist_vars),
            Expr::Binary { left, op: BinOp::Add | BinOp::Sub | BinOp::Mul, right } => {
                self.expr_is_pure_int(left, int_vars, blist_vars)
                    && self.expr_is_pure_int(right, int_vars, blist_vars)
            }
            Expr::Index { object, index } => {
                matches!(object.as_ref(), Expr::Ident(n) if blist_vars.contains(n))
                    && self.expr_is_pure_int(index, int_vars, blist_vars)
            }
            _ => false,
        }
    }

    fn stmt_touches_list_escaped(stmt: &Stmt, name: &str, ok: &mut bool) {
        fn expr_check(e: &Expr, name: &str, ok: &mut bool) {
            match e {
                Expr::Ident(n) if n == name => { *ok = false; }
                Expr::Call { callee, args, .. } => {
                    if let Expr::Member { object, name: mname } = callee.as_ref() {
                        if matches!(object.as_ref(), Expr::Ident(n) if n == name) {
                            if !matches!(mname.as_str(), "add" | "length" | "reserve" | "clear") {
                                *ok = false;
                            }
                            if mname == "add" {
                                if let Some(a) = args.first() {
                                    if !C99Gen::is_byte_lit(&a.value) {
                                        *ok = false;
                                    }
                                }
                            } else {
                                for a in args { expr_check(&a.value, name, ok); }
                            }
                            return;
                        }
                        expr_check(object, name, ok);
                    } else {
                        expr_check(callee, name, ok);
                    }
                    for a in args { expr_check(&a.value, name, ok); }
                }
                Expr::Index { object, index } => {
                    if !matches!(object.as_ref(), Expr::Ident(n) if n == name) {
                        expr_check(object, name, ok);
                    }
                    expr_check(index, name, ok);
                }
                Expr::Binary { left, right, .. } => {
                    expr_check(left, name, ok);
                    expr_check(right, name, ok);
                }
                Expr::Unary { operand, .. } | Expr::Weak(operand) => expr_check(operand, name, ok),
                Expr::Ternary { cond, then_expr, else_expr } => {
                    expr_check(cond, name, ok);
                    expr_check(then_expr, name, ok);
                    expr_check(else_expr, name, ok);
                }
                Expr::Member { object, .. } => expr_check(object, name, ok),
                Expr::ListLiteral(items) => {
                    for it in items { expr_check(it, name, ok); }
                }
                _ => {}
            }
        }
        if !*ok { return; }
        match stmt {
            Stmt::VarDecl { init: Some(e), .. } | Stmt::Expr(e, _) | Stmt::Return(Some(e), _) => {
                expr_check(e, name, ok);
            }
            Stmt::Assign { value, .. } => expr_check(value, name, ok),
            Stmt::IndexAssign { name: target, index, value, .. } => {
                if target == name && !C99Gen::is_byte_lit(value) {
                    *ok = false;
                }
                expr_check(index, name, ok);
                if target != name { expr_check(value, name, ok); }
            }
            Stmt::If { cond, then_body, else_body, .. } => {
                expr_check(cond, name, ok);
                for s in then_body { Self::stmt_touches_list_escaped(s, name, ok); }
                for s in else_body { Self::stmt_touches_list_escaped(s, name, ok); }
            }
            Stmt::While { cond, body, .. } => {
                expr_check(cond, name, ok);
                for s in body { Self::stmt_touches_list_escaped(s, name, ok); }
            }
            Stmt::Loop { body, .. } => {
                for s in body { Self::stmt_touches_list_escaped(s, name, ok); }
            }
            Stmt::ForRange { start, end, step, body, .. } => {
                expr_check(start, name, ok);
                expr_check(end, name, ok);
                expr_check(step, name, ok);
                for s in body { Self::stmt_touches_list_escaped(s, name, ok); }
            }
            Stmt::ForIn { iter, body, .. } => {
                expr_check(iter, name, ok);
                for s in body { Self::stmt_touches_list_escaped(s, name, ok); }
            }
            _ => {}
        }
    }

    fn collect_func_opts(&self, body: &[Stmt], params: &[(String, CType)]) -> (HashSet<String>, HashSet<String>, HashSet<String>) {
        // 1. Identify non-escaping byte-range local lists (ZgBList)
        let mut blists = HashSet::new();
        for s in body {
            if let Stmt::ListDecl { name, elem_ty, init, .. } = s {
                if matches!(elem_ty, TypeName::Bool) {
                    blists.insert(name.clone());
                } else if matches!(elem_ty, TypeName::Num | TypeName::Int)
                    && init.iter().all(Self::is_byte_lit)
                {
                    let mut ok = true;
                    for st in body {
                        Self::stmt_touches_list_escaped(st, name, &mut ok);
                    }
                    if ok {
                        blists.insert(name.clone());
                    }
                }
            }
        }

        // 2. Identify non-escaping local struct vars (stack SROA)
        let mut stack_structs = HashSet::new();
        for s in body {
            if let Stmt::VarDecl { name, ty: Some(TypeName::Custom(sn)), init: Some(Expr::Call { callee, .. }), .. } = s {
                if self.structs.contains(sn) && matches!(callee.as_ref(), Expr::Ident(cn) if cn == sn) {
                    let mut escapes = false;
                    fn check_esc_expr(e: &Expr, name: &str, escapes: &mut bool) {
                        match e {
                            Expr::Ident(n) if n == name => *escapes = true,
                            Expr::Member { object, .. } => {
                                if !matches!(object.as_ref(), Expr::Ident(n) if n == name) {
                                    check_esc_expr(object, name, escapes);
                                }
                            }
                            Expr::Binary { left, right, .. } => {
                                check_esc_expr(left, name, escapes);
                                check_esc_expr(right, name, escapes);
                            }
                            Expr::Unary { operand, .. } | Expr::Weak(operand) => check_esc_expr(operand, name, escapes),
                            Expr::Call { callee, args, .. } => {
                                check_esc_expr(callee, name, escapes);
                                for a in args { check_esc_expr(&a.value, name, escapes); }
                            }
                            Expr::Index { object, index } => {
                                check_esc_expr(object, name, escapes);
                                check_esc_expr(index, name, escapes);
                            }
                            Expr::Ternary { cond, then_expr, else_expr } => {
                                check_esc_expr(cond, name, escapes);
                                check_esc_expr(then_expr, name, escapes);
                                check_esc_expr(else_expr, name, escapes);
                            }
                            _ => {}
                        }
                    }
                    fn check_esc_stmt(st: &Stmt, name: &str, escapes: &mut bool) {
                        if *escapes { return; }
                        match st {
                            Stmt::VarDecl { name: vn, init: Some(e), .. } => {
                                if vn == name { *escapes = true; } else { check_esc_expr(e, name, escapes); }
                            }
                            Stmt::Assign { name: an, value, .. } => {
                                if an == name { *escapes = true; }
                                check_esc_expr(value, name, escapes);
                            }
                            Stmt::FieldAssign { value, .. } | Stmt::Expr(value, _) | Stmt::Return(Some(value), _) => {
                                check_esc_expr(value, name, escapes);
                            }
                            Stmt::IndexAssign { index, value, .. } => {
                                check_esc_expr(index, name, escapes);
                                check_esc_expr(value, name, escapes);
                            }
                            Stmt::If { cond, then_body, else_body, .. } => {
                                check_esc_expr(cond, name, escapes);
                                for x in then_body { check_esc_stmt(x, name, escapes); }
                                for x in else_body { check_esc_stmt(x, name, escapes); }
                            }
                            Stmt::While { cond, body, .. } => {
                                check_esc_expr(cond, name, escapes);
                                for x in body { check_esc_stmt(x, name, escapes); }
                            }
                            Stmt::Loop { body, .. } => {
                                for x in body { check_esc_stmt(x, name, escapes); }
                            }
                            Stmt::ForRange { start, end, step, body, .. } => {
                                check_esc_expr(start, name, escapes);
                                check_esc_expr(end, name, escapes);
                                check_esc_expr(step, name, escapes);
                                for x in body { check_esc_stmt(x, name, escapes); }
                            }
                            _ => {}
                        }
                    }
                    let mut seen_decl = false;
                    for st in body {
                        if !seen_decl && matches!(st, Stmt::VarDecl { name: vn, .. } if vn == name) {
                            seen_decl = true;
                            continue;
                        }
                        check_esc_stmt(st, name, &mut escapes);
                    }
                    if !escapes {
                        stack_structs.insert(name.clone());
                    }
                }
            }
        }

        // 3. Identify pure-integer local vars (fixed-point shrink)
        let param_names: HashSet<String> = params.iter().map(|(n, _)| n.clone()).collect();
        let mut int_vars = HashSet::new();
        fn collect_decls(stmts: &[Stmt], params: &HashSet<String>, out: &mut HashSet<String>) {
            for s in stmts {
                match s {
                    Stmt::VarDecl { name, ty: Some(TypeName::Num | TypeName::Int), init: Some(_), .. }
                        if !params.contains(name) => { out.insert(name.clone()); }
                    Stmt::ForRange { var, start, end, step, body, .. } => {
                        if C99Gen::is_int_lit(start) && C99Gen::is_int_lit(end) && C99Gen::is_int_lit(step) {
                            out.insert(var.clone());
                        }
                        collect_decls(body, params, out);
                    }
                    Stmt::If { then_body, else_body, .. } => {
                        collect_decls(then_body, params, out);
                        collect_decls(else_body, params, out);
                    }
                    Stmt::While { body, .. } | Stmt::Loop { body, .. } | Stmt::ForIn { body, .. } => {
                        collect_decls(body, params, out);
                    }
                    _ => {}
                }
            }
        }
        collect_decls(body, &param_names, &mut int_vars);
        loop {
            let mut drop_list = Vec::new();
            let check_all = |stmts: &[Stmt], iv: &HashSet<String>, drops: &mut Vec<String>, me: &Self| {
                fn walk(stmts: &[Stmt], iv: &HashSet<String>, bl: &HashSet<String>, drops: &mut Vec<String>, me: &C99Gen) {
                    for s in stmts {
                        match s {
                            Stmt::VarDecl { name, init: Some(e), .. } if iv.contains(name) => {
                                if !me.expr_is_pure_int(e, iv, bl) { drops.push(name.clone()); }
                            }
                            Stmt::Assign { name, op, value, .. } if iv.contains(name) => {
                                if !matches!(op, AssignOp::Assign | AssignOp::AddAssign | AssignOp::SubAssign | AssignOp::MulAssign)
                                    || !me.expr_is_pure_int(value, iv, bl)
                                {
                                    drops.push(name.clone());
                                }
                            }
                            Stmt::If { then_body, else_body, .. } => {
                                walk(then_body, iv, bl, drops, me);
                                walk(else_body, iv, bl, drops, me);
                            }
                            Stmt::While { body, .. } | Stmt::Loop { body, .. } | Stmt::ForRange { body, .. } | Stmt::ForIn { body, .. } => {
                                walk(body, iv, bl, drops, me);
                            }
                            _ => {}
                        }
                    }
                }
                walk(stmts, iv, &blists, drops, me);
            };
            check_all(body, &int_vars, &mut drop_list, self);
            if drop_list.is_empty() { break; }
            let prev = int_vars.len();
            for d in drop_list { int_vars.remove(&d); }
            if int_vars.len() == prev { break; }
        }
        (blists, int_vars, stack_structs)
    }

    fn body_safe_blist_bce(stmts: &[Stmt], blist_name: &str) -> bool {
        let mut uses_idx = false;
        fn walk_expr(e: &Expr, name: &str, uses_idx: &mut bool, safe: &mut bool) {
            if !*safe { return; }
            match e {
                Expr::Call { callee, args, .. } => {
                    if let Expr::Member { object, name: mname } = callee.as_ref() {
                        if matches!(object.as_ref(), Expr::Ident(n) if n == name) {
                            if matches!(mname.as_str(), "add" | "pop" | "clear" | "reserve") {
                                *safe = false;
                                return;
                            }
                        }
                        walk_expr(object, name, uses_idx, safe);
                    }
                    for a in args { walk_expr(&a.value, name, uses_idx, safe); }
                }
                Expr::Index { object, index } => {
                    if matches!(object.as_ref(), Expr::Ident(n) if n == name) {
                        *uses_idx = true;
                    }
                    walk_expr(index, name, uses_idx, safe);
                }
                Expr::Binary { left, right, .. } => {
                    walk_expr(left, name, uses_idx, safe);
                    walk_expr(right, name, uses_idx, safe);
                }
                Expr::Unary { operand, .. } => walk_expr(operand, name, uses_idx, safe),
                Expr::Ternary { cond, then_expr, else_expr } => {
                    walk_expr(cond, name, uses_idx, safe);
                    walk_expr(then_expr, name, uses_idx, safe);
                    walk_expr(else_expr, name, uses_idx, safe);
                }
                _ => {}
            }
        }
        fn walk_stmt(s: &Stmt, name: &str, uses_idx: &mut bool, safe: &mut bool) {
            if !*safe { return; }
            match s {
                Stmt::VarDecl { init: Some(e), .. } | Stmt::Assign { value: e, .. } | Stmt::Expr(e, _) | Stmt::Return(Some(e), _) => {
                    walk_expr(e, name, uses_idx, safe);
                }
                Stmt::IndexAssign { name: target, index, value, .. } => {
                    if target == name { *uses_idx = true; }
                    walk_expr(index, name, uses_idx, safe);
                    walk_expr(value, name, uses_idx, safe);
                }
                Stmt::If { cond, then_body, else_body, .. } => {
                    walk_expr(cond, name, uses_idx, safe);
                    for x in then_body { walk_stmt(x, name, uses_idx, safe); }
                    for x in else_body { walk_stmt(x, name, uses_idx, safe); }
                }
                Stmt::While { cond, body, .. } => {
                    walk_expr(cond, name, uses_idx, safe);
                    for x in body { walk_stmt(x, name, uses_idx, safe); }
                }
                _ => {}
            }
        }
        let mut safe = true;
        for s in stmts { walk_stmt(s, blist_name, &mut uses_idx, &mut safe); }
        safe && uses_idx
    }

    fn find_bce_blist(&self, stmts: &[Stmt]) -> Option<String> {
        let mut names: Vec<String> = self.fn_local_blists.iter().cloned().collect();
        names.sort();
        for n in names {
            if !self.fast_blist_ptrs.contains_key(&n) && Self::body_safe_blist_bce(stmts, &n) {
                return Some(n);
            }
        }
        None
    }

    fn intern_str(&mut self, s: &str) -> String {
        if let Some(sym) = self.str_pool.get(s) {
            return format!("(&{sym})");
        }
        let sym = format!("_zs_{}", self.str_defs.len());
        let ascii_flag = if s.is_ascii() { "ZG_FLAG_ASCII" } else { "ZG_FLAG_NONASCII" };
        let esc = c_escape_str(s);
        let blen = s.len();
        self.str_defs.push(format!(
            "static ZgStr {sym} = {{ {{1, 1, ZG_KIND_STR, 1, ZG_FLAG_IMMORTAL | {ascii_flag}}}, {blen}, (char*){esc}, {{0}} }};"
        ));
        self.str_pool.insert(s.to_string(), sym.clone());
        format!("(&{sym})")
    }

    fn next_tmp(&mut self) -> String {
        let id = self.tmp_id;
        self.tmp_id += 1;
        format!("_zt{id}")
    }

    fn pad(&mut self) {
        for _ in 0..self.indent {
            self.out.push_str("    ");
        }
    }

    fn line(&mut self, s: &str) {
        self.pad();
        self.out.push_str(s);
        self.out.push('\n');
    }

    fn lookup_var(&self, name: &str) -> Option<CType> {
        for scope in self.locals.iter().rev() {
            if let Some(t) = scope.get(name) {
                return Some(t.clone());
            }
        }
        self.globals.get(name).cloned()
    }

    fn define_var(&mut self, name: &str, ty: CType) {
        if let Some(scope) = self.locals.last_mut() {
            scope.insert(name.to_string(), ty);
        } else {
            self.globals.insert(name.to_string(), ty);
        }
    }

    fn var_declared_in_cur_fn(&self, name: &str) -> bool {
        if self.in_main {
            self.globals.contains_key(name) || self.locals.iter().any(|s| s.contains_key(name))
        } else {
            self.locals.iter().any(|s| s.contains_key(name))
        }
    }

    fn infer_expr(&self, expr: &Expr) -> CType {
        match expr {
            Expr::Number(_, _) | Expr::Bool(_) | Expr::Null | Expr::Undefined => CType::Num,
            Expr::Str(_) | Expr::ObjectLiteral(_) => CType::Text,
            Expr::Weak(_) => CType::Weak,
            Expr::Ident(n) => self.lookup_var(n).unwrap_or(CType::Num),
            Expr::ListLiteral(items) => {
                if items.first().is_some_and(|e| matches!(self.infer_expr(e), CType::Text)) {
                    CType::StrList
                } else {
                    CType::NumList
                }
            }
            Expr::Unary { op: UnaryOp::Neg, operand } => {
                if self.infer_expr(operand) == CType::Int { CType::Int } else { CType::Num }
            }
            Expr::Unary { op: UnaryOp::Not | UnaryOp::Fact, .. } => CType::Num,
            Expr::Binary { left, op, right } => match op {
                BinOp::Add => {
                    let lt = self.infer_expr(left);
                    let rt = self.infer_expr(right);
                    if lt == CType::Text || rt == CType::Text {
                        CType::Text
                    } else if lt == CType::Int && rt == CType::Int {
                        CType::Int
                    } else {
                        CType::Num
                    }
                }
                BinOp::Sub | BinOp::Mul => {
                    if self.infer_expr(left) == CType::Int && self.infer_expr(right) == CType::Int {
                        CType::Int
                    } else {
                        CType::Num
                    }
                }
                BinOp::Coalesce => {
                    let lt = self.infer_expr(left);
                    if lt == CType::Num && matches!(left.as_ref(), Expr::Null) {
                        self.infer_expr(right)
                    } else {
                        lt
                    }
                }
                _ => CType::Num,
            },
            Expr::Ternary { then_expr, else_expr, .. } => {
                let tt = self.infer_expr(then_expr);
                if tt == CType::Text || self.infer_expr(else_expr) == CType::Text {
                    CType::Text
                } else {
                    tt
                }
            }
            Expr::Member { object, name } => {
                if let CType::Struct(sn) = self.infer_expr(object) {
                    if let Some(fields) = self.struct_fields.get(&sn) {
                        if let Some((_, ft)) = fields.iter().find(|(fn_, _)| fn_ == name) {
                            return ft.clone();
                        }
                    }
                }
                CType::Num
            }
            Expr::Index { object, .. } => match self.infer_expr(object) {
                CType::StrList | CType::StrMap => CType::Text,
                CType::ByteList => CType::Int,
                _ => CType::Num,
            },
            Expr::Call { callee, .. } => {
                if let Expr::Ident(n) = callee.as_ref() {
                    if n == "toText" || n == "typeof" {
                        return CType::Text;
                    }
                    if n == "toNum" || n == "random" {
                        return CType::Num;
                    }
                    if self.structs.contains(n) {
                        return CType::Struct(n.clone());
                    }
                    if let Some(sig) = self.fn_sigs.get(n) {
                        return sig.ret.clone();
                    }
                }
                if let Expr::Member { object, name } = callee.as_ref() {
                    if let Expr::Ident(m) = object.as_ref() {
                        match (m.as_str(), name.as_str()) {
                            ("fs", "readText") => return CType::Text,
                            ("fs", "listDir") => return CType::StrList,
                            ("sys", "os" | "cwd" | "env" | "exec" | "arg" | "readLine" | "readExact") => return CType::Text,
                            ("sys", "argc" | "execCode" | "sleep" | "printRaw") => return CType::Num,
                            ("ffi", "callText" | "readText") => return CType::Text,
                            ("ffi", _) => return CType::Num,
                            ("time", "now" | "ms") => return CType::Num,
                            ("math" | "stat" | "vec" | "arc", _) => return CType::Num,
                            _ => {}
                        }
                    }
                    let obj_ty = self.infer_expr(object);
                    match (obj_ty, name.as_str()) {
                        (CType::Text, "upper" | "lower" | "trim" | "replace" | "replaceAll" | "charAt" | "slice" | "repeat") => return CType::Text,
                        (CType::Text, "split") => return CType::StrList,
                        (CType::Text, "toNum" | "length" | "contains" | "startsWith" | "endsWith" | "indexOf" | "lastIndexOf") => return CType::Num,
                        (CType::StrList, "pop" | "join" | "first" | "last") => return CType::Text,
                        (CType::NumMap | CType::StrMap, "keys") => return CType::StrList,
                        _ => {}
                    }
                }
                CType::Num
            }
            _ => CType::Num,
        }
    }

    fn split_interp(s: &str) -> Vec<(bool, String)> {
        let mut out = Vec::new();
        let mut buf = String::new();
        let chars: Vec<char> = s.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            if chars[i] == '{' {
                if !buf.is_empty() {
                    out.push((false, std::mem::take(&mut buf)));
                }
                i += 1;
                let mut depth = 1usize;
                let mut expr_s = String::new();
                while i < chars.len() && depth > 0 {
                    if chars[i] == '{' {
                        depth += 1;
                        expr_s.push(chars[i]);
                    } else if chars[i] == '}' {
                        depth -= 1;
                        if depth > 0 {
                            expr_s.push(chars[i]);
                        }
                    } else {
                        expr_s.push(chars[i]);
                    }
                    i += 1;
                }
                if depth > 0 {
                    out.push((false, format!("{{{expr_s}")));
                } else {
                    out.push((true, expr_s));
                }
            } else {
                buf.push(chars[i]);
                i += 1;
            }
        }
        if !buf.is_empty() {
            out.push((false, buf));
        }
        out
    }

    fn parse_interp(src: &str) -> Option<Expr> {
        let wrapped = format!("<!DOCTYPE app.windows>\nvar __t = {src}\n");
        let toks = crate::lexer::tokenize(&wrapped).ok()?;
        let prog = crate::parser::parse(&toks).ok()?;
        if let Some(Stmt::VarDecl { init: Some(e), .. }) = prog.stmts.first() {
            Some(e.clone())
        } else {
            None
        }
    }

    fn emit_str_expr(&mut self, s: &str) -> String {
        if !s.contains('{') {
            return self.intern_str(s);
        }
        let segs = Self::split_interp(s);
        let mut acc: Option<String> = None;
        for (is_expr, seg) in segs {
            if is_expr {
                if let Some(sub) = Self::parse_interp(&seg) {
                    if self.infer_expr(&sub) == CType::Num {
                        if let Some(prev) = acc {
                            let v = self.emit_expr(&sub);
                            acc = Some(format!("zg_str_concat_num({prev}, {v})"));
                            continue;
                        }
                    }
                    let part = self.emit_as_text(&sub);
                    acc = Some(match acc {
                        None => part,
                        Some(prev) => format!("zg_str_concat({prev}, {part})"),
                    });
                } else {
                    let part = self.intern_str(&format!("{{{seg}}}"));
                    acc = Some(match acc {
                        None => part,
                        Some(prev) => format!("zg_str_concat({prev}, {part})"),
                    });
                }
            } else {
                let part = self.intern_str(&seg);
                acc = Some(match acc {
                    None => part,
                    Some(prev) => format!("zg_str_concat({prev}, {part})"),
                });
            }
        }
        acc.unwrap_or_else(|| self.intern_str(""))
    }

    fn emit_as_text(&mut self, expr: &Expr) -> String {
        match self.infer_expr(expr) {
            CType::Text => self.emit_expr(expr),
            CType::Int => {
                let v = self.emit_expr(expr);
                format!("zg_num_to_str((double)({v}))")
            }
            _ => {
                let v = self.emit_expr(expr);
                format!("zg_num_to_str({v})")
            }
        }
    }

    fn emit_as_int(&mut self, expr: &Expr) -> String {
        if let Expr::Number(v, _) = expr {
            if v.fract() == 0.0 && v.abs() < 9e15 {
                return format!("{}LL", *v as i64);
            }
        }
        if let Expr::Bool(b) = expr {
            return if *b { "1LL".to_string() } else { "0LL".to_string() };
        }
        match self.infer_expr(expr) {
            CType::Int => self.emit_expr(expr),
            CType::Text => {
                let s = self.emit_expr(expr);
                format!("(int64_t)zg_str_to_num({s})")
            }
            _ => {
                let v = self.emit_expr(expr);
                format!("(int64_t)({v})")
            }
        }
    }

    fn emit_as_num(&mut self, expr: &Expr) -> String {
        match self.infer_expr(expr) {
            CType::Text => {
                let s = self.emit_expr(expr);
                format!("zg_str_to_num({s})")
            }
            CType::Int => {
                let v = self.emit_expr(expr);
                format!("((double)({v}))")
            }
            _ => self.emit_expr(expr),
        }
    }

    fn emit_cond(&mut self, expr: &Expr) -> String {
        match expr {
            Expr::Bool(b) => if *b { "1".to_string() } else { "0".to_string() },
            Expr::Unary { op: UnaryOp::Not, operand } => format!("!({})", self.emit_cond(operand)),
            Expr::Binary { left, op, right } => {
                let lt = self.infer_expr(left);
                let rt = self.infer_expr(right);
                match op {
                    BinOp::And => format!("(({}) && ({}))", self.emit_cond(left), self.emit_cond(right)),
                    BinOp::Or => format!("(({}) || ({}))", self.emit_cond(left), self.emit_cond(right)),
                    BinOp::Eq | BinOp::NotEq | BinOp::Lt | BinOp::LtEq | BinOp::Gt | BinOp::GtEq => {
                        if matches!(op, BinOp::Eq | BinOp::NotEq) && (lt == CType::Text || rt == CType::Text) {
                            let a = self.emit_as_text(left);
                            let b = self.emit_as_text(right);
                            if *op == BinOp::Eq { format!("(zg_str_eq({a}, {b}) != 0.0)") }
                            else { format!("(zg_str_eq({a}, {b}) == 0.0)") }
                        } else if lt == CType::Text || rt == CType::Text {
                            let sym = match op {
                                BinOp::Eq => "==", BinOp::NotEq => "!=", BinOp::Lt => "<",
                                BinOp::LtEq => "<=", BinOp::Gt => ">", _ => ">=",
                            };
                            format!("(({}) {sym} ({}))", self.emit_as_num(left), self.emit_as_num(right))
                        } else if lt == CType::Int && (rt == CType::Int || Self::is_int_lit(right)) {
                            let sym = match op {
                                BinOp::Eq => "==", BinOp::NotEq => "!=", BinOp::Lt => "<",
                                BinOp::LtEq => "<=", BinOp::Gt => ">", _ => ">=",
                            };
                            format!("(({}) {sym} ({}))", self.emit_as_int(left), self.emit_as_int(right))
                        } else if rt == CType::Int && Self::is_int_lit(left) {
                            let sym = match op {
                                BinOp::Eq => "==", BinOp::NotEq => "!=", BinOp::Lt => "<",
                                BinOp::LtEq => "<=", BinOp::Gt => ">", _ => ">=",
                            };
                            format!("(({}) {sym} ({}))", self.emit_as_int(left), self.emit_as_int(right))
                        } else {
                            let sym = match op {
                                BinOp::Eq => "==", BinOp::NotEq => "!=", BinOp::Lt => "<",
                                BinOp::LtEq => "<=", BinOp::Gt => ">", _ => ">=",
                            };
                            format!("(({}) {sym} ({}))", self.emit_as_num(left), self.emit_as_num(right))
                        }
                    }
                    _ => format!("(({}) != 0.0)", self.emit_as_num(expr)),
                }
            }
            Expr::Member { object, name } if name == "NaN" => {
                format!("isnan({})", self.emit_as_num(object))
            }
            _ => {
                if self.infer_expr(expr) == CType::Int {
                    format!("(({}) != 0)", self.emit_expr(expr))
                } else {
                    format!("(({}) != 0.0)", self.emit_as_num(expr))
                }
            }
        }
    }

    fn emit_expr(&mut self, expr: &Expr) -> String {
        match expr {
            Expr::Number(v, _) => {
                if v.is_nan() {
                    "NAN".to_string()
                } else if v.is_infinite() {
                    if *v > 0.0 { "INFINITY".to_string() } else { "(-INFINITY)".to_string() }
                } else if v.fract() == 0.0 && v.abs() < 1e15 {
                    format!("{:.1}", v)
                } else {
                    format!("{:?}", v)
                }
            }
            Expr::Bool(b) => if *b { "1.0".to_string() } else { "0.0".to_string() },
            Expr::Null | Expr::Undefined => "0.0".to_string(),
            Expr::Str(s) => self.emit_str_expr(s),
            Expr::Ident(n) => mangle_var(n),
            Expr::Weak(inner) => {
                let target = self.emit_expr(inner);
                format!("zg_weak_new((void*)({target}))")
            }
            Expr::Unary { op, operand } => match op {
                UnaryOp::Neg => format!("(-({}))", self.emit_as_num(operand)),
                UnaryOp::Not => format!("(({}) == 0.0 ? 1.0 : 0.0)", self.emit_as_num(operand)),
                UnaryOp::Fact => format!("zg_math_fact({})", self.emit_as_num(operand)),
            },
            Expr::Binary { left, op, right } => {
                let lt = self.infer_expr(left);
                let rt = self.infer_expr(right);
                match op {
                    BinOp::Add if lt == CType::Text || rt == CType::Text => {
                        if lt == CType::Text {
                            if let Expr::Call { callee, args, .. } = right.as_ref() {
                                if matches!(callee.as_ref(), Expr::Ident(fn_) if fn_ == "toText")
                                    && args.len() == 1
                                {
                                    let at = self.infer_expr(&args[0].value);
                                    if at == CType::Int {
                                        let a = self.emit_expr(left);
                                        let v = self.emit_expr(&args[0].value);
                                        return format!("zg_str_concat_i64({a}, {v})");
                                    } else if at == CType::Num {
                                        let a = self.emit_expr(left);
                                        let v = self.emit_expr(&args[0].value);
                                        return format!("zg_str_concat_num({a}, {v})");
                                    }
                                }
                            }
                            if rt == CType::Int {
                                let a = self.emit_expr(left);
                                let v = self.emit_expr(right);
                                return format!("zg_str_concat_i64({a}, {v})");
                            }
                            if rt == CType::Num {
                                let a = self.emit_expr(left);
                                let v = self.emit_expr(right);
                                return format!("zg_str_concat_num({a}, {v})");
                            }
                        }
                        let a = self.emit_as_text(left);
                        let b = self.emit_as_text(right);
                        format!("zg_str_concat({a}, {b})")
                    }
                    BinOp::Eq if lt == CType::Text || rt == CType::Text => {
                        let a = self.emit_as_text(left);
                        let b = self.emit_as_text(right);
                        format!("zg_str_eq({a}, {b})")
                    }
                    BinOp::NotEq if lt == CType::Text || rt == CType::Text => {
                        let a = self.emit_as_text(left);
                        let b = self.emit_as_text(right);
                        format!("(zg_str_eq({a}, {b}) == 0.0 ? 1.0 : 0.0)")
                    }
                    BinOp::Add if lt == CType::Int && rt == CType::Int => {
                        format!("(({}) + ({}))", self.emit_expr(left), self.emit_expr(right))
                    }
                    BinOp::Sub if lt == CType::Int && rt == CType::Int => {
                        format!("(({}) - ({}))", self.emit_expr(left), self.emit_expr(right))
                    }
                    BinOp::Mul if lt == CType::Int && rt == CType::Int => {
                        format!("(({}) * ({}))", self.emit_expr(left), self.emit_expr(right))
                    }
                    BinOp::Add => format!("(({}) + ({}))", self.emit_as_num(left), self.emit_as_num(right)),
                    BinOp::Sub => format!("(({}) - ({}))", self.emit_as_num(left), self.emit_as_num(right)),
                    BinOp::Mul => format!("(({}) * ({}))", self.emit_as_num(left), self.emit_as_num(right)),
                    BinOp::Div => format!("(({}) / ({}))", self.emit_as_num(left), self.emit_as_num(right)),
                    BinOp::Mod => format!("fmod(({}), ({}))", self.emit_as_num(left), self.emit_as_num(right)),
                    BinOp::Pow => format!("pow(({}), ({}))", self.emit_as_num(left), self.emit_as_num(right)),
                    BinOp::Eq => format!("(({}) == ({}) ? 1.0 : 0.0)", self.emit_as_num(left), self.emit_as_num(right)),
                    BinOp::NotEq => format!("(({}) != ({}) ? 1.0 : 0.0)", self.emit_as_num(left), self.emit_as_num(right)),
                    BinOp::Lt => format!("(({}) < ({}) ? 1.0 : 0.0)", self.emit_as_num(left), self.emit_as_num(right)),
                    BinOp::LtEq => format!("(({}) <= ({}) ? 1.0 : 0.0)", self.emit_as_num(left), self.emit_as_num(right)),
                    BinOp::Gt => format!("(({}) > ({}) ? 1.0 : 0.0)", self.emit_as_num(left), self.emit_as_num(right)),
                    BinOp::GtEq => format!("(({}) >= ({}) ? 1.0 : 0.0)", self.emit_as_num(left), self.emit_as_num(right)),
                    BinOp::And => format!("((({}) != 0.0 && ({}) != 0.0) ? 1.0 : 0.0)", self.emit_as_num(left), self.emit_as_num(right)),
                    BinOp::Or => format!("((({}) != 0.0 || ({}) != 0.0) ? 1.0 : 0.0)", self.emit_as_num(left), self.emit_as_num(right)),
                    BinOp::Coalesce => {
                        if lt == CType::Text {
                            let a = self.emit_expr(left);
                            let b = self.emit_as_text(right);
                            format!("(({a}) != NULL ? ({a}) : ({b}))")
                        } else {
                            let a = self.emit_expr(left);
                            let b = self.emit_as_num(right);
                            format!("((({a}) != 0.0) ? ({a}) : ({b}))")
                        }
                    }
                }
            }
            Expr::Ternary { cond, then_expr, else_expr } => {
                let c = self.emit_as_num(cond);
                if self.infer_expr(then_expr) == CType::Text || self.infer_expr(else_expr) == CType::Text {
                    let t = self.emit_as_text(then_expr);
                    let e = self.emit_as_text(else_expr);
                    format!("(({c}) != 0.0 ? ({t}) : ({e}))")
                } else {
                    let t = self.emit_as_num(then_expr);
                    let e = self.emit_as_num(else_expr);
                    format!("(({c}) != 0.0 ? ({t}) : ({e}))")
                }
            }
            Expr::Member { object, name } => {
                if let Expr::Ident(m) = object.as_ref() {
                    if m == "math" {
                        return match name.as_str() {
                            "PI" => "3.14159265358979323846".to_string(),
                            "E" => "2.71828182845904523536".to_string(),
                            "TAU" => "6.28318530717958647692".to_string(),
                            _ => "0.0".to_string(),
                        };
                    }
                }
                if name == "NaN" {
                    let v = self.emit_as_num(object);
                    return format!("(isnan({v}) ? 1.0 : 0.0)");
                }
                let o = self.emit_expr(object);
                format!("({o})->{}", mangle_var(name))
            }
            Expr::Index { object, index } => {
                let ot = self.infer_expr(object);
                let o = self.emit_expr(object);
                match ot {
                    CType::ByteList => {
                        let i = self.emit_as_int(index);
                        if let Expr::Ident(n) = object.as_ref() {
                            if let Some(ptr) = self.fast_blist_ptrs.get(n) {
                                return format!("((int64_t){ptr}[{i}])");
                            }
                        }
                        format!("zg_blist_get_i({o}, {i})")
                    }
                    CType::StrList => {
                        let i = self.emit_as_num(index);
                        format!("zg_slist_get({o}, {i})")
                    }
                    CType::NumMap => {
                        let k = self.emit_as_text(index);
                        format!("zg_map_get({o}, {k})")
                    }
                    CType::StrMap => {
                        let k = self.emit_as_text(index);
                        format!("zg_smap_get({o}, {k})")
                    }
                    _ => {
                        if self.infer_expr(index) == CType::Int {
                            let i = self.emit_expr(index);
                            format!("zg_list_get_i({o}, {i})")
                        } else {
                            let i = self.emit_as_num(index);
                            format!("zg_list_get({o}, {i})")
                        }
                    }
                }
            }
            Expr::ListLiteral(items) => {
                let is_str = items.first().is_some_and(|e| self.infer_expr(e) == CType::Text);
                if is_str {
                    let tmp = self.next_tmp();
                    self.line(&format!("ZgSList *{tmp} = zg_slist_new();"));
                    for it in items {
                        let v = self.emit_as_text(it);
                        self.line(&format!("zg_slist_add({tmp}, {v});"));
                    }
                    tmp
                } else {
                    let tmp = self.next_tmp();
                    self.line(&format!("ZgList *{tmp} = zg_list_new();"));
                    for it in items {
                        let v = self.emit_as_num(it);
                        self.line(&format!("zg_list_add({tmp}, {v});"));
                    }
                    tmp
                }
            }
            Expr::Call { callee, args, .. } => self.emit_call(callee, args),
            _ => "0.0".to_string(),
        }
    }

    fn emit_call(&mut self, callee: &Expr, args: &[crate::ast::CallArg]) -> String {
        if let Expr::Ident(n) = callee {
            match n.as_str() {
                "toText" => {
                    let a = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                    return a;
                }
                "toNum" => {
                    let a = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                    return a;
                }
                "random" => {
                    let a = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                    let b = args.get(1).map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "1.0".to_string());
                    return format!("zg_random({a}, {b})");
                }
                "assert" => {
                    let a = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                    return format!("(zg_assert({a}), 0.0)");
                }
                "assertEq" => {
                    let a = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                    let b = args.get(1).map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                    return format!("(zg_assert_eq({a}, {b}), 0.0)");
                }
                "assertNe" => {
                    let a = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                    let b = args.get(1).map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                    return format!("(zg_assert_ne({a}, {b}), 0.0)");
                }
                "print" => {
                    if let Some(a) = args.first() {
                        if let Expr::Str(raw) = &a.value {
                            if raw.contains('{') {
                                for (is_expr, seg) in Self::split_interp(raw) {
                                    if is_expr {
                                        if let Some(sub) = Self::parse_interp(&seg) {
                                            if self.infer_expr(&sub) == CType::Text {
                                                let v = self.emit_expr(&sub);
                                                self.line(&format!("zg_print_str({v});"));
                                            } else {
                                                let v = self.emit_expr(&sub);
                                                self.line(&format!("zg_print_num({v});"));
                                            }
                                        }
                                    } else if !seg.is_empty() {
                                        let lit = self.intern_str(&seg);
                                        self.line(&format!("zg_print_str({lit});"));
                                    }
                                }
                            } else {
                                let lit = self.intern_str(raw);
                                self.line(&format!("zg_print_str({lit});"));
                            }
                        } else if self.infer_expr(&a.value) == CType::Text {
                            let v = self.emit_expr(&a.value);
                            self.line(&format!("zg_print_str({v});"));
                        } else {
                            let v = self.emit_expr(&a.value);
                            self.line(&format!("zg_print_num({v});"));
                        }
                    }
                    return "zg_println()".to_string();
                }
                _ => {}
            }
            if self.structs.contains(n) {
                let sname = format!("ZgStruct_{}", mangle_raw(n));
                let tmp = self.next_tmp();
                self.line(&format!("{sname} *{tmp} = ({sname}*)calloc(1, sizeof({sname}));"));
                self.line(&format!("zg_arc_init(&{tmp}->arc, ZG_KIND_STRUCT);"));
                let fields = self.struct_fields.get(n).cloned().unwrap_or_default();
                for (i, arg) in args.iter().enumerate() {
                    let fname = arg
                        .name
                        .clone()
                        .or_else(|| fields.get(i).map(|(fn_, _)| fn_.clone()))
                        .unwrap_or_default();
                    let val = self.emit_expr(&arg.value);
                    self.line(&format!("{tmp}->{} = {val};", mangle_var(&fname)));
                }
                return tmp;
            }
            let sig = self.fn_sigs.get(n).cloned();
            let mut vals = Vec::new();
            for (i, a) in args.iter().enumerate() {
                let want = sig.as_ref().and_then(|s| s.params.get(i)).map(|(_, t)| t.clone());
                let v = match want {
                    Some(CType::Text) => self.emit_as_text(&a.value),
                    Some(CType::Num) => self.emit_as_num(&a.value),
                    _ => self.emit_expr(&a.value),
                };
                vals.push(v);
            }
            return format!("{}({})", mangle_fn(n), vals.join(", "));
        }

        if let Expr::Member { object, name } = callee {
            if let Expr::Ident(m) = object.as_ref() {
                match m.as_str() {
                    "math" => {
                        let a0 = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                        let a1 = args.get(1).map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                        let a2 = args.get(2).map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                        return match name.as_str() {
                            "sqrt" => format!("sqrt({a0})"),
                            "abs" => format!("fabs({a0})"),
                            "floor" => format!("floor({a0})"),
                            "ceil" => format!("ceil({a0})"),
                            "round" => format!("round({a0})"),
                            "trunc" => format!("trunc({a0})"),
                            "pow" => format!("pow({a0}, {a1})"),
                            "max" => format!("fmax({a0}, {a1})"),
                            "min" => format!("fmin({a0}, {a1})"),
                            "sin" => format!("sin({a0})"),
                            "cos" => format!("cos({a0})"),
                            "tan" => format!("tan({a0})"),
                            "asin" => format!("asin({a0})"),
                            "acos" => format!("acos({a0})"),
                            "atan" => format!("atan({a0})"),
                            "atan2" => format!("atan2({a0}, {a1})"),
                            "sinh" => format!("sinh({a0})"),
                            "cosh" => format!("cosh({a0})"),
                            "tanh" => format!("tanh({a0})"),
                            "cbrt" => format!("cbrt({a0})"),
                            "hypot" => format!("hypot({a0}, {a1})"),
                            "ln" => format!("log({a0})"),
                            "log" => format!("log10({a0})"),
                            "log2" => format!("log2({a0})"),
                            "exp" => format!("exp({a0})"),
                            "fact" => format!("zg_math_fact({a0})"),
                            "clamp" => format!("zg_math_clamp({a0}, {a1}, {a2})"),
                            "lerp" => format!("zg_math_lerp({a0}, {a1}, {a2})"),
                            "deg" => format!("zg_math_deg({a0})"),
                            "rad" => format!("zg_math_rad({a0})"),
                            "sign" => format!("zg_math_sign({a0})"),
                            "gcd" => format!("zg_math_gcd({a0}, {a1})"),
                            "lcm" => format!("zg_math_lcm({a0}, {a1})"),
                            _ => "0.0".to_string(),
                        };
                    }
                    "stat" => {
                        let l = args.first().map(|a| self.emit_expr(&a.value)).unwrap_or_else(|| "NULL".to_string());
                        return match name.as_str() {
                            "sum" => format!("zg_stat_sum({l})"),
                            "mean" => format!("zg_stat_mean({l})"),
                            "min" => format!("zg_stat_min({l})"),
                            "max" => format!("zg_stat_max({l})"),
                            _ => "0.0".to_string(),
                        };
                    }
                    "fs" => {
                        let a0 = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                        let a1 = args.get(1).map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                        return match name.as_str() {
                            "readText" => format!("zg_fs_read_text({a0})"),
                            "writeText" => format!("zg_fs_write_text({a0}, {a1})"),
                            "appendText" => format!("zg_fs_append_text({a0}, {a1})"),
                            "exists" => format!("zg_fs_exists({a0})"),
                            "delete" => format!("zg_fs_delete({a0})"),
                            "mkdir" => format!("zg_fs_mkdir({a0})"),
                            _ => "0.0".to_string(),
                        };
                    }
                    "sys" => {
                        return match name.as_str() {
                            "argc" => "zg_sys_argc()".to_string(),
                            "arg" => {
                                let i = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                                format!("zg_sys_arg({i})")
                            }
                            "os" => "zg_sys_os()".to_string(),
                            "cwd" => "zg_sys_cwd()".to_string(),
                            "env" => {
                                let k = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                                format!("zg_sys_env({k})")
                            }
                            "exec" => {
                                let c = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                                format!("zg_sys_exec({c})")
                            }
                            "execCode" => {
                                let c = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                                format!("zg_sys_exec_code({c})")
                            }
                            "sleep" => {
                                let ms = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                                format!("(zg_sys_sleep({ms}), 0.0)")
                            }
                            "readLine" => "zg_sys_read_line()".to_string(),
                            "readExact" => {
                                let n = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                                format!("zg_sys_read_exact({n})")
                            }
                            "printRaw" => {
                                let s = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                                format!("(zg_sys_print_raw({s}), 0.0)")
                            }
                            _ => "0.0".to_string(),
                        };
                    }
                    "ffi" => {
                        let emit_ffi_args = |gen: &mut C99Gen, extra: &[crate::ast::CallArg]| {
                            let mut nums = Vec::new();
                            let mut strs = Vec::new();
                            for a in extra {
                                if gen.infer_expr(&a.value) == CType::Text {
                                    strs.push(gen.emit_as_text(&a.value));
                                } else {
                                    nums.push(gen.emit_as_num(&a.value));
                                }
                            }
                            while nums.len() < 4 { nums.push("0.0".to_string()); }
                            while strs.len() < 2 { strs.push("zg_str_lit(\"\")".to_string()); }
                            (nums, strs)
                        };
                        return match name.as_str() {
                            "open" => {
                                let p = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                                format!("zg_ffi_open({p})")
                            }
                            "close" => {
                                let id = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                                format!("zg_ffi_close({id})")
                            }
                            "sym" => {
                                let id = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                                let nm = args.get(1).map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                                format!("zg_ffi_sym({id}, {nm})")
                            }
                            "alloc" => {
                                let b = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                                format!("zg_ffi_alloc({b})")
                            }
                            "free" => {
                                let p = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                                format!("zg_ffi_free({p})")
                            }
                            "writeText" => {
                                let p = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                                let s = args.get(1).map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                                format!("zg_ffi_write_text({p}, {s})")
                            }
                            "readText" => {
                                let p = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                                format!("zg_ffi_read_text({p})")
                            }
                            "callNum" | "callVoid" => {
                                let fid = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                                let sig = args.get(1).map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                                let rest = if args.len() > 2 { &args[2..] } else { &[] };
                                let (nums, strs) = emit_ffi_args(self, rest);
                                format!("zg_ffi_call_num({fid}, {sig}, {}, {}, {}, {}, {}, {})", nums[0], nums[1], nums[2], nums[3], strs[0], strs[1])
                            }
                            "callText" => {
                                let fid = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                                let sig = args.get(1).map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                                let rest = if args.len() > 2 { &args[2..] } else { &[] };
                                let (nums, strs) = emit_ffi_args(self, rest);
                                format!("zg_ffi_call_text({fid}, {sig}, {}, {}, {}, {})", nums[0], nums[1], strs[0], strs[1])
                            }
                            _ => "0.0".to_string(),
                        };
                    }
                    "time" => {
                        return match name.as_str() {
                            "now" => "zg_time_now()".to_string(),
                            "ms" => "zg_time_ms()".to_string(),
                            _ => "0.0".to_string(),
                        };
                    }
                    "arc" => {
                        let p = args.first().map(|a| self.emit_expr(&a.value)).unwrap_or_else(|| "NULL".to_string());
                        return match name.as_str() {
                            "retain" => format!("(zg_retain((void*)({p})), 0.0)"),
                            "release" => format!("(zg_release((void*)({p})), 0.0)"),
                            "strongCount" => format!("zg_strong_count((void*)({p}))"),
                            "weakCount" => format!("zg_weak_count((void*)({p}))"),
                            "liveCount" => "zg_live_count()".to_string(),
                            _ => "0.0".to_string(),
                        };
                    }
                    _ => {}
                }
            }

            let ot = self.infer_expr(object);
            let o = self.emit_expr(object);
            match ot {
                CType::Text => match name.as_str() {
                    "length" => return format!("zg_str_len({o})"),
                    "upper" => return format!("zg_str_upper({o})"),
                    "lower" => return format!("zg_str_lower({o})"),
                    "trim" => return format!("zg_str_trim({o})"),
                    "toNum" => return format!("zg_str_to_num({o})"),
                    "contains" => {
                        let a = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                        return format!("zg_str_contains({o}, {a})");
                    }
                    "startsWith" => {
                        let a = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                        return format!("zg_str_starts_with({o}, {a})");
                    }
                    "endsWith" => {
                        let a = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                        return format!("zg_str_ends_with({o}, {a})");
                    }
                    "indexOf" => {
                        let a = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                        return format!("zg_str_index_of({o}, {a})");
                    }
                    "lastIndexOf" => {
                        let a = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                        return format!("zg_str_last_index_of({o}, {a})");
                    }
                    "charAt" => {
                        let i = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                        return format!("zg_str_char_at({o}, {i})");
                    }
                    "slice" => {
                        let a = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                        let b = args.get(1).map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| format!("zg_str_len({o})"));
                        return format!("zg_str_slice({o}, {a}, {b})");
                    }
                    "replace" | "replaceAll" => {
                        let a = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                        let b = args.get(1).map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                        return format!("zg_str_replace({o}, {a}, {b})");
                    }
                    "repeat" => {
                        let n = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "1.0".to_string());
                        return format!("zg_str_repeat({o}, {n})");
                    }
                    "split" => {
                        let s = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\",\")".to_string());
                        return format!("zg_str_split({o}, {s})");
                    }
                    _ => {}
                },
                CType::ByteList => match name.as_str() {
                    "length" => return format!("zg_blist_len({o})"),
                    "add" => {
                        let v = args.first().map(|a| self.emit_as_int(&a.value)).unwrap_or_else(|| "0LL".to_string());
                        return format!("(zg_blist_add({o}, {v}), 0.0)");
                    }
                    "reserve" => {
                        let v = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                        return format!("(zg_blist_reserve({o}, {v}), 0.0)");
                    }
                    "pop" => return format!("((double)zg_blist_pop({o}))"),
                    "clear" => return format!("(zg_blist_clear({o}), 0.0)"),
                    "sort" => return format!("(zg_blist_sort({o}), 0.0)"),
                    _ => {}
                },
                CType::NumList => match name.as_str() {
                    "length" => return format!("zg_list_len({o})"),
                    "add" => {
                        let v = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                        return format!("(zg_list_add({o}, {v}), 0.0)");
                    }
                    "reserve" => {
                        let v = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                        return format!("(zg_list_reserve({o}, {v}), 0.0)");
                    }
                    "pop" => return format!("zg_list_pop({o})"),
                    "clear" => return format!("(zg_list_clear({o}), 0.0)"),
                    "contains" => {
                        let v = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                        return format!("zg_list_contains({o}, {v})");
                    }
                    "indexOf" => {
                        let v = args.first().map(|a| self.emit_as_num(&a.value)).unwrap_or_else(|| "0.0".to_string());
                        return format!("zg_list_index_of({o}, {v})");
                    }
                    "reverse" => return format!("(zg_list_reverse({o}), 0.0)"),
                    "sort" => return format!("(zg_list_sort({o}), 0.0)"),
                    _ => {}
                },
                CType::StrList => match name.as_str() {
                    "length" => return format!("zg_slist_len({o})"),
                    "add" => {
                        let v = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                        return format!("(zg_slist_add({o}, {v}), 0.0)");
                    }
                    "pop" => return format!("zg_slist_pop({o})"),
                    "clear" => return format!("(zg_slist_clear({o}), 0.0)"),
                    "contains" => {
                        let v = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                        return format!("zg_slist_contains({o}, {v})");
                    }
                    "indexOf" => {
                        let v = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                        return format!("zg_slist_index_of({o}, {v})");
                    }
                    "join" => {
                        let s = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                        return format!("zg_slist_join({o}, {s})");
                    }
                    "first" => return format!("zg_slist_get({o}, 0.0)"),
                    "last" => return format!("zg_slist_get({o}, zg_slist_len({o}) - 1.0)"),
                    _ => {}
                },
                CType::NumMap => match name.as_str() {
                    "length" => return format!("zg_map_len({o})"),
                    "has" => {
                        let k = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                        return format!("zg_map_has({o}, {k})");
                    }
                    "remove" => {
                        let k = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                        return format!("(zg_map_remove({o}, {k}), 0.0)");
                    }
                    "clear" => return format!("(zg_map_clear({o}), 0.0)"),
                    "keys" => return format!("zg_map_keys({o})"),
                    _ => {}
                },
                CType::StrMap => match name.as_str() {
                    "length" => return format!("zg_smap_len({o})"),
                    "has" => {
                        let k = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                        return format!("zg_smap_has({o}, {k})");
                    }
                    "remove" => {
                        let k = args.first().map(|a| self.emit_as_text(&a.value)).unwrap_or_else(|| "zg_str_lit(\"\")".to_string());
                        return format!("(zg_smap_remove({o}, {k}), 0.0)");
                    }
                    "clear" => return format!("(zg_smap_clear({o}), 0.0)"),
                    "keys" => return format!("zg_smap_keys({o})"),
                    _ => {}
                },
                CType::Weak if name == "upgrade" => {
                    return format!("zg_weak_upgrade({o})");
                }
                _ => {}
            }
        }
        "0.0".to_string()
    }

    fn emit_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Pub(inner) => self.emit_stmt(inner),
            Stmt::Ext { .. } | Stmt::Use { .. } | Stmt::FuncDecl { .. } | Stmt::TypeDecl { .. } | Stmt::EnumDecl { .. } => {}
            Stmt::VarDecl { name, ty, init, .. } => {
                // Non-escaping local struct stack allocation (SROA)
                if !self.in_main && self.fn_stack_structs.contains(name) {
                    if let (Some(TypeName::Custom(sn)), Some(Expr::Call { args, .. })) = (ty, init) {
                        let sname = format!("ZgStruct_{}", mangle_raw(sn));
                        let stk = format!("_stk_{}", mangle_raw(name));
                        let fields = self.struct_fields.get(sn).cloned().unwrap_or_default();
                        let mut finits = Vec::new();
                        for (i, arg) in args.iter().enumerate() {
                            let fname = arg
                                .name
                                .clone()
                                .or_else(|| fields.get(i).map(|(fn_, _)| fn_.clone()))
                                .unwrap_or_default();
                            let val = self.emit_expr(&arg.value);
                            finits.push(format!(".{} = {val}", mangle_var(&fname)));
                        }
                        let rest = if finits.is_empty() { String::new() } else { format!(", {}", finits.join(", ")) };
                        self.define_var(name, CType::Struct(sn.clone()));
                        self.line(&format!("{sname} {stk} = {{ .arc = {{1, 1, ZG_KIND_STRUCT, 1, ZG_FLAG_IMMORTAL}}{rest} }};"));
                        self.line(&format!("{sname}* {} = &{stk};", mangle_var(name)));
                        return;
                    }
                }
                let cty = if !self.in_main && self.fn_local_ints.contains(name) {
                    CType::Int
                } else {
                    ty.as_ref()
                        .map(|t| CType::from_type_name(t, &self.structs))
                        .or_else(|| init.as_ref().map(|e| self.infer_expr(e)))
                        .unwrap_or(CType::Num)
                };
                let rhs = if let Some(e) = init {
                    match cty {
                        CType::StrList if matches!(e, Expr::ListLiteral(items) if items.is_empty()) => {
                            "zg_slist_new()".to_string()
                        }
                        CType::ByteList if matches!(e, Expr::ListLiteral(items) if items.is_empty()) => {
                            "zg_blist_new()".to_string()
                        }
                        CType::Text => self.emit_as_text(e),
                        CType::Int => self.emit_as_int(e),
                        CType::Num => self.emit_as_num(e),
                        _ => self.emit_expr(e),
                    }
                } else {
                    match cty {
                        CType::Text => self.intern_str(""),
                        CType::NumList => "zg_list_new()".to_string(),
                        CType::ByteList => "zg_blist_new()".to_string(),
                        CType::StrList => "zg_slist_new()".to_string(),
                        CType::NumMap => "zg_map_new()".to_string(),
                        CType::StrMap => "zg_smap_new()".to_string(),
                        CType::Struct(_) | CType::Weak => "NULL".to_string(),
                        CType::Int => "0LL".to_string(),
                        _ => "0.0".to_string(),
                    }
                };
                if self.var_declared_in_cur_fn(name) {
                    if cty.is_ref() {
                        self.line(&format!("{} = ({})zg_retain((void*)({rhs}));", mangle_var(name), cty.c_decl()));
                    } else {
                        self.line(&format!("{} = {rhs};", mangle_var(name)));
                    }
                } else {
                    self.define_var(name, cty.clone());
                    self.line(&format!("{} {} = {rhs};", cty.c_decl(), mangle_var(name)));
                }
            }
            Stmt::ListDecl { name, elem_ty, init, .. } => {
                let is_str = matches!(elem_ty, TypeName::Text);
                let is_byte = !is_str && (matches!(elem_ty, TypeName::Bool) || (!self.in_main && self.fn_local_blists.contains(name)));
                let cty = if is_str { CType::StrList } else if is_byte { CType::ByteList } else { CType::NumList };
                let ctor = if is_str { "zg_slist_new()" } else if is_byte { "zg_blist_new()" } else { "zg_list_new()" };
                if !self.var_declared_in_cur_fn(name) {
                    self.define_var(name, cty.clone());
                    self.line(&format!("{} {} = {ctor};", cty.c_decl(), mangle_var(name)));
                    if !self.in_main && self.locals.len() == 1 && !self.fn_manually_released.contains(name) {
                        self.fn_local_nlists.push(name.clone());
                    }
                    if !self.in_main && self.locals.len() == 1 && !self.fn_manually_released.contains(name) {
                        self.fn_local_nlists.push(name.clone());
                    }
                } else {
                    self.line(&format!("{} = {ctor};", mangle_var(name)));
                }
                for e in init {
                    if is_str {
                        let v = self.emit_as_text(e);
                        self.line(&format!("zg_slist_add({}, {v});", mangle_var(name)));
                    } else if is_byte {
                        let v = self.emit_as_int(e);
                        self.line(&format!("zg_blist_add({}, {v});", mangle_var(name)));
                    } else {
                        let v = self.emit_as_num(e);
                        self.line(&format!("zg_list_add({}, {v});", mangle_var(name)));
                    }
                }
            }
            Stmt::MapDecl { name, val_ty, init, .. } => {
                let is_str = matches!(val_ty, TypeName::Text);
                let cty = if is_str { CType::StrMap } else { CType::NumMap };
                let ctor = if is_str { "zg_smap_new()" } else { "zg_map_new()" };
                if !self.var_declared_in_cur_fn(name) {
                    self.define_var(name, cty.clone());
                    self.line(&format!("{} {} = {ctor};", cty.c_decl(), mangle_var(name)));
                    if !self.in_main && self.locals.len() == 1 && !self.fn_manually_released.contains(name) {
                        self.fn_local_nlists.push(name.clone());
                    }
                } else {
                    self.line(&format!("{} = {ctor};", mangle_var(name)));
                }
                for (k, v) in init {
                    let ks = self.emit_as_text(k);
                    if is_str {
                        let vs = self.emit_as_text(v);
                        self.line(&format!("zg_smap_set({}, {ks}, {vs});", mangle_var(name)));
                    } else {
                        let vn = self.emit_as_num(v);
                        self.line(&format!("zg_map_set({}, {ks}, {vn});", mangle_var(name)));
                    }
                }
            }
            Stmt::Assign { name, op, value, .. } => {
                let existing = self.lookup_var(name);
                let cur_ty = existing.clone().unwrap_or_else(|| self.infer_expr(value));
                if existing.is_none() {
                    self.define_var(name, cur_ty.clone());
                    let rhs = if cur_ty == CType::Text { self.emit_as_text(value) } else { self.emit_expr(value) };
                    self.line(&format!("{} {} = {rhs};", cur_ty.c_decl(), mangle_var(name)));
                    return;
                }
                let vn = mangle_var(name);
                if cur_ty == CType::Text {
                    if *op == AssignOp::AddAssign {
                        let rhs = self.emit_as_text(value);
                        let tmp = self.next_tmp();
                        self.line(&format!("ZgStr *{tmp} = zg_str_concat({vn}, {rhs}); zg_release({vn}); {vn} = {tmp};"));
                    } else {
                        let rhs = self.emit_as_text(value);
                        let tmp = self.next_tmp();
                        self.line(&format!("ZgStr *{tmp} = {rhs}; zg_release({vn}); {vn} = {tmp};"));
                    }
                } else if cur_ty == CType::Int {
                    let rhs = self.emit_as_int(value);
                    match op {
                        AssignOp::Assign => self.line(&format!("{vn} = {rhs};")),
                        AssignOp::AddAssign => self.line(&format!("{vn} += {rhs};")),
                        AssignOp::SubAssign => self.line(&format!("{vn} -= {rhs};")),
                        AssignOp::MulAssign => self.line(&format!("{vn} *= {rhs};")),
                        AssignOp::DivAssign => self.line(&format!("{vn} /= {rhs};")),
                        AssignOp::ModAssign => self.line(&format!("{vn} %= {rhs};")),
                    }
                } else {
                    let rhs = self.emit_as_num(value);
                    match op {
                        AssignOp::Assign => self.line(&format!("{vn} = {rhs};")),
                        AssignOp::AddAssign => self.line(&format!("{vn} += {rhs};")),
                        AssignOp::SubAssign => self.line(&format!("{vn} -= {rhs};")),
                        AssignOp::MulAssign => self.line(&format!("{vn} *= {rhs};")),
                        AssignOp::DivAssign => self.line(&format!("{vn} /= {rhs};")),
                        AssignOp::ModAssign => self.line(&format!("{vn} = fmod({vn}, {rhs});")),
                    }
                }
            }
            Stmt::IndexAssign { name, index, value, .. } => {
                let ty = self.lookup_var(name).unwrap_or(CType::NumList);
                let vn = mangle_var(name);
                match ty {
                    CType::ByteList => {
                        let i = self.emit_as_int(index);
                        let v = self.emit_as_int(value);
                        if let Some(ptr) = self.fast_blist_ptrs.get(name) {
                            self.line(&format!("{ptr}[{i}] = (uint8_t)({v});"));
                        } else {
                            self.line(&format!("zg_blist_set_i({vn}, {i}, {v});"));
                        }
                    }
                    CType::StrList => {
                        let i = self.emit_as_num(index);
                        let v = self.emit_as_text(value);
                        self.line(&format!("zg_slist_set({vn}, {i}, {v});"));
                    }
                    CType::NumMap => {
                        let k = self.emit_as_text(index);
                        let v = self.emit_as_num(value);
                        self.line(&format!("zg_map_set({vn}, {k}, {v});"));
                    }
                    CType::StrMap => {
                        let k = self.emit_as_text(index);
                        let v = self.emit_as_text(value);
                        self.line(&format!("zg_smap_set({vn}, {k}, {v});"));
                    }
                    _ => {
                        let v = self.emit_as_num(value);
                        if self.infer_expr(index) == CType::Int {
                            let i = self.emit_expr(index);
                            self.line(&format!("zg_list_set_i({vn}, {i}, {v});"));
                        } else {
                            let i = self.emit_as_num(index);
                            self.line(&format!("zg_list_set({vn}, {i}, {v});"));
                        }
                    }
                }
            }
            Stmt::FieldAssign { object, field, op, value, .. } => {
                let v = self.emit_expr(value);
                let o = mangle_var(object);
                let f = mangle_var(field);
                match op {
                    AssignOp::Assign => self.line(&format!("{o}->{f} = {v};")),
                    AssignOp::AddAssign => self.line(&format!("{o}->{f} += {v};")),
                    AssignOp::SubAssign => self.line(&format!("{o}->{f} -= {v};")),
                    AssignOp::MulAssign => self.line(&format!("{o}->{f} *= {v};")),
                    AssignOp::DivAssign => self.line(&format!("{o}->{f} /= {v};")),
                    AssignOp::ModAssign => self.line(&format!("{o}->{f} = fmod({o}->{f}, {v});")),
                }
            }
            Stmt::If { cond, then_body, else_body, .. } => {
                let c = self.emit_cond(cond);
                self.line(&format!("if ({c}) {{"));
                self.indent += 1;
                self.locals.push(HashMap::new());
                for s in then_body { self.emit_stmt(s); }
                self.locals.pop();
                self.indent -= 1;
                if else_body.is_empty() {
                    self.line("}");
                } else {
                    self.line("} else {");
                    self.indent += 1;
                    self.locals.push(HashMap::new());
                    for s in else_body { self.emit_stmt(s); }
                    self.locals.pop();
                    self.indent -= 1;
                    self.line("}");
                }
            }
            Stmt::While { cond, body, .. } => {
                // BCE fast-path for `while var <= bound { blist[var] = ...; var += ...; }`
                if let Expr::Binary { left, op: BinOp::LtEq | BinOp::Lt, right } = cond {
                    if let Expr::Ident(idx_var) = left.as_ref() {
                        if let Some(blist) = self.find_bce_blist(body) {
                            let iv = mangle_var(idx_var);
                            let bv = mangle_var(&blist);
                            let bound = self.emit_as_int(right);
                            let c = self.emit_cond(cond);
                            let bptr = format!("_bd_{}", mangle_raw(&blist));
                            let strict = if matches!(cond, Expr::Binary { op: BinOp::Lt, .. }) { "<=" } else { "<" };
                            self.line(&format!("if (ZG_LIKELY((int64_t)({iv}) >= 0 && (int64_t)({bound}) {strict} (int64_t){bv}->len)) {{"));
                            self.indent += 1;
                            self.line(&format!("uint8_t * __restrict {bptr} = {bv}->data;"));
                            self.fast_blist_ptrs.insert(blist.clone(), bptr);
                            self.line(&format!("while ({c}) {{"));
                            self.indent += 1;
                            self.locals.push(HashMap::new());
                            for s in body { self.emit_stmt(s); }
                            self.locals.pop();
                            self.indent -= 1;
                            self.line("}");
                            self.fast_blist_ptrs.remove(&blist);
                            self.indent -= 1;
                            self.line("} else {");
                            self.indent += 1;
                            self.line(&format!("while ({c}) {{"));
                            self.indent += 1;
                            self.locals.push(HashMap::new());
                            for s in body { self.emit_stmt(s); }
                            self.locals.pop();
                            self.indent -= 1;
                            self.line("}");
                            self.indent -= 1;
                            self.line("}");
                            return;
                        }
                    }
                }
                let c = self.emit_cond(cond);
                self.line(&format!("while ({c}) {{"));
                self.indent += 1;
                self.locals.push(HashMap::new());
                for s in body { self.emit_stmt(s); }
                self.locals.pop();
                self.indent -= 1;
                self.line("}");
            }
            Stmt::Loop { body, .. } => {
                self.line("for (;;) {");
                self.indent += 1;
                self.locals.push(HashMap::new());
                for s in body { self.emit_stmt(s); }
                self.locals.pop();
                self.indent -= 1;
                self.line("}");
            }
            Stmt::ForRange { var, start, end, step, body, .. } => {
                let const_pos_step = match step {
                    Expr::Number(sv, _) if *sv > 0.0 && sv.fract() == 0.0 && *sv < 1e12 => Some(*sv as i64),
                    _ => None,
                };
                // Fill-loop fusion: `for i in s, e, 1 { xs.add(const_val) }`
                if const_pos_step == Some(1) && body.len() == 1 {
                    if let Stmt::Expr(Expr::Call { callee, args, .. }, _) = &body[0] {
                        if let Expr::Member { object, name: mname } = callee.as_ref() {
                            if mname == "add" && args.len() == 1 {
                                if let Expr::Ident(lname) = object.as_ref() {
                                    if matches!(args[0].value, Expr::Number(_, _) | Expr::Bool(_)) {
                                        let lty = self.lookup_var(lname);
                                        let cnt = format!("((int64_t)({}) - (int64_t)({}) + 1)", self.emit_as_int(end), self.emit_as_int(start));
                                        if lty == Some(CType::ByteList) {
                                            let val = self.emit_as_int(&args[0].value);
                                            self.line(&format!("zg_blist_fill({}, {cnt}, (uint8_t)({val}));", mangle_var(lname)));
                                            return;
                                        } else if lty == Some(CType::NumList) {
                                            let val = self.emit_as_num(&args[0].value);
                                            self.line(&format!("zg_list_fill({}, {cnt}, {val});", mangle_var(lname)));
                                            return;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                let vn = mangle_var(var);
                let is_int_var = !self.in_main && self.fn_local_ints.contains(var);
                if let Some(st_i) = const_pos_step {
                    let s = self.emit_as_int(start);
                    let e = self.emit_as_int(end);
                    if let Some(blist) = self.find_bce_blist(body) {
                        let bv = mangle_var(&blist);
                        let bptr = format!("_bd_{}", mangle_raw(&blist));
                        let li = self.next_tmp();
                        let le = self.next_tmp();
                        self.line(&format!("{{ int64_t {li} = {s}, {le} = {e};"));
                        self.line(&format!("if (ZG_LIKELY({li} >= 0 && {le} < (int64_t){bv}->len)) {{"));
                        self.indent += 1;
                        self.line(&format!("uint8_t * __restrict {bptr} = {bv}->data;"));
                        self.fast_blist_ptrs.insert(blist.clone(), bptr);
                        self.locals.push(HashMap::new());
                        self.define_var(var, if is_int_var { CType::Int } else { CType::Num });
                        let vdecl = if is_int_var { format!("int64_t {vn} = {li};") } else { format!("double {vn} = (double){li};") };
                        self.line(&format!("for (; {li} <= {le}; {li} += {st_i}) {{ {vdecl}"));
                        self.indent += 1;
                        for stmt in body { self.emit_stmt(stmt); }
                        self.locals.pop();
                        self.indent -= 1;
                        self.line("}");
                        self.fast_blist_ptrs.remove(&blist);
                        self.indent -= 1;
                        self.line("} else {");
                        self.indent += 1;
                        self.locals.push(HashMap::new());
                        self.define_var(var, if is_int_var { CType::Int } else { CType::Num });
                        self.line(&format!("for (; {li} <= {le}; {li} += {st_i}) {{ {vdecl}"));
                        self.indent += 1;
                        for stmt in body { self.emit_stmt(stmt); }
                        self.locals.pop();
                        self.indent -= 1;
                        self.line("}");
                        self.indent -= 1;
                        self.line("} }");
                        return;
                    }
                    let li = self.next_tmp();
                    let le = self.next_tmp();
                    self.locals.push(HashMap::new());
                    self.define_var(var, if is_int_var { CType::Int } else { CType::Num });
                    let vdecl = if is_int_var { format!("int64_t {vn} = {li};") } else { format!("double {vn} = (double){li};") };
                    self.line(&format!("{{ int64_t {li} = {s}, {le} = {e};"));
                    self.line(&format!("for (; {li} <= {le}; {li} += {st_i}) {{ {vdecl}"));
                    self.indent += 1;
                    for stmt in body { self.emit_stmt(stmt); }
                    self.locals.pop();
                    self.indent -= 1;
                    self.line("} }");
                } else {
                    let s = self.emit_as_num(start);
                    let e = self.emit_as_num(end);
                    let st = self.emit_as_num(step);
                    let st_tmp = self.next_tmp();
                    let end_tmp = self.next_tmp();
                    self.locals.push(HashMap::new());
                    self.define_var(var, CType::Num);
                    self.line(&format!("{{ double {end_tmp} = {e}; double {st_tmp} = {st};"));
                    self.line(&format!("for (double {vn} = {s}; {st_tmp} >= 0.0 ? ({vn} <= {end_tmp}) : ({vn} >= {end_tmp}); {vn} += {st_tmp}) {{"));
                    self.indent += 1;
                    for stmt in body { self.emit_stmt(stmt); }
                    self.locals.pop();
                    self.indent -= 1;
                    self.line("} }");
                }
            }
            Stmt::ForIn { var, iter, body, .. } => {
                let it = self.infer_expr(iter);
                let iv = self.emit_expr(iter);
                let idx_tmp = self.next_tmp();
                let vn = mangle_var(var);
                self.locals.push(HashMap::new());
                if it == CType::StrList {
                    self.define_var(var, CType::Text);
                    self.line(&format!("for (size_t {idx_tmp} = 0; {idx_tmp} < ({iv})->len; {idx_tmp}++) {{"));
                    self.indent += 1;
                    self.line(&format!("ZgStr *{vn} = ({iv})->data[{idx_tmp}];"));
                    for s in body { self.emit_stmt(s); }
                    self.indent -= 1;
                    self.line("}");
                } else {
                    self.define_var(var, CType::Num);
                    self.line(&format!("for (size_t {idx_tmp} = 0; {idx_tmp} < ({iv})->len; {idx_tmp}++) {{"));
                    self.indent += 1;
                    self.line(&format!("double {vn} = ({iv})->data[{idx_tmp}];"));
                    for s in body { self.emit_stmt(s); }
                    self.indent -= 1;
                    self.line("}");
                }
                self.locals.pop();
            }
            Stmt::Break(_) => self.line("break;"),
            Stmt::Continue(_) => self.line("continue;"),
            Stmt::Return(expr_opt, _) => {
                if self.in_main {
                    self.line("return 0;");
                } else {
                    let to_release: Vec<String> = if matches!(self.cur_ret, CType::Num | CType::Int | CType::Void) {
                        self.fn_local_nlists
                            .iter()
                            .filter(|n| !self.fn_manually_released.contains(*n))
                            .cloned()
                            .collect()
                    } else if let Some(Expr::Ident(rn)) = expr_opt {
                        self.fn_local_nlists
                            .iter()
                            .filter(|n| *n != rn && !self.fn_manually_released.contains(*n))
                            .cloned()
                            .collect()
                    } else {
                        Vec::new()
                    };
                    if let Some(e) = expr_opt {
                        let v = match self.cur_ret {
                            CType::Text => self.emit_as_text(e),
                            CType::Int => self.emit_as_int(e),
                            CType::Num => self.emit_as_num(e),
                            _ => self.emit_expr(e),
                        };
                        if to_release.is_empty() {
                            self.line(&format!("return {v};"));
                        } else {
                            let rtmp = self.next_tmp();
                            self.line(&format!("{} {rtmp} = {v};", self.cur_ret.c_decl()));
                            for ln in to_release {
                                self.line(&format!("zg_release({});", mangle_var(&ln)));
                            }
                            self.line(&format!("return {rtmp};"));
                        }
                    } else {
                        for ln in to_release {
                            self.line(&format!("zg_release({});", mangle_var(&ln)));
                        }
                        self.line(if self.cur_ret == CType::Num { "return 0.0;" } else { "return NULL;" });
                    }
                }
            }
            Stmt::Throw { value, .. } => {
                let msg = self.emit_as_text(value);
                self.line(&format!("zg_throw({msg});"));
            }
            Stmt::TryCatch { try_body, catch_var, catch_body, finally_body, .. } => {
                self.line("do {");
                self.indent += 1;
                for s in try_body {
                    self.emit_stmt(s);
                    self.line("if (zg_has_err()) break;");
                }
                self.indent -= 1;
                self.line("} while (0);");
                self.line("if (zg_has_err()) {");
                self.indent += 1;
                if let Some(cv) = catch_var {
                    self.define_var(cv, CType::Text);
                    self.line(&format!("ZgStr *{} = zg_take_err();", mangle_var(cv)));
                } else {
                    self.line("(void)zg_take_err();");
                }
                for s in catch_body { self.emit_stmt(s); }
                self.indent -= 1;
                self.line("}");
                for s in finally_body { self.emit_stmt(s); }
            }
            Stmt::Expr(e, _) => {
                let code = self.emit_expr(e);
                if !code.is_empty() && code != "0.0" {
                    self.line(&format!("(void)({code});"));
                }
            }
            _ => {}
        }
    }
}

pub fn emit_c99(program: &Program) -> Result<String, String> {
    let mono = crate::mono::monomorphize(program);
    let mut g = C99Gen::new();

    // Pass 1: register structs
    for s in &mono.stmts {
        let s = match s { Stmt::Pub(inner) => inner.as_ref(), other => other };
        if let Stmt::TypeDecl { name, fields, .. } = s {
            g.structs.insert(name.clone());
            let mut fs = Vec::new();
            for (fn_, ft) in fields {
                fs.push((fn_.clone(), CType::from_type_name(ft, &g.structs)));
            }
            g.struct_fields.insert(name.clone(), fs);
        }
    }

    // Pass 2: register function signatures
    for s in &mono.stmts {
        let s = match s { Stmt::Pub(inner) => inner.as_ref(), other => other };
        if let Stmt::FuncDecl { name, params, ret_ty, .. } = s {
            let ps = params
                .iter()
                .map(|(pn, pt, _)| {
                    let ct = pt.as_ref().map(|t| CType::from_type_name(t, &g.structs)).unwrap_or(CType::Num);
                    (pn.clone(), ct)
                })
                .collect();
            let ret = ret_ty
                .as_ref()
                .map(|t| CType::from_type_name(t, &g.structs))
                .unwrap_or(CType::Num);
            g.fn_sigs.insert(name.clone(), FnSig { params: ps, ret });
        }
    }

    fn stmt_has_spawn(s: &Stmt) -> bool {
        fn expr_has_spawn(e: &Expr) -> bool {
            match e {
                Expr::Spawn(_) => true,
                Expr::Binary { left, right, .. } => expr_has_spawn(left) || expr_has_spawn(right),
                Expr::Unary { operand, .. } | Expr::Weak(operand) | Expr::Await(operand) => expr_has_spawn(operand),
                Expr::Call { callee, args, .. } => expr_has_spawn(callee) || args.iter().any(|a| expr_has_spawn(&a.value)),
                Expr::Closure { body, .. } => body.iter().any(stmt_has_spawn),
                Expr::AsyncCallback { callee, args, body, .. } => {
                    expr_has_spawn(callee) || args.iter().any(|a| expr_has_spawn(&a.value)) || body.iter().any(stmt_has_spawn)
                }
                _ => false,
            }
        }
        match s {
            Stmt::VarDecl { init: Some(e), .. } | Stmt::Assign { value: e, .. } | Stmt::Expr(e, _) | Stmt::Return(Some(e), _) => expr_has_spawn(e),
            Stmt::If { cond, then_body, else_body, .. } => expr_has_spawn(cond) || then_body.iter().any(stmt_has_spawn) || else_body.iter().any(stmt_has_spawn),
            Stmt::While { cond, body, .. } => expr_has_spawn(cond) || body.iter().any(stmt_has_spawn),
            Stmt::ForRange { body, .. } | Stmt::ForIn { body, .. } | Stmt::Loop { body, .. } => body.iter().any(stmt_has_spawn),
            Stmt::FuncDecl { body, .. } => body.iter().any(stmt_has_spawn),
            Stmt::Pub(i) => stmt_has_spawn(i),
            _ => false,
        }
    }
    let needs_mt = program.doc_type == crate::token::DocType::Script || mono.stmts.iter().any(stmt_has_spawn);
    // Emit header + struct typedefs
    let header_prefix = if needs_mt {
        "/* Generated by Braiter 1.0.0 C99 Backend (Zero-Rust, Intrusive ARC, MT-Safe) */\n#define ZG_MULTITHREADED 1\n#include \"braiter_c99_rt.h\"\n\n"
    } else {
        "/* Generated by Braiter 1.0.0 C99 Backend (Zero-Rust, Intrusive ARC) */\n#include \"braiter_c99_rt.h\"\n\n"
    };

    for name in &g.structs.clone() {
        let sname = format!("ZgStruct_{}", mangle_raw(name));
        g.line(&format!("typedef struct {sname} {sname};"));
    }
    for (name, fields) in g.struct_fields.clone() {
        let sname = format!("ZgStruct_{}", mangle_raw(&name));
        g.line(&format!("struct {sname} {{"));
        g.indent += 1;
        g.line("ZgArc arc;");
        for (fn_, ft) in fields {
            g.line(&format!("{} {};", ft.c_decl(), mangle_var(&fn_)));
        }
        g.indent -= 1;
        g.line("};");
    }
    g.out.push('\n');

    // Emit function prototypes (sorted for 100% deterministic output)
    let mut fn_names: Vec<String> = g.fn_sigs.keys().cloned().collect();
    fn_names.sort();
    for name in &fn_names {
        let sig = &g.fn_sigs[name];
        let ps: Vec<String> = sig.params.iter().map(|(pn, pt)| format!("{} {}", pt.c_decl(), mangle_var(pn))).collect();
        g.line(&format!("static {} {}({});", sig.ret.c_decl(), mangle_fn(name), ps.join(", ")));
    }
    g.out.push('\n');

    // Emit global variable declarations for top-level vars used by functions
    let mut main_stmts = Vec::new();
    for s in &mono.stmts {
        let inner = match s { Stmt::Pub(i) => i.as_ref(), other => other };
        match inner {
            Stmt::VarDecl { name, ty, init, .. } => {
                let cty = ty
                    .as_ref()
                    .map(|t| CType::from_type_name(t, &g.structs))
                    .or_else(|| init.as_ref().map(|e| g.infer_expr(e)))
                    .unwrap_or(CType::Num);
                g.globals.insert(name.clone(), cty.clone());
                let zero = match cty {
                    CType::Num => "0.0",
                    CType::Int => "0LL",
                    _ => "NULL",
                };
                g.line(&format!("static {} {} = {zero};", cty.c_decl(), mangle_var(name)));
                main_stmts.push(inner);
            }
            Stmt::ListDecl { name, elem_ty, .. } => {
                let cty = if matches!(elem_ty, TypeName::Text) {
                    CType::StrList
                } else if matches!(elem_ty, TypeName::Bool) {
                    CType::ByteList
                } else {
                    CType::NumList
                };
                g.globals.insert(name.clone(), cty.clone());
                g.line(&format!("static {} {} = NULL;", cty.c_decl(), mangle_var(name)));
                main_stmts.push(inner);
            }
            Stmt::MapDecl { name, val_ty, .. } => {
                let cty = if matches!(val_ty, TypeName::Text) { CType::StrMap } else { CType::NumMap };
                g.globals.insert(name.clone(), cty.clone());
                g.line(&format!("static {} {} = NULL;", cty.c_decl(), mangle_var(name)));
                main_stmts.push(inner);
            }
            Stmt::FuncDecl { .. } | Stmt::TypeDecl { .. } | Stmt::EnumDecl { .. } | Stmt::Ext { .. } | Stmt::Use { .. } => {}
            _ => main_stmts.push(inner),
        }
    }
    g.out.push('\n');

    // Emit function definitions
    for s in &mono.stmts {
        let inner = match s { Stmt::Pub(i) => i.as_ref(), other => other };
        if let Stmt::FuncDecl { name, params, ret_ty, body, .. } = inner {
            let sig = g.fn_sigs[name].clone();
            let ps: Vec<String> = sig.params.iter().map(|(pn, pt)| format!("{} {}", pt.c_decl(), mangle_var(pn))).collect();
            g.line(&format!("static {} {}({}) {{", sig.ret.c_decl(), mangle_fn(name), ps.join(", ")));
            g.indent += 1;
            g.in_main = false;
            g.cur_ret = ret_ty.as_ref().map(|t| CType::from_type_name(t, &g.structs)).unwrap_or(CType::Num);
            let mut scope = HashMap::new();
            for (pn, pt) in &sig.params {
                scope.insert(pn.clone(), pt.clone());
            }
            let _ = params;
            g.fn_local_nlists.clear();
            g.fn_manually_released.clear();
            fn collect_manual_releases(stmts: &[Stmt], out: &mut HashSet<String>) {
                for st in stmts {
                    match st {
                        Stmt::Expr(Expr::Call { callee, args, .. }, _) => {
                            if let Expr::Member { object, name } = callee.as_ref() {
                                if matches!(object.as_ref(), Expr::Ident(o) if o == "arc") && name == "release" {
                                    if let Some(a) = args.first() {
                                        if let Expr::Ident(v) = &a.value {
                                            out.insert(v.clone());
                                        }
                                    }
                                }
                            }
                        }
                        Stmt::If { then_body, else_body, .. } => {
                            collect_manual_releases(then_body, out);
                            collect_manual_releases(else_body, out);
                        }
                        Stmt::While { body, .. } | Stmt::ForRange { body, .. } | Stmt::ForIn { body, .. } | Stmt::Loop { body, .. } => {
                            collect_manual_releases(body, out);
                        }
                        Stmt::TryCatch { try_body, catch_body, finally_body, .. } => {
                            collect_manual_releases(try_body, out);
                            collect_manual_releases(catch_body, out);
                            collect_manual_releases(finally_body, out);
                        }
                        _ => {}
                    }
                }
            }
            collect_manual_releases(body, &mut g.fn_manually_released);
            let (blists, int_vars, stack_structs) = g.collect_func_opts(body, &sig.params);
            g.fn_local_blists = blists;
            g.fn_local_ints = int_vars;
            g.fn_stack_structs = stack_structs;
            g.fast_blist_ptrs.clear();
            g.locals.push(scope);
            for stmt in body {
                g.emit_stmt(stmt);
            }
            g.locals.pop();
            if matches!(g.cur_ret, CType::Num | CType::Int | CType::Void) {
                for ln in g.fn_local_nlists.clone() {
                    if !g.fn_manually_released.contains(&ln) {
                        g.line(&format!("zg_release({});", mangle_var(&ln)));
                    }
                }
            }
            g.fn_local_nlists.clear();
            g.fn_manually_released.clear();
            g.fn_local_blists.clear();
            g.fn_local_ints.clear();
            g.fn_stack_structs.clear();
            g.fast_blist_ptrs.clear();
            if g.cur_ret == CType::Num {
                g.line("return 0.0;");
            } else if g.cur_ret == CType::Int {
                g.line("return 0LL;");
            } else {
                g.line("return NULL;");
            }
            g.indent -= 1;
            g.line("}");
            g.out.push('\n');
        }
    }

    // Emit main()
    g.in_main = true;
    g.cur_ret = CType::Void;
    g.line("int main(int argc, char **argv) {");
    g.indent += 1;
    g.line("zg_init(argc, argv);");
    for s in main_stmts {
        g.emit_stmt(s);
    }
    g.line("return 0;");
    g.indent -= 1;
    g.line("}");

    let mut full = String::with_capacity(header_prefix.len() + g.out.len() + g.str_defs.len() * 96);
    full.push_str(header_prefix);
    if !g.str_defs.is_empty() {
        for def in &g.str_defs {
            full.push_str(def);
            full.push('\n');
        }
        full.push('\n');
    }
    full.push_str(&g.out);
    Ok(full)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c99_emits_valid_intrusive_arc_c_source() {
        let src = r#"<!DOCTYPE app.windows>
var greeting: text = "臻"
func add(a: num, b: num): num {
    return a + b
}
list xs: num = [1, 2, 3]
print("{greeting}: {add(xs[0], xs[2])}")
"#;
        let prog = crate::parse_and_check(src).expect("parse ok");
        let c = emit_c99(&prog).expect("emit c99 ok");
        assert!(c.contains("#include \"braiter_c99_rt.h\""));
        assert!(c.contains("static double zf_add("));
        assert!(c.contains("zg_init(argc, argv);"));
        assert!(c.contains("ZG_FLAG_IMMORTAL"));
    }

    #[test]
    fn c99_turbo_optimizations_emit_expected_ir_and_run_correctly() {
        let src = r#"<!DOCTYPE app.windows>
func sumWithLocal(n: num): num {
    list buf: num = []
    buf.reserve(n + 1)
    for i in 0, n, 1 {
        buf.add(i)
    }
    var total: num = 0
    for j in 0, n, 1 {
        total += buf[j]
    }
    return total
}
var s: text = "item_" + toText(42)
var zh: text = "臻語言"
var bad: num = "abc".toNum()
var nanOk: num = 0
if bad.NaN {
    nanOk = 1
}
map scores: num = {}
for k in 0, 1200, 1 {
    scores["k_" + toText(k)] = k * 2
}
scores.remove("k_500")
scores["k_100"] = 999
scores[""] = 77
assertEq(sumWithLocal(100), 5050)
assertEq(s.length(), 7)
assertEq(zh.length(), 3)
assertEq(nanOk, 1)
assertEq(scores.has("k_500"), 0)
assertEq(scores["k_100"], 999)
assertEq(scores[""], 77)
assertEq(scores.length(), 1201)
print("TURBO_OK")
"#;
        let prog = crate::parse_and_check(src).expect("parse turbo ok");
        let c = emit_c99(&prog).expect("emit turbo c99 ok");
        assert!(c.contains("zg_str_concat_num("), "expected fused concat_num:\n{c}");
        assert!(c.contains("zg_list_reserve("), "expected list reserve:\n{c}");
        assert!(c.contains("int64_t "), "expected unidirectional int64 loop:\n{c}");
        assert!(c.contains("zg_release(z_buf);"), "expected non-escaping list release:\n{c}");
        assert!(c.contains("ZG_FLAG_IMMORTAL"), "expected static interned string:\n{c}");

        // Compile & run with gcc --fast flags (preserving -fno-finite-math-only!) to verify NaN + HashMap
        let out_c = std::path::PathBuf::from("dist/__turbo_test.c");
        let out_o = std::path::PathBuf::from("dist/__turbo_test.o");
        let out_exe = std::path::PathBuf::from("dist/__turbo_test.exe");
        let _ = std::fs::create_dir_all("dist");
        std::fs::write(&out_c, &c).unwrap();
        let cc = std::process::Command::new("gcc")
            .env("TEMP", r"C:\Windows\Temp")
            .env("TMP", r"C:\Windows\Temp")
            .args([
                "-O3",
                "-std=c11",
                "-march=native",
                "-fno-math-errno",
                "-fno-trapping-math",
                "-fassociative-math",
                "-freciprocal-math",
                "-fno-signed-zeros",
                "-fno-finite-math-only",
                "-Iruntime",
                "-c",
                &out_c.to_string_lossy(),
                "-o",
                &out_o.to_string_lossy(),
            ])
            .status();
        if let Ok(st) = cc {
            assert!(st.success(), "gcc compile failed");
            let ld = std::process::Command::new("gcc")
                .env("TEMP", r"C:\Windows\Temp")
                .env("TMP", r"C:\Windows\Temp")
                .args(["-O3", &out_o.to_string_lossy(), "-o", &out_exe.to_string_lossy(), "-lm", "-lshell32"])
                .status()
                .expect("gcc link");
            assert!(ld.success(), "gcc link failed");
            let run = std::process::Command::new(&out_exe).output().expect("run turbo exe");
            assert!(run.status.success(), "turbo exe failed: {}", String::from_utf8_lossy(&run.stderr));
            assert!(String::from_utf8_lossy(&run.stdout).contains("TURBO_OK"));
            let _ = std::fs::remove_file(&out_c);
            let _ = std::fs::remove_file(&out_o);
            let _ = std::fs::remove_file(&out_exe);
        }
    }

    #[test]
    fn jit_supports_list_reserve() {
        let src = r#"<!DOCTYPE app.windows>
list xs: num = []
xs.reserve(64)
xs.add(10)
xs.add(20)
assertEq(xs.length(), 2)
assertEq(xs[0] + xs[1], 30)
"#;
        let prog = crate::parse_and_check(src).expect("parse reserve ok");
        assert_eq!(crate::codegen::cranelift_jit::run_jit(&prog).expect("jit reserve ok"), 0);
    }

    #[test]
    fn c99_compact_blist_int64_bce_and_stack_struct() {
        let src = r#"<!DOCTYPE app.windows>
type Pair {
    a: num
    b: num
}
func countPrimesFast(limit: num): num {
    list sieve: num = []
    for i in 0, limit, 1 {
        sieve.add(1)
    }
    var p: num = 2
    while p * p <= limit {
        if sieve[p] == 1 {
            var m: num = p * p
            while m <= limit {
                sieve[m] = 0
                m += p
            }
        }
        p += 1
    }
    var cnt: num = 0
    for j in 2, limit, 1 {
        if sieve[j] == 1 {
            cnt += 1
        }
    }
    return cnt
}
func stackPairSum(x: num): num {
    var pt: Pair = Pair(a = x, b = 10)
    return pt.a + pt.b
}
list flags: bool = [true, false, true]
var idx: int = 2
assertEq(countPrimesFast(100), 25)
assertEq(stackPairSum(32), 42)
assertEq(flags[idx], 1)
print("CPARITY_OK")
"#;
        let prog = crate::parse_and_check(src).expect("parse cparity ok");
        let c = emit_c99(&prog).expect("emit cparity c99 ok");
        assert!(c.contains("ZgBList* z_sieve"), "expected ZgBList auto-specialization:\n{c}");
        assert!(c.contains("zg_blist_fill("), "expected memset fill-loop:\n{c}");
        assert!(c.contains("int64_t z_p"), "expected pure-int promotion:\n{c}");
        assert!(c.contains("uint8_t * __restrict _bd_sieve"), "expected BCE restrict ptr:\n{c}");
        assert!(c.contains("ZgStruct_Pair _stk_pt"), "expected non-escaping stack struct:\n{c}");

        let out_c = std::path::PathBuf::from("dist/__cparity_test.c");
        let out_o = std::path::PathBuf::from("dist/__cparity_test.o");
        let out_exe = std::path::PathBuf::from("dist/__cparity_test.exe");
        let _ = std::fs::create_dir_all("dist");
        std::fs::write(&out_c, &c).unwrap();
        let cc = std::process::Command::new("gcc")
            .env("TEMP", r"C:\Windows\Temp")
            .env("TMP", r"C:\Windows\Temp")
            .args([
                "-O3", "-std=c11", "-march=native",
                "-fno-math-errno", "-fno-trapping-math", "-fassociative-math",
                "-freciprocal-math", "-fno-signed-zeros", "-fno-finite-math-only",
                "-funroll-loops", "-Iruntime", "-c",
                &out_c.to_string_lossy(), "-o", &out_o.to_string_lossy(),
            ])
            .status()
            .expect("gcc compile");
        assert!(cc.success(), "gcc compile failed");
        let ld = std::process::Command::new("gcc")
            .env("TEMP", r"C:\Windows\Temp")
            .env("TMP", r"C:\Windows\Temp")
            .args(["-O3", &out_o.to_string_lossy(), "-o", &out_exe.to_string_lossy(), "-lm", "-lshell32"])
            .status()
            .expect("gcc link");
        assert!(ld.success(), "gcc link failed");
        let run = std::process::Command::new(&out_exe).output().expect("run cparity exe");
        assert!(run.status.success(), "cparity exe failed: {}", String::from_utf8_lossy(&run.stderr));
        assert!(String::from_utf8_lossy(&run.stdout).contains("CPARITY_OK"));
        let _ = std::fs::remove_file(&out_c);
        let _ = std::fs::remove_file(&out_o);
        let _ = std::fs::remove_file(&out_exe);
    }

    #[test]
    fn c99_radix_and_blist_sort_correctness() {
        let src = r#"<!DOCTYPE app.windows>
func testSort(): num {
    list small: num = [3.5, -1.2, 0.0, -99.5, 100.0, 2.25]
    small.sort()
    if small[0] != -99.5 or small[5] != 100.0 {
        return 1
    }
    var bad: num = 0.0 / 0.0
    list withNan: num = [5.0, bad, -3.0, 1.0]
    withNan.sort()
    if withNan[0] != -3.0 or not withNan[3].NaN {
        return 2
    }
    list flags: bool = []
    var k: num = 0
    while k < 100 {
        if k % 2 == 0 {
            flags.add(true)
        } else {
            flags.add(false)
        }
        k += 1
    }
    flags.sort()
    if flags[0] != 0 or flags[49] != 0 or flags[50] != 1 or flags[99] != 1 {
        return 3
    }
    list big: num = []
    big.reserve(5000)
    var s: num = 42
    var i: num = 0
    while i < 5000 {
        s = (s * 1664525 + 1013904223) % 2147483647
        big.add(s / 137.0 - 7837531.5)
        i += 1
    }
    big.sort()
    var j: num = 1
    while j < 5000 {
        if big[j] < big[j - 1] {
            return 4
        }
        j += 1
    }
    return 0
}
var rc: num = testSort()
if rc == 0 {
    print("SORT_V101_OK")
} else {
    print("SORT_V101_FAIL={rc}")
}
"#;
        let prog = crate::parse_and_check(src).expect("parse sort_v101 ok");
        let c = emit_c99(&prog).expect("emit sort_v101 c99 ok");
        assert!(c.contains("zg_list_sort("), "expected zg_list_sort:\n{c}");
        assert!(c.contains("zg_blist_sort("), "expected zg_blist_sort:\n{c}");

        let out_c = std::path::PathBuf::from("dist/__sort_v101_test.c");
        let out_o = std::path::PathBuf::from("dist/__sort_v101_test.o");
        let out_exe = std::path::PathBuf::from("dist/__sort_v101_test.exe");
        let _ = std::fs::create_dir_all("dist");
        std::fs::write(&out_c, &c).unwrap();
        let cc = std::process::Command::new("gcc")
            .env("TEMP", r"C:\Windows\Temp")
            .env("TMP", r"C:\Windows\Temp")
            .args([
                "-O3", "-std=c11", "-march=native",
                "-fno-math-errno", "-fno-trapping-math", "-fassociative-math",
                "-freciprocal-math", "-fno-signed-zeros", "-fno-finite-math-only",
                "-funroll-loops", "-Iruntime", "-c",
                &out_c.to_string_lossy(), "-o", &out_o.to_string_lossy(),
            ])
            .status()
            .expect("gcc compile");
        assert!(cc.success(), "gcc compile failed");
        let ld = std::process::Command::new("gcc")
            .env("TEMP", r"C:\Windows\Temp")
            .env("TMP", r"C:\Windows\Temp")
            .args(["-O3", &out_o.to_string_lossy(), "-o", &out_exe.to_string_lossy(), "-lm", "-lshell32"])
            .status()
            .expect("gcc link");
        assert!(ld.success(), "gcc link failed");
        let run = std::process::Command::new(&out_exe).output().expect("run sort_v101 exe");
        assert!(run.status.success(), "sort_v101 exe failed: {}", String::from_utf8_lossy(&run.stderr));
        let stdout = String::from_utf8_lossy(&run.stdout);
        assert!(stdout.contains("SORT_V101_OK"), "unexpected stdout: {stdout}");
        let _ = std::fs::remove_file(&out_c);
        let _ = std::fs::remove_file(&out_o);
        let _ = std::fs::remove_file(&out_exe);
    }

    #[test]
    fn c99_memory_safety_raii_and_checked_alloc() {
        let zs = "<!DOCTYPE script>\nport = 3000\nget \"/ping\":\n    return \"ok\"\n";
        let zprog = crate::parse_and_check(zs).expect("parse zscript");
        let zc = emit_c99(&zprog).expect("emit zscript c99");
        assert!(zc.contains("#define ZG_MULTITHREADED 1"), "expected auto MT define for Zscript:\n{zc}");

        let src = r#"<!DOCTYPE app.windows>
func work(early: num): num {
    list tmp: num = [10, 20, 30]
    map m: num = { "k": 1 }
    if early == 1 {
        return tmp[0] + m["k"]
    }
    return tmp[2] + m["k"]
}
var base: num = arc.liveCount()
var a: num = work(1)
var b: num = work(0)
var live: num = arc.liveCount()
if a == 11 and b == 31 and live == base {
    print("MEMSAFE_RAII_OK")
} else {
    print("MEMSAFE_RAII_FAIL a={a} b={b} live={live} base={base}")
}
"#;
        let prog = crate::parse_and_check(src).expect("parse memsafe ok");
        let c = emit_c99(&prog).expect("emit memsafe c99 ok");
        assert!(c.contains("zg_release(z_tmp);"), "expected RAII release for list:\n{c}");
        assert!(c.contains("zg_release(z_m);"), "expected RAII release for map:\n{c}");
        assert!(!c.contains("#define ZG_MULTITHREADED 1"), "single-threaded app should keep non-atomic ARC");

        let out_c = std::path::PathBuf::from("dist/__memsafe_v110_test.c");
        let out_o = std::path::PathBuf::from("dist/__memsafe_v110_test.o");
        let out_exe = std::path::PathBuf::from("dist/__memsafe_v110_test.exe");
        let _ = std::fs::create_dir_all("dist");
        std::fs::write(&out_c, &c).unwrap();
        let cc = std::process::Command::new("gcc")
            .env("TEMP", r"C:\Windows\Temp")
            .env("TMP", r"C:\Windows\Temp")
            .args([
                "-O3", "-std=c11", "-march=native",
                "-Iruntime", "-c",
                &out_c.to_string_lossy(), "-o", &out_o.to_string_lossy(),
            ])
            .status()
            .expect("gcc compile");
        assert!(cc.success(), "gcc compile failed");
        let ld = std::process::Command::new("gcc")
            .env("TEMP", r"C:\Windows\Temp")
            .env("TMP", r"C:\Windows\Temp")
            .args(["-O3", &out_o.to_string_lossy(), "-o", &out_exe.to_string_lossy(), "-lm", "-lshell32"])
            .status()
            .expect("gcc link");
        assert!(ld.success(), "gcc link failed");
        let run = std::process::Command::new(&out_exe).output().expect("run memsafe exe");
        assert!(run.status.success(), "memsafe exe failed: {}", String::from_utf8_lossy(&run.stderr));
        let stdout = String::from_utf8_lossy(&run.stdout);
        assert!(stdout.contains("MEMSAFE_RAII_OK"), "unexpected stdout: {stdout}");
        let _ = std::fs::remove_file(&out_c);
        let _ = std::fs::remove_file(&out_o);
        let _ = std::fs::remove_file(&out_exe);
    }
}
