use crate::ast::{
    AssignOp, BinOp, EnumVariant, Expr, MatchPattern, Program, Stmt, TypeName, UnaryOp, WebAttr,
    WebNode,
};
use crate::token::{DocType, Span};
use std::collections::{HashMap, HashSet};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckError {
    pub message: String,
    pub span: Span,
}

impl fmt::Display for CheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Type/Safety error at {}:{}: {}",
            self.span.line, self.span.col, self.message
        )
    }
}

impl std::error::Error for CheckError {}

#[derive(Debug, Clone)]
struct VarInfo {
    ty: Option<TypeName>,
    is_const: bool,
}

struct Checker {
    doc_type: DocType,
    exts: HashSet<String>,
    scopes: Vec<HashMap<String, VarInfo>>,
    funcs: HashMap<String, Option<TypeName>>,
    generic_funcs: HashMap<String, (Vec<String>, Vec<TypeName>, Option<TypeName>)>,
    structs: HashMap<String, HashMap<String, TypeName>>,
    generic_structs: HashMap<String, (Vec<String>, Vec<(String, TypeName)>)>,
    enums: HashMap<String, (Vec<String>, Vec<EnumVariant>)>,
    struct_methods: HashMap<(String, String), Option<TypeName>>,
    current_ret_ty: Option<TypeName>,
    components: HashSet<String>,
    released_vars: HashMap<String, (&'static str, Span)>,
    iterated_containers: Vec<String>,
    struct_decl_spans: HashMap<String, Span>,
    errors: Vec<CheckError>,
    warnings: Vec<String>,
}

impl Checker {
    fn new(doc_type: DocType) -> Self {
        Self {
            doc_type,
            exts: HashSet::new(),
            scopes: vec![HashMap::new()],
            funcs: HashMap::new(),
            generic_funcs: HashMap::new(),
            structs: HashMap::new(),
            generic_structs: HashMap::new(),
            enums: HashMap::new(),
            struct_methods: HashMap::new(),
            current_ret_ty: None,
            components: HashSet::new(),
            released_vars: HashMap::new(),
            iterated_containers: Vec::new(),
            struct_decl_spans: HashMap::new(),
            errors: Vec::new(),
            warnings: Vec::new(),
        }
    }

    fn is_mutating_method(name: &str) -> bool {
        matches!(
            name,
            "add" | "pop" | "clear" | "sort" | "reverse" | "shift" | "unshift" | "remove"
        )
    }

    fn is_release_call(expr: &Expr) -> Option<(&'static str, String)> {
        if let Expr::Call { callee, args, .. } = expr {
            if let Expr::Member { object, name } = callee.as_ref() {
                if let Expr::Ident(obj) = object.as_ref() {
                    let api = if obj == "arc" && name == "release" {
                        Some("arc.release")
                    } else if obj == "ffi" && name == "free" {
                        Some("ffi.free")
                    } else {
                        None
                    };
                    if let (Some(api), Some(arg)) = (api, args.first()) {
                        if let Expr::Ident(var_name) = &arg.value {
                            return Some((api, var_name.clone()));
                        }
                    }
                }
            }
        }
        None
    }

    fn all_scope_vars(&self) -> HashSet<String> {
        let mut out = HashSet::new();
        for scope in &self.scopes {
            for k in scope.keys() {
                out.insert(k.clone());
            }
        }
        out
    }

    fn is_non_send_type(ty: Option<&TypeName>) -> bool {
        match ty {
            Some(TypeName::List(_)) | Some(TypeName::Map(_)) => true,
            Some(TypeName::Custom(s)) => {
                !matches!(s.as_str(), "Channel" | "Mutex" | "Task")
            }
            Some(TypeName::Generic(b, _)) => {
                !matches!(b.as_str(), "Channel" | "Mutex" | "Task")
            }
            Some(TypeName::Optional(inner)) => Self::is_non_send_type(Some(inner)),
            _ => false,
        }
    }

    fn collect_local_names_in_stmts(stmts: &[Stmt], out: &mut HashSet<String>) {
        for s in stmts {
            match s {
                Stmt::VarDecl { name, .. }
                | Stmt::ListDecl { name, .. }
                | Stmt::MapDecl { name, .. } => {
                    out.insert(name.clone());
                }
                Stmt::If { then_body, else_body, .. } => {
                    Self::collect_local_names_in_stmts(then_body, out);
                    Self::collect_local_names_in_stmts(else_body, out);
                }
                Stmt::Match { arms, .. } => {
                    for a in arms {
                        if let MatchPattern::Variant { bindings, .. } = &a.pattern {
                            for b in bindings {
                                out.insert(b.clone());
                            }
                        }
                        Self::collect_local_names_in_stmts(&a.body, out);
                    }
                }
                Stmt::ForRange { var, body, .. } | Stmt::ForIn { var, body, .. } => {
                    out.insert(var.clone());
                    Self::collect_local_names_in_stmts(body, out);
                }
                Stmt::While { body, .. } | Stmt::Loop { body, .. } => {
                    Self::collect_local_names_in_stmts(body, out);
                }
                Stmt::TryCatch { try_body, catch_var, catch_body, finally_body, .. } => {
                    Self::collect_local_names_in_stmts(try_body, out);
                    if let Some(cv) = catch_var {
                        out.insert(cv.clone());
                    }
                    Self::collect_local_names_in_stmts(catch_body, out);
                    Self::collect_local_names_in_stmts(finally_body, out);
                }
                _ => {}
            }
        }
    }

    fn check_spawn_expr_safety(&mut self, expr: &Expr, locals: &HashSet<String>, span: Span) {
        match expr {
            Expr::Ident(name) => {
                if !locals.contains(name) && !self.funcs.contains_key(name) {
                    if let Some(info) = self.lookup(name).cloned() {
                        if !info.is_const && Self::is_non_send_type(info.ty.as_ref()) {
                            self.error(
                                span,
                                format!(
                                    "Memory safety error (Data Race): cannot capture non-Send mutable container '{name}' inside spawn; wrap in Mutex<T> or pass via Channel<T>"
                                ),
                            );
                        }
                    }
                }
            }
            Expr::Call { callee, args, .. } => {
                if let Expr::Member { object, name: mname } = callee.as_ref() {
                    if let Expr::Ident(obj) = object.as_ref() {
                        if !locals.contains(obj) && Self::is_mutating_method(mname) {
                            if let Some(info) = self.lookup(obj).cloned() {
                                let is_sync_handle = matches!(
                                    &info.ty,
                                    Some(TypeName::Generic(b, _))
                                        if b == "Channel" || b == "Mutex" || b == "Task"
                                );
                                if !is_sync_handle {
                                    self.error(
                                        span,
                                        format!(
                                            "Memory safety error (Data Race): cannot mutate outer container '{obj}' via '.{mname}()' inside spawn; use Mutex<T> or Channel<T>"
                                        ),
                                    );
                                }
                            }
                        }
                        if !locals.contains(obj) {
                            if let Some(info) = self.lookup(obj).cloned() {
                                let is_sync_handle = matches!(
                                    &info.ty,
                                    Some(TypeName::Generic(b, _))
                                        if b == "Channel" || b == "Mutex" || b == "Task"
                                );
                                if is_sync_handle {
                                    for a in args {
                                        self.check_spawn_expr_safety(&a.value, locals, span);
                                    }
                                    return;
                                }
                            }
                        }
                    }
                }
                self.check_spawn_expr_safety(callee, locals, span);
                for a in args {
                    self.check_spawn_expr_safety(&a.value, locals, span);
                }
            }
            Expr::Binary { left, right, .. } => {
                self.check_spawn_expr_safety(left, locals, span);
                self.check_spawn_expr_safety(right, locals, span);
            }
            Expr::Unary { operand, .. } | Expr::Weak(operand) | Expr::Await(operand) => {
                self.check_spawn_expr_safety(operand, locals, span);
            }
            Expr::Member { object, .. } => {
                self.check_spawn_expr_safety(object, locals, span);
            }
            Expr::Index { object, index } => {
                self.check_spawn_expr_safety(object, locals, span);
                self.check_spawn_expr_safety(index, locals, span);
            }
            Expr::Ternary { cond, then_expr, else_expr } => {
                self.check_spawn_expr_safety(cond, locals, span);
                self.check_spawn_expr_safety(then_expr, locals, span);
                self.check_spawn_expr_safety(else_expr, locals, span);
            }
            Expr::ListLiteral(items) => {
                for i in items {
                    self.check_spawn_expr_safety(i, locals, span);
                }
            }
            Expr::ObjectLiteral(pairs) => {
                for (_, v) in pairs {
                    self.check_spawn_expr_safety(v, locals, span);
                }
            }
            Expr::Closure { params, body, .. } => {
                let mut inner_locals = locals.clone();
                for (pn, _) in params {
                    inner_locals.insert(pn.clone());
                }
                Self::collect_local_names_in_stmts(body, &mut inner_locals);
                self.check_spawn_stmts_safety(body, &inner_locals);
            }
            Expr::ArrowFn { params, body, .. } => {
                let mut inner_locals = locals.clone();
                for p in params {
                    inner_locals.insert(p.clone());
                }
                self.check_spawn_expr_safety(body, &inner_locals, span);
            }
            Expr::Spawn(inner) => {
                self.check_spawn_expr_safety(inner, locals, span);
            }
            _ => {}
        }
    }

    fn check_spawn_stmts_safety(&mut self, stmts: &[Stmt], locals: &HashSet<String>) {
        for s in stmts {
            match s {
                Stmt::VarDecl { init: Some(e), span, .. } => {
                    self.check_spawn_expr_safety(e, locals, *span);
                }
                Stmt::ListDecl { init, span, .. } => {
                    for e in init {
                        self.check_spawn_expr_safety(e, locals, *span);
                    }
                }
                Stmt::MapDecl { init, span, .. } => {
                    for (k, v) in init {
                        self.check_spawn_expr_safety(k, locals, *span);
                        self.check_spawn_expr_safety(v, locals, *span);
                    }
                }
                Stmt::Assign { name, value, span, .. } => {
                    if !locals.contains(name) && self.lookup(name).is_some() {
                        self.error(
                            *span,
                            format!(
                                "Memory safety error (Data Race): cannot mutate outer variable '{name}' inside spawn; use Mutex<T> or Channel<T>"
                            ),
                        );
                    }
                    self.check_spawn_expr_safety(value, locals, *span);
                }
                Stmt::IndexAssign { name, index, value, span } => {
                    if !locals.contains(name) && self.lookup(name).is_some() {
                        self.error(
                            *span,
                            format!(
                                "Memory safety error (Data Race): cannot mutate outer container '{name}' inside spawn; use Mutex<T> or Channel<T>"
                            ),
                        );
                    }
                    self.check_spawn_expr_safety(index, locals, *span);
                    self.check_spawn_expr_safety(value, locals, *span);
                }
                Stmt::FieldAssign { object, value, span, .. } => {
                    if !locals.contains(object) && self.lookup(object).is_some() {
                        self.error(
                            *span,
                            format!(
                                "Memory safety error (Data Race): cannot mutate outer object '{object}' inside spawn; use Mutex<T> or Channel<T>"
                            ),
                        );
                    }
                    self.check_spawn_expr_safety(value, locals, *span);
                }
                Stmt::Expr(e, span) | Stmt::Return(Some(e), span) | Stmt::Throw { value: e, span } => {
                    self.check_spawn_expr_safety(e, locals, *span);
                }
                Stmt::If { cond, then_body, else_body, span } => {
                    self.check_spawn_expr_safety(cond, locals, *span);
                    self.check_spawn_stmts_safety(then_body, locals);
                    self.check_spawn_stmts_safety(else_body, locals);
                }
                Stmt::Match { subject, arms, span } => {
                    self.check_spawn_expr_safety(subject, locals, *span);
                    for a in arms {
                        self.check_spawn_stmts_safety(&a.body, locals);
                    }
                }
                Stmt::ForRange { start, end, step, body, span, .. } => {
                    self.check_spawn_expr_safety(start, locals, *span);
                    self.check_spawn_expr_safety(end, locals, *span);
                    self.check_spawn_expr_safety(step, locals, *span);
                    self.check_spawn_stmts_safety(body, locals);
                }
                Stmt::ForIn { iter, body, span, .. } => {
                    self.check_spawn_expr_safety(iter, locals, *span);
                    self.check_spawn_stmts_safety(body, locals);
                }
                Stmt::While { cond, body, span } => {
                    self.check_spawn_expr_safety(cond, locals, *span);
                    self.check_spawn_stmts_safety(body, locals);
                }
                Stmt::Loop { body, .. } => {
                    self.check_spawn_stmts_safety(body, locals);
                }
                Stmt::TryCatch { try_body, catch_body, finally_body, .. } => {
                    self.check_spawn_stmts_safety(try_body, locals);
                    self.check_spawn_stmts_safety(catch_body, locals);
                    self.check_spawn_stmts_safety(finally_body, locals);
                }
                _ => {}
            }
        }
    }

    fn collect_strong_struct_refs(ty: &TypeName, out: &mut Vec<String>) {
        match ty {
            TypeName::Weak(_) => {}
            TypeName::Custom(s) => out.push(s.clone()),
            TypeName::Optional(inner) | TypeName::List(inner) | TypeName::Map(inner) => {
                Self::collect_strong_struct_refs(inner, out);
            }
            TypeName::Generic(_, args) => {
                for a in args {
                    Self::collect_strong_struct_refs(a, out);
                }
            }
            _ => {}
        }
    }

    fn check_arc_cycles(&mut self) {
        let mut adj: HashMap<String, Vec<String>> = HashMap::new();
        for (sname, fields) in &self.structs {
            let mut refs = Vec::new();
            for fty in fields.values() {
                Self::collect_strong_struct_refs(fty, &mut refs);
            }
            refs.retain(|r| self.structs.contains_key(r));
            refs.sort();
            refs.dedup();
            adj.insert(sname.clone(), refs);
        }

        let mut names: Vec<String> = self.structs.keys().cloned().collect();
        names.sort();
        let mut reported_cycles: HashSet<String> = HashSet::new();

        for start in &names {
            let span = self
                .struct_decl_spans
                .get(start)
                .copied()
                .unwrap_or(Span { line: 1, col: 1 });
            if let Some(nbrs) = adj.get(start) {
                if nbrs.contains(start) {
                    self.warn(
                        span,
                        format!(
                            "ARC warning: struct '{start}' has a strong self-reference; consider 'weak {start}' to prevent reference cycles"
                        ),
                    );
                }
            }
            let mut stack: Vec<(String, Vec<String>)> = vec![(start.clone(), vec![start.clone()])];
            while let Some((cur, path)) = stack.pop() {
                if let Some(nbrs) = adj.get(&cur) {
                    for next in nbrs {
                        if next == start && path.len() >= 2 {
                            let mut key_nodes = path.clone();
                            key_nodes.sort();
                            key_nodes.dedup();
                            let key = key_nodes.join(",");
                            if reported_cycles.insert(key) {
                                let mut full_path = path.clone();
                                full_path.push(start.clone());
                                self.error(
                                    span,
                                    format!(
                                        "Memory safety error (ARC Reference Cycle): strong reference cycle {} detected; break the cycle with 'weak'",
                                        full_path.join(" -> ")
                                    ),
                                );
                            }
                        } else if !path.contains(next) && path.len() < 8 {
                            let mut np = path.clone();
                            np.push(next.clone());
                            stack.push((next.clone(), np));
                        }
                    }
                }
            }
        }
    }

    fn block_always_exits(stmts: &[Stmt]) -> bool {
        for s in stmts {
            match s {
                Stmt::Return(_, _) | Stmt::Break(_) | Stmt::Continue(_) | Stmt::Throw { .. } => {
                    return true;
                }
                Stmt::If { then_body, else_body, .. } => {
                    if !else_body.is_empty()
                        && Self::block_always_exits(then_body)
                        && Self::block_always_exits(else_body)
                    {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }

    fn warn(&mut self, span: Span, message: impl Into<String>) {
        self.warnings.push(format!(
            "A11y warning at {}:{}: {}",
            span.line,
            span.col,
            message.into()
        ));
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn define(&mut self, name: String, info: VarInfo) {
        if let Some(top) = self.scopes.last_mut() {
            top.insert(name, info);
        }
    }

    fn lookup(&self, name: &str) -> Option<&VarInfo> {
        for scope in self.scopes.iter().rev() {
            if let Some(info) = scope.get(name) {
                return Some(info);
            }
        }
        None
    }

    fn error(&mut self, span: Span, message: impl Into<String>) {
        self.errors.push(CheckError {
            message: message.into(),
            span,
        });
    }

    fn has_web_attr(attrs: &[WebAttr], target: &str) -> bool {
        attrs.iter().any(|a| match a {
            WebAttr::KeyValue { key, .. }
            | WebAttr::ExprAttr { key, .. }
            | WebAttr::DynamicAttr { key, .. }
            | WebAttr::BoolAttr(key) => key == target,
            _ => false,
        })
    }

    fn get_web_attr_str<'a>(attrs: &'a [WebAttr], target: &str) -> Option<&'a str> {
        attrs.iter().find_map(|a| match a {
            WebAttr::KeyValue { key, value } if key == target => Some(value.as_str()),
            _ => None,
        })
    }

    fn is_advanced_math_fn(name: &str) -> bool {
        matches!(
            name,
            "fact"
                | "comb"
                | "perm"
                | "gcd"
                | "lcm"
                | "log"
                | "ln"
                | "log2"
                | "exp"
                | "cbrt"
                | "asin"
                | "acos"
                | "atan"
                | "sinh"
                | "cosh"
                | "tanh"
                | "normPdf"
                | "normCdf"
        )
    }

    fn check_str_interp_guards(&mut self, s: &str, span: Span) {
        if !s.contains('{') || self.exts.contains("math") {
            return;
        }
        // Skip raw JSON literals such as '{"ok":true}'
        let trimmed = s.trim_start();
        if trimmed.starts_with("{\"") || trimmed.starts_with("{ \"") {
            return;
        }
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if c == '{' {
                let mut seg = String::new();
                let mut depth = 1usize;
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
                let expr_src = seg.trim();
                if expr_src.is_empty() || expr_src.starts_with('"') {
                    continue;
                }
                let wrapped = format!("<!DOCTYPE app.windows>\nvar _z = {expr_src}\n");
                if let Ok(tokens) = crate::lexer::tokenize(&wrapped) {
                    if let Ok(prog) = crate::parser::parse(&tokens) {
                        if let Some(Stmt::VarDecl {
                            init: Some(expr), ..
                        }) = prog.stmts.first()
                        {
                            self.check_expr_guards(expr, span);
                        }
                    }
                }
            }
        }
    }

    fn check_expr_guards(&mut self, expr: &Expr, span: Span) {
        if let Some((_api, _)) = Self::is_release_call(expr) {
            return;
        }
        match expr {
            Expr::Ident(name) => {
                if let Some((api, rspan)) = self.released_vars.get(name).cloned() {
                    self.error(
                        span,
                        format!(
                            "Memory safety error (Use-After-Free): '{name}' was already released by {api} at {}:{}",
                            rspan.line, rspan.col
                        ),
                    );
                }
            }
            Expr::Spawn(inner) => {
                let mut locals = HashSet::new();
                if let Expr::Closure { params, body, .. } = inner.as_ref() {
                    for (pn, _) in params {
                        locals.insert(pn.clone());
                    }
                    Self::collect_local_names_in_stmts(body, &mut locals);
                }
                self.check_spawn_expr_safety(inner, &locals, span);
                self.check_expr_guards(inner, span);
            }
            Expr::Closure { params, ret_ty, body, .. } => {
                let saved_rel = std::mem::take(&mut self.released_vars);
                let saved_ret = std::mem::replace(&mut self.current_ret_ty, ret_ty.clone());
                self.push_scope();
                for (pn, pt) in params {
                    self.define(
                        pn.clone(),
                        VarInfo {
                            ty: Some(pt.clone().unwrap_or(TypeName::Any)),
                            is_const: false,
                        },
                    );
                }
                self.check_block(body);
                self.pop_scope();
                self.current_ret_ty = saved_ret;
                self.released_vars = saved_rel;
            }
            Expr::Unary { op, operand } => {
                if *op == UnaryOp::Fact && !self.exts.contains("math") {
                    self.error(
                        span,
                        "Using factorial operator 'n!' requires declaring 'ext math' first",
                    );
                }
                self.check_expr_guards(operand, span);
            }
            Expr::Call { callee, args, .. } => {
                if let Expr::Member { object, name } = callee.as_ref() {
                    if let Expr::Ident(obj) = object.as_ref() {
                        if self.iterated_containers.contains(obj) && Self::is_mutating_method(name) {
                            self.error(
                                span,
                                format!(
                                    "Memory safety error (Iterator Invalidation): cannot mutate '{obj}' via '.{name}()' while iterating over it"
                                ),
                            );
                        }
                        if matches!(obj.as_str(), "stat" | "calc" | "vec")
                            && !self.exts.contains("math")
                        {
                            self.error(
                                span,
                                format!(
                                    "Using advanced math '{obj}.{name}' requires declaring 'ext math' first"
                                ),
                            );
                        } else if obj == "server" && self.doc_type == DocType::Web {
                            self.error(span, format!("'server.{name}' is not allowed inside <!DOCTYPE web>"));
                        } else if obj == "ffi" && !self.exts.contains("ffi") {
                            self.error(
                                span,
                                format!("Using native C FFI 'ffi.{name}' requires declaring 'ext ffi' first"),
                            );
                        } else if obj == "math"
                            && Self::is_advanced_math_fn(name)
                            && !self.exts.contains("math")
                        {
                            self.error(
                                span,
                                format!(
                                    "Using advanced math 'math.{name}' requires declaring 'ext math' first"
                                ),
                            );
                        }
                    }
                }
                self.check_expr_guards(callee, span);
                for a in args {
                    self.check_expr_guards(&a.value, span);
                }
            }
            Expr::Str(s) => self.check_str_interp_guards(s, span),
            Expr::Binary { left, right, .. } => {
                self.check_expr_guards(left, span);
                self.check_expr_guards(right, span);
            }
            Expr::Member { object, .. } => self.check_expr_guards(object, span),
            Expr::Index { object, index } => {
                self.check_expr_guards(object, span);
                self.check_expr_guards(index, span);
            }
            Expr::Ternary {
                cond,
                then_expr,
                else_expr,
            } => {
                self.check_expr_guards(cond, span);
                self.check_expr_guards(then_expr, span);
                self.check_expr_guards(else_expr, span);
            }
            Expr::ListLiteral(items) => {
                for i in items {
                    self.check_expr_guards(i, span);
                }
            }
            Expr::ObjectLiteral(pairs) => {
                for (_, v) in pairs {
                    self.check_expr_guards(v, span);
                }
            }
            Expr::ArrowFn { body, .. } => self.check_expr_guards(body, span),
            Expr::AsyncCallback {
                callee,
                args,
                body,
                ..
            } => {
                self.check_expr_guards(callee, span);
                for a in args {
                    self.check_expr_guards(&a.value, span);
                }
                self.check_block(body);
            }
            _ => {}
        }
    }

    fn check_window_widget_guards(
        &mut self,
        widgets: &[crate::ast::WindowWidget],
        span: Span,
    ) {
        use crate::ast::WindowWidget;
        for w in widgets {
            match w {
                WindowWidget::Progress(expr) => self.check_expr_guards(expr, span),
                WindowWidget::Button { body, .. } | WindowWidget::Shortcut { body, .. } => self.check_block(body),
                WindowWidget::MenuBar(menus) => {
                    for (_, items) in menus {
                        self.check_window_widget_guards(items, span);
                    }
                }
                WindowWidget::ContextMenu { items, .. } => self.check_window_widget_guards(items, span),
                WindowWidget::For { body, .. } => self.check_window_widget_guards(body, span),
                WindowWidget::Row(inner)
                | WindowWidget::Col(inner)
                | WindowWidget::Card { children: inner, .. }
                | WindowWidget::Scroll { children: inner, .. } => {
                    self.check_window_widget_guards(inner, span);
                }
                WindowWidget::Tabs { tabs, .. } => {
                    for (_, tw) in tabs {
                        self.check_window_widget_guards(tw, span);
                    }
                }
                WindowWidget::If {
                    then_widgets,
                    else_widgets,
                    ..
                } => {
                    self.check_window_widget_guards(then_widgets, span);
                    self.check_window_widget_guards(else_widgets, span);
                }
                _ => {}
            }
        }
    }

    fn check_web_nodes(&mut self, nodes: &[WebNode]) {
        for node in nodes {
            match node {
                WebNode::Element {
                    tag,
                    attrs,
                    text,
                    children,
                    span,
                    ..
                } => {
                    if tag == "fs" || tag == "sqlite" {
                        self.error(
                            *span,
                            format!("'{tag}' is not allowed inside <!DOCTYPE web>"),
                        );
                    }
                    if tag == "img" && !Self::has_web_attr(attrs, "alt") {
                        self.warn(*span, "<img> is missing an 'alt' attribute for screen readers");
                    }
                    if tag == "button"
                        && text.as_ref().is_none_or(|t| t.trim().is_empty())
                        && children.is_empty()
                        && !Self::has_web_attr(attrs, "aria-label")
                    {
                        self.warn(
                            *span,
                            "<button> has no visible text, children, or 'aria-label'",
                        );
                    }
                    if tag == "input"
                        && Self::get_web_attr_str(attrs, "type") != Some("hidden")
                        && !Self::has_web_attr(attrs, "aria-label")
                        && !Self::has_web_attr(attrs, "placeholder")
                        && !Self::has_web_attr(attrs, "id")
                    {
                        self.warn(
                            *span,
                            "<input> is missing 'aria-label', 'placeholder', or 'id'",
                        );
                    }
                    if let Some(t) = text {
                        self.check_str_interp_guards(t, *span);
                    }
                    for attr in attrs {
                        match attr {
                            WebAttr::OnClickStmts(stmts) => self.check_block(stmts),
                            WebAttr::EventStmts { stmts, .. } => self.check_block(stmts),
                            WebAttr::DynamicAttr { expr, .. } | WebAttr::ExprAttr { expr, .. } => {
                                let _ = self.infer_expr(expr);
                                self.check_expr_guards(expr, *span);
                            }
                            _ => {}
                        }
                    }
                    self.check_web_nodes(children);
                }
                WebNode::If {
                    cond,
                    then_nodes,
                    else_nodes,
                    span,
                } => {
                    let _ = self.infer_expr(cond);
                    self.check_expr_guards(cond, *span);
                    self.check_web_nodes(then_nodes);
                    self.check_web_nodes(else_nodes);
                }
                WebNode::Match { subject, arms, span } => {
                    let _ = self.infer_expr(subject);
                    self.check_expr_guards(subject, *span);
                    for (pat, body) in arms {
                        if let Some(p) = pat {
                            let _ = self.infer_expr(p);
                            self.check_expr_guards(p, *span);
                        }
                        self.check_web_nodes(body);
                    }
                }
                WebNode::ForIn {
                    var,
                    index_var,
                    iter,
                    body,
                    span,
                } => {
                    let _ = self.infer_expr(iter);
                    self.check_expr_guards(iter, *span);
                    self.push_scope();
                    self.define(
                        var.clone(),
                        VarInfo {
                            ty: Some(TypeName::Any),
                            is_const: true,
                        },
                    );
                    if let Some(idx) = index_var {
                        self.define(
                            idx.clone(),
                            VarInfo {
                                ty: Some(TypeName::Num),
                                is_const: true,
                            },
                        );
                    }
                    self.check_web_nodes(body);
                    self.pop_scope();
                }
                WebNode::ForRange {
                    var,
                    start,
                    end,
                    step,
                    body,
                    ..
                } => {
                    let _ = self.infer_expr(start);
                    let _ = self.infer_expr(end);
                    let _ = self.infer_expr(step);
                    self.push_scope();
                    self.define(
                        var.clone(),
                        VarInfo {
                            ty: Some(TypeName::Num),
                            is_const: true,
                        },
                    );
                    self.check_web_nodes(body);
                    self.pop_scope();
                }
                WebNode::Router { routes, .. } => {
                    for (_, body) in routes {
                        self.check_web_nodes(body);
                    }
                }
                WebNode::Chart { attrs, .. } => {
                    for (_, expr) in attrs {
                        let _ = self.infer_expr(expr);
                    }
                }
                WebNode::ComponentCall {
                    props,
                    events,
                    children,
                    ..
                } => {
                    for (_, expr) in props {
                        let _ = self.infer_expr(expr);
                    }
                    for (_, stmts) in events {
                        self.check_block(stmts);
                    }
                    self.check_web_nodes(children);
                }
                _ => {}
            }
        }
    }

    fn expr_has_nan_check(expr: &Expr, var_name: &str) -> bool {
        match expr {
            Expr::Member { object, name } if name == "NaN" => {
                matches!(object.as_ref(), Expr::Ident(n) if n == var_name)
            }
            Expr::Binary { left, right, .. } => {
                Self::expr_has_nan_check(left, var_name)
                    || Self::expr_has_nan_check(right, var_name)
            }
            Expr::Unary { operand, .. } => Self::expr_has_nan_check(operand, var_name),
            Expr::Call { callee, args, .. } => {
                Self::expr_has_nan_check(callee, var_name)
                    || args
                        .iter()
                        .any(|a| Self::expr_has_nan_check(&a.value, var_name))
            }
            _ => false,
        }
    }

    fn block_has_nan_guard(stmts: &[Stmt], var_name: &str) -> bool {
        for stmt in stmts {
            match stmt {
                Stmt::If {
                    cond,
                    then_body,
                    else_body,
                    ..
                } => {
                    if Self::expr_has_nan_check(cond, var_name)
                        || Self::block_has_nan_guard(then_body, var_name)
                        || Self::block_has_nan_guard(else_body, var_name)
                    {
                        return true;
                    }
                }
                Stmt::Loop { body, .. }
                | Stmt::While { body, .. }
                | Stmt::ForRange { body, .. }
                | Stmt::ForIn { body, .. } => {
                    if Self::block_has_nan_guard(body, var_name) {
                        return true;
                    }
                }
                Stmt::Match { arms, .. } => {
                    if arms
                        .iter()
                        .any(|a| Self::block_has_nan_guard(&a.body, var_name))
                    {
                        return true;
                    }
                }
                Stmt::Expr(e, _) => {
                    if Self::expr_has_nan_check(e, var_name) {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }

    fn infer_expr(&mut self, expr: &Expr) -> Option<TypeName> {
        match expr {
            Expr::Number(_, _) => Some(TypeName::Num),
            Expr::Str(_) => Some(TypeName::Text),
            Expr::Bool(_) => Some(TypeName::Bool),
            Expr::Null => Some(TypeName::Null),
            Expr::Undefined => Some(TypeName::Undefined),
            Expr::Ident(name) => self.lookup(name).and_then(|v| v.ty.clone()),
            Expr::Unary { op, operand } => match op {
                UnaryOp::Not => Some(TypeName::Bool),
                UnaryOp::Neg => self.infer_expr(operand),
                UnaryOp::Fact => Some(TypeName::Num),
            },
            Expr::Weak(inner) => {
                let t = self.infer_expr(inner).unwrap_or(TypeName::Any);
                Some(TypeName::Weak(Box::new(t)))
            }
            Expr::Await(inner) => match self.infer_expr(inner) {
                Some(TypeName::Generic(b, args)) if b == "Task" && !args.is_empty() => {
                    Some(args[0].clone())
                }
                _ => Some(TypeName::Any),
            },
            Expr::Spawn(inner) => {
                let r = match self.infer_expr(inner) {
                    Some(TypeName::Func(_, ret)) => *ret,
                    Some(other) => other,
                    None => TypeName::Any,
                };
                Some(TypeName::Generic("Task".to_string(), vec![r]))
            }
            Expr::Closure { params, ret_ty, body, .. } => {
                self.push_scope();
                let mut ptys = Vec::new();
                for (pn, pt) in params {
                    let t = pt.clone().unwrap_or(TypeName::Any);
                    ptys.push(t.clone());
                    self.define(pn.clone(), VarInfo { ty: Some(t), is_const: false });
                }
                let saved_ret = std::mem::replace(&mut self.current_ret_ty, ret_ty.clone());
                self.check_block(body);
                self.current_ret_ty = saved_ret;
                self.pop_scope();
                let rty = ret_ty.clone().unwrap_or(TypeName::Num);
                Some(TypeName::Func(ptys, Box::new(rty)))
            }
            Expr::Binary { left, op: BinOp::Coalesce, right } => {
                let lt = self.infer_expr(left);
                let rt = self.infer_expr(right);
                match lt {
                    Some(TypeName::Optional(inner)) => Some(*inner),
                    Some(TypeName::Null) => rt,
                    Some(other) => Some(other),
                    None => rt,
                }
            }
            Expr::Binary { left, op, right } => match op {
                BinOp::Coalesce => {
                    let lt = self.infer_expr(left);
                    let rt = self.infer_expr(right);
                    match lt {
                        Some(TypeName::Optional(inner)) => Some(*inner),
                        Some(TypeName::Null) => rt,
                        Some(other) => Some(other),
                        None => rt,
                    }
                }
                BinOp::Or
                | BinOp::And
                | BinOp::Eq
                | BinOp::NotEq
                | BinOp::Lt
                | BinOp::LtEq
                | BinOp::Gt
                | BinOp::GtEq => Some(TypeName::Bool),
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod | BinOp::Pow => {
                    let lt = self.infer_expr(left);
                    let rt = self.infer_expr(right);
                    match (lt, rt) {
                        (Some(TypeName::Text), _) | (_, Some(TypeName::Text))
                            if *op == BinOp::Add =>
                        {
                            Some(TypeName::Text)
                        }
                        _ => Some(TypeName::Num),
                    }
                }
            },
            Expr::Member { object, name } if name == "NaN" => {
                let _ = object;
                Some(TypeName::Bool)
            }
            Expr::Member { object, name } => {
                if matches!(object.as_ref(), Expr::Ident(n) if n == "math")
                    && matches!(name.as_str(), "PI" | "E" | "TAU")
                {
                    return Some(TypeName::Num);
                }
                if matches!(object.as_ref(), Expr::Ident(n) if n == "net") && name == "online" {
                    return Some(TypeName::Bool);
                }
                if matches!(object.as_ref(), Expr::Ident(n) if n == "nav") && name == "path" {
                    return Some(TypeName::Text);
                }
                if matches!(object.as_ref(), Expr::Ident(n) if n == "theme") && name == "mode" {
                    return Some(TypeName::Text);
                }
                if let Some(TypeName::Custom(sname)) = self.infer_expr(object) {
                    if let Some(v) = self.structs.get(&sname).and_then(|fields| fields.get(name)) {
                        return Some(v.clone());
                    }
                    if self.enums.contains_key(&sname) {
                        return Some(TypeName::Custom(sname));
                    }
                    return None;
                } else if let Expr::Ident(ename) = object.as_ref() {
                    if self.enums.contains_key(ename) {
                        return Some(TypeName::Custom(ename.clone()));
                    }
                    None
                } else {
                    None
                }
            }
            Expr::Ternary { then_expr, .. } => self.infer_expr(then_expr),
            Expr::ListLiteral(items) => {
                let inner = items
                    .first()
                    .and_then(|e| self.infer_expr(e))
                    .unwrap_or(TypeName::Any);
                Some(TypeName::List(Box::new(inner)))
            }
            Expr::ObjectLiteral(_) => Some(TypeName::Map(Box::new(TypeName::Any))),
            Expr::ArrowFn { params, body, .. } => {
                self.push_scope();
                for p in params {
                    self.define(
                        p.clone(),
                        VarInfo {
                            ty: Some(TypeName::Any),
                            is_const: false,
                        },
                    );
                }
                let ret = self.infer_expr(body);
                self.pop_scope();
                ret.or(Some(TypeName::Any))
            }
            Expr::AsyncCallback {
                callee,
                args,
                params,
                body,
            } => {
                let _ = self.infer_expr(callee);
                for a in args {
                    let _ = self.infer_expr(&a.value);
                }
                self.push_scope();
                for p in params {
                    self.define(
                        p.clone(),
                        VarInfo {
                            ty: Some(TypeName::Any),
                            is_const: false,
                        },
                    );
                }
                self.check_block(body);
                self.pop_scope();
                Some(TypeName::Any)
            }
            Expr::Index { object, .. } => match self.infer_expr(object) {
                Some(TypeName::List(inner)) => Some(*inner),
                Some(TypeName::Map(inner)) => Some(*inner),
                _ => Some(TypeName::Any),
            },
            Expr::Call { callee, type_args, args } => {
                if let Expr::Ident(fn_name) = callee.as_ref() {
                    if fn_name == "random" || fn_name == "toNum" {
                        return Some(TypeName::Num);
                    }
                    if fn_name == "toText" || fn_name == "typeof" {
                        return Some(TypeName::Text);
                    }
                    if let Some((tparams, _ptys, ret_ty)) = self.generic_funcs.get(fn_name).cloned() {
                        if !type_args.is_empty() && type_args.len() == tparams.len() {
                            let map: HashMap<String, TypeName> = tparams.into_iter().zip(type_args.iter().cloned()).collect();
                            return ret_ty.map(|r| crate::mono::subst_type(&r, &map));
                        }
                        if let Some(ret) = ret_ty {
                            return Some(ret);
                        }
                    }
                    if let Some(ret_ty) = self.funcs.get(fn_name) {
                        return ret_ty.clone();
                    }
                    if fn_name == "channel" {
                        let inner = type_args.first().cloned().unwrap_or(TypeName::Num);
                        return Some(TypeName::Generic("Channel".to_string(), vec![inner]));
                    }
                    if fn_name == "mutex" {
                        let inner = type_args
                            .first()
                            .cloned()
                            .or_else(|| args.first().and_then(|a| self.infer_expr(&a.value)))
                            .unwrap_or(TypeName::Num);
                        return Some(TypeName::Generic("Mutex".to_string(), vec![inner]));
                    }
                    if let Some(info) = self.lookup(fn_name) {
                        if let Some(TypeName::Func(_, ret)) = &info.ty {
                            return Some((**ret).clone());
                        }
                    }
                    if self.generic_structs.contains_key(fn_name) && !type_args.is_empty() {
                        return Some(TypeName::Generic(fn_name.clone(), type_args.clone()));
                    }
                    if self.structs.contains_key(fn_name) {
                        return Some(TypeName::Custom(fn_name.clone()));
                    }
                }
                if let Expr::Member { object, name } = callee.as_ref() {
                    if name == "keys" {
                        return Some(TypeName::List(Box::new(TypeName::Text)));
                    }
                    if let Expr::Ident(ename) = object.as_ref() {
                        if self.enums.contains_key(ename) {
                            let _ = args;
                            return Some(TypeName::Custom(ename.clone()));
                        }
                    }
                    if name == "length" || name == "pop" {
                        return Some(TypeName::Num);
                    }
                    if name == "upper"
                        || name == "lower"
                        || name == "trim"
                        || name == "replace"
                        || name == "replaceAll"
                        || name == "slice"
                        || name == "repeat"
                        || name == "padStart"
                        || name == "padEnd"
                        || name == "charAt"
                        || name == "join"
                    {
                        return Some(TypeName::Text);
                    }
                    if name == "split" {
                        return Some(TypeName::List(Box::new(TypeName::Text)));
                    }
                    if name == "indexOf"
                        || name == "lastIndexOf"
                        || name == "toNum"
                        || name == "first"
                        || name == "last"
                        || name == "shift"
                        || name == "unshift"
                        || name == "reserve"
                        || name == "reduce"
                        || name == "find"
                    {
                        return Some(TypeName::Num);
                    }
                    if name == "some" || name == "every" {
                        return Some(TypeName::Bool);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "regex") {
                        return match name.as_str() {
                            "test" => Some(TypeName::Bool),
                            "count" => Some(TypeName::Num),
                            _ => Some(TypeName::Text),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "crypto" || n == "http" || n == "url" || n == "path") {
                        return Some(TypeName::Text);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "auth") {
                        return match name.as_str() {
                            "verifyPassword" => Some(TypeName::Bool),
                            _ => Some(TypeName::Text),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "json") {
                        return match name.as_str() {
                            "has" | "valid" => Some(TypeName::Bool),
                            _ => Some(TypeName::Text),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "log") {
                        return Some(TypeName::Num);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "req") {
                        return Some(TypeName::Text);
                    }
                    if name == "contains"
                        || name == "has"
                        || name == "startsWith"
                        || name == "endsWith"
                    {
                        return Some(TypeName::Bool);
                    }
                    if name == "upgrade" {
                        if let Some(TypeName::Weak(inner)) = self.infer_expr(object) {
                            return Some(TypeName::Optional(inner));
                        }
                        return Some(TypeName::Optional(Box::new(TypeName::Any)));
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "arc") {
                        return Some(TypeName::Num);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "db") {
                        return match name.as_str() {
                            "open" => Some(TypeName::Custom("Db".to_string())),
                            "query" | "queryParams" | "scalar" | "queryScalar" => Some(TypeName::Text),
                            _ => Some(TypeName::Num),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "bytes") {
                        return match name.as_str() {
                            "toText" | "toHex" => Some(TypeName::Text),
                            "len" | "get" | "writeFile" | "set" | "push" => Some(TypeName::Num),
                            _ => Some(TypeName::Custom("Bytes".to_string())),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "csv") {
                        return match name.as_str() {
                            "rowCount" => Some(TypeName::Num),
                            _ => Some(TypeName::Text),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "toml") {
                        return Some(TypeName::Text);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "zip") {
                        return match name.as_str() {
                            "readText" => Some(TypeName::Text),
                            "list" => Some(TypeName::List(Box::new(TypeName::Text))),
                            _ => Some(TypeName::Num),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "process") {
                        return match name.as_str() {
                            "run" => Some(TypeName::Text),
                            _ => Some(TypeName::Num),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "ws") {
                        return match name.as_str() {
                            "connect" => Some(TypeName::Custom("Ws".to_string())),
                            "recv" => Some(TypeName::Text),
                            _ => Some(TypeName::Num),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "http") {
                        return match name.as_str() {
                            "status" => Some(TypeName::Num),
                            _ => Some(TypeName::Text),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "fs") && matches!(name.as_str(), "openRead" | "openWrite" | "readChunk" | "writeChunk" | "close") {
                        return match name.as_str() {
                            "openRead" | "openWrite" => Some(TypeName::Custom("File".to_string())),
                            "readChunk" => Some(TypeName::Custom("Bytes".to_string())),
                            _ => Some(TypeName::Num),
                        };
                    }
                    if name == "recv" || name == "tryRecv" || name == "get" {
                        if let Some(TypeName::Generic(b, args)) = self.infer_expr(object) {
                            if (b == "Channel" || b == "Mutex") && !args.is_empty() {
                                return Some(args[0].clone());
                            }
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "dialog") {
                        return match name.as_str() {
                            "openFile" | "saveFile" => Some(TypeName::Text),
                            _ => Some(TypeName::Num),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "clipboard") {
                        return match name.as_str() {
                            "get" => Some(TypeName::Text),
                            _ => Some(TypeName::Num),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "math" || n == "stat" || n == "calc" || n == "vec" || n == "key" || n == "mouse" || n == "hit" || n == "hit3d" || n == "stage" || n == "draw" || n == "draw3d" || n == "camera" || n == "light" || n == "texture" || n == "model" || n == "audio") {
                        return Some(TypeName::Num);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "storage" || n == "theme" || n == "nav" || n == "fetch") {
                        return Some(TypeName::Any);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "server") {
                        return Some(TypeName::Num);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "ffi") {
                        return match name.as_str() {
                            "callText" | "readText" => Some(TypeName::Text),
                            _ => Some(TypeName::Num),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "sys") {
                        return match name.as_str() {
                            "env" | "os" | "cwd" | "exec" | "arg" | "readLine" | "readExact" => Some(TypeName::Text),
                            _ => Some(TypeName::Num),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "time") {
                        return match name.as_str() {
                            "iso" | "format" => Some(TypeName::Text),
                            _ => Some(TypeName::Num),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "fs") {
                        return match name.as_str() {
                            "readText" => Some(TypeName::Text),
                            "listDir" => Some(TypeName::List(Box::new(TypeName::Text))),
                            "exists" => Some(TypeName::Bool),
                            _ => Some(TypeName::Num),
                        };
                    }
                    if let Some(TypeName::Custom(tname)) | Some(TypeName::Generic(tname, _)) = self.infer_expr(object) {
                        if let Some(ret_opt) = self.struct_methods.get(&(tname, name.clone())) {
                            return ret_opt.clone().or(Some(TypeName::Num));
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "req") {
                        return Some(TypeName::Text);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "res") {
                        return match name.as_str() {
                            "status" | "header" | "cookie" => Some(TypeName::Num),
                            _ => Some(TypeName::Text),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "store") {
                        return match name.as_str() {
                            "get" | "getOr" | "allJson" => Some(TypeName::Text),
                            "has" => Some(TypeName::Bool),
                            _ => Some(TypeName::Num),
                        };
                    }
                }
                None
            }
        }
    }

    fn types_compatible(expected: &TypeName, actual: &TypeName) -> bool {
        matches!(expected, TypeName::Any)
            || matches!(actual, TypeName::Any)
            || expected == actual
            || matches!(
                (expected, actual),
                (TypeName::Generic(eb, _), TypeName::Generic(ab, _)) if eb == ab && (eb == "Task" || eb == "Channel" || eb == "Mutex")
            )
            || matches!(
                (expected, actual),
                (TypeName::Num, TypeName::Int) | (TypeName::Int, TypeName::Num)
            )
            || matches!((expected, actual), (TypeName::Optional(_), TypeName::Null))
            || matches!(
                (expected, actual),
                (TypeName::Weak(e), TypeName::Weak(a)) if Self::types_compatible(e, a)
            )
            || matches!(
                (expected, actual),
                (TypeName::Weak(_), TypeName::Null)
            )
            || matches!(
                (expected, actual),
                (TypeName::Optional(e), TypeName::Optional(a)) if Self::types_compatible(e, a)
            )
            || matches!(
                (expected, actual),
                (TypeName::Optional(e), a) if Self::types_compatible(e, a)
            )
            || matches!(
                (expected, actual),
                (TypeName::Generic(n1, a1), TypeName::Generic(n2, a2))
                    if n1 == n2 && a1.len() == a2.len() && a1.iter().zip(a2.iter()).all(|(x, y)| Self::types_compatible(x, y))
            )
            || matches!(
                (expected, actual),
                (TypeName::Generic(n1, _), TypeName::Custom(n2)) | (TypeName::Custom(n2), TypeName::Generic(n1, _))
                    if n1 == n2
            )
            || matches!(
                (expected, actual),
                (TypeName::Func(p1, r1), TypeName::Func(p2, r2))
                    if p1.len() == p2.len()
                        && p1.iter().zip(p2.iter()).all(|(x, y)| Self::types_compatible(x, y))
                        && Self::types_compatible(r1, r2)
            )
            || matches!(
                (expected, actual),
                (TypeName::List(e), TypeName::List(a)) | (TypeName::Map(e), TypeName::Map(a))
                    if Self::types_compatible(e, a)
            )
    }

    fn check_block(&mut self, stmts: &[Stmt]) {
        let mut nan_bound_vars: Vec<(String, Span)> = Vec::new();
        let mut checked_set: HashSet<String> = HashSet::new();

        for stmt in stmts {
            match stmt {
                Stmt::ComponentDecl {
                    name,
                    params,
                    body,
                    span,
                } => {
                    self.components.insert(name.clone());
                    self.push_scope();
                    for (pname, ty, default) in params {
                        if let Some(d) = default {
                            let _ = self.infer_expr(d);
                        }
                        self.define(
                            pname.clone(),
                            VarInfo {
                                ty: ty.clone().or(Some(TypeName::Any)),
                                is_const: true,
                            },
                        );
                    }
                    self.check_web_nodes(body);
                    if Self::nodes_call_component(body, name) {
                        self.error(
                            *span,
                            format!("Component '{name}' cannot recursively call itself"),
                        );
                    }
                    self.pop_scope();
                }
                Stmt::Computed { name, expr, span } => {
                    let inferred = self.infer_expr(expr);
                    self.check_expr_guards(expr, *span);
                    self.define(
                        name.clone(),
                        VarInfo {
                            ty: inferred.or(Some(TypeName::Any)),
                            is_const: true,
                        },
                    );
                }
                Stmt::Watch { expr, body, span } => {
                    let _ = self.infer_expr(expr);
                    self.check_expr_guards(expr, *span);
                    self.check_block(body);
                }
                Stmt::OnMount { body, .. } => {
                    self.check_block(body);
                }
                Stmt::WsDecl {
                    name,
                    url,
                    on_open,
                    on_message,
                    on_close,
                    on_error,
                    ..
                } => {
                    let _ = self.infer_expr(url);
                    self.define(
                        name.clone(),
                        VarInfo {
                            ty: Some(TypeName::Any),
                            is_const: true,
                        },
                    );
                    self.check_block(on_open);
                    if let Some((param, body)) = on_message {
                        self.push_scope();
                        self.define(
                            param.clone(),
                            VarInfo {
                                ty: Some(TypeName::Any),
                                is_const: true,
                            },
                        );
                        self.check_block(body);
                        self.pop_scope();
                    }
                    self.check_block(on_close);
                    if let Some((param, body)) = on_error {
                        self.push_scope();
                        self.define(
                            param.clone(),
                            VarInfo {
                                ty: Some(TypeName::Any),
                                is_const: true,
                            },
                        );
                        self.check_block(body);
                        self.pop_scope();
                    }
                }
                Stmt::WindowDecl { widgets, span, .. } => {
                    if !self.exts.contains("window") {
                        self.error(
                            *span,
                            "Using 'window' requires declaring 'ext window' first",
                        );
                    }
                    if self.doc_type == DocType::Web {
                        self.error(
                            *span,
                            "'window' is not allowed inside <!DOCTYPE web>",
                        );
                    }
                    self.check_window_widget_guards(widgets, *span);
                }
                Stmt::StageDecl {
                    vars,
                    on_start,
                    on_update,
                    on_draw,
                    span,
                    ..
                } => {
                    if !(self.exts.contains("game")
                        || self.exts.contains("game.2d")
                        || self.exts.contains("game.3d"))
                    {
                        self.error(
                            *span,
                            "Using 'stage' requires declaring 'ext game' first",
                        );
                    }
                    if self.doc_type == DocType::Web {
                        self.error(
                            *span,
                            "'stage' is not allowed inside <!DOCTYPE web>",
                        );
                    }
                    self.push_scope();
                    self.check_block(vars);
                    self.check_block(on_start);
                    if let Some((dt, body)) = on_update {
                        self.push_scope();
                        self.define(
                            dt.clone(),
                            VarInfo {
                                ty: Some(TypeName::Num),
                                is_const: false,
                            },
                        );
                        self.check_block(body);
                        self.pop_scope();
                    }
                    self.check_block(on_draw);
                    self.pop_scope();
                }
                Stmt::Ext { name, span } => {
                    if self.doc_type == DocType::Web
                        && (name == "window" || name.starts_with("game") || name == "sqlite" || name == "ffi")
                    {
                        self.error(
                            *span,
                            format!("Extension 'ext {name}' is not allowed inside <!DOCTYPE web>"),
                        );
                    }
                    self.exts.insert(name.clone());
                }
                Stmt::VarDecl {
                    is_const,
                    name,
                    ty,
                    init,
                    span,
                } => {
                    if let Some(e) = init {
                        self.check_expr_guards(e, *span);
                    }
                    let inferred = init.as_ref().and_then(|e| self.infer_expr(e));
                    if let (Some(expected), Some(actual)) = (ty, &inferred) {
                        if !Self::types_compatible(expected, actual) {
                            self.error(
                                *span,
                                format!(
                                    "Type mismatch for '{name}': expected {expected:?}, got {actual:?}"
                                ),
                            );
                        }
                    }
                    self.define(
                        name.clone(),
                        VarInfo {
                            ty: Some(ty.clone().unwrap_or(TypeName::Any)),
                            is_const: *is_const,
                        },
                    );
                    self.released_vars.remove(name);
                }
                Stmt::MapDecl { name, val_ty, init, span } => {
                    for (k, v) in init {
                        self.check_expr_guards(k, *span);
                        self.check_expr_guards(v, *span);
                    }
                    self.define(
                        name.clone(),
                        VarInfo {
                            ty: Some(TypeName::Map(Box::new(val_ty.clone()))),
                            is_const: false,
                        },
                    );
                    self.released_vars.remove(name);
                }
                Stmt::TypeDecl { name, type_params, fields, span } => {
                    self.struct_decl_spans.insert(name.clone(), *span);
                    if !type_params.is_empty() {
                        self.generic_structs.insert(name.clone(), (type_params.clone(), fields.clone()));
                    }
                    let mut map = HashMap::new();
                    for (fname, fty) in fields {
                        map.insert(fname.clone(), fty.clone());
                    }
                    self.structs.insert(name.clone(), map);
                }
                Stmt::EnumDecl { name, type_params, variants, .. } => {
                    self.enums.insert(name.clone(), (type_params.clone(), variants.clone()));
                }
                Stmt::Use { .. } => {}
                Stmt::Pub(inner) => self.check_block(std::slice::from_ref(inner)),
                Stmt::ExtendDecl {
                    type_name, type_params, methods, ..
                } => {
                    let _ = type_params;
                    for m in methods {
                        if let Stmt::FuncDecl {
                            name: fn_name,
                            params,
                            ret_ty,
                            body,
                            ..
                        } = m
                        {
                            self.struct_methods
                                .insert((type_name.clone(), fn_name.clone()), ret_ty.clone());
                            let prev_ret = self.current_ret_ty.clone();
                            self.current_ret_ty = ret_ty.clone();
                            self.push_scope();
                            self.define(
                                "this".to_string(),
                                VarInfo {
                                    ty: Some(TypeName::Custom(type_name.clone())),
                                    is_const: true,
                                },
                            );
                            for (pname, pty, default) in params {
                                if let Some(d) = default {
                                    let _ = self.infer_expr(d);
                                }
                                self.define(
                                    pname.clone(),
                                    VarInfo {
                                        ty: Some(pty.clone().unwrap_or(TypeName::Any)),
                                        is_const: false,
                                    },
                                );
                            }
                            let saved_rel = std::mem::take(&mut self.released_vars);
                            self.check_block(body);
                            self.released_vars = saved_rel;
                            self.pop_scope();
                            self.current_ret_ty = prev_ret;
                        }
                    }
                }
                Stmt::FieldAssign { object, value, span, .. } => {
                    if let Some((api, rspan)) = self.released_vars.get(object).cloned() {
                        self.error(
                            *span,
                            format!(
                                "Memory safety error (Use-After-Free): '{object}' was already released by {api} at {}:{}",
                                rspan.line, rspan.col
                            ),
                        );
                    }
                    self.check_expr_guards(value, *span);
                }
                Stmt::ChainFieldAssign { target, value, span, .. } => {
                    self.check_expr_guards(target, *span);
                    self.check_expr_guards(value, *span);
                }
                Stmt::ChainIndexAssign { target, index, value, span } => {
                    self.check_expr_guards(target, *span);
                    self.check_expr_guards(index, *span);
                    self.check_expr_guards(value, *span);
                }
                Stmt::ListDecl { name, elem_ty, init, span } => {
                    for e in init {
                        self.check_expr_guards(e, *span);
                    }
                    self.define(
                        name.clone(),
                        VarInfo {
                            ty: Some(TypeName::List(Box::new(elem_ty.clone()))),
                            is_const: false,
                        },
                    );
                    self.released_vars.remove(name);
                }
                Stmt::FuncDecl {
                    name,
                    type_params,
                    params,
                    ret_ty,
                    body,
                    ..
                } => {
                    if !type_params.is_empty() {
                        let ptys: Vec<TypeName> = params.iter().map(|(_, t, _)| t.clone().unwrap_or(TypeName::Any)).collect();
                        self.generic_funcs.insert(name.clone(), (type_params.clone(), ptys, ret_ty.clone()));
                    }
                    self.funcs.insert(name.clone(), ret_ty.clone());
                    let prev_ret = self.current_ret_ty.clone();
                    self.current_ret_ty = ret_ty.clone();
                    self.push_scope();
                    for (pname, pty, default) in params {
                        if let Some(d) = default {
                            let _ = self.infer_expr(d);
                        }
                        self.define(
                            pname.clone(),
                            VarInfo {
                                ty: Some(pty.clone().unwrap_or(TypeName::Any)),
                                is_const: false,
                            },
                        );
                    }
                    let saved_rel = std::mem::take(&mut self.released_vars);
                    self.check_block(body);
                    self.released_vars = saved_rel;
                    self.pop_scope();
                    self.current_ret_ty = prev_ret;
                }
                Stmt::Assign {
                    name,
                    op,
                    value,
                    span,
                } => {
                    if self.iterated_containers.contains(name) {
                        self.error(
                            *span,
                            format!(
                                "Memory safety error (Iterator Invalidation): cannot reassign '{name}' while iterating over it"
                            ),
                        );
                    }
                    if *op != AssignOp::Assign {
                        if let Some((api, rspan)) = self.released_vars.get(name).cloned() {
                            self.error(
                                *span,
                                format!(
                                    "Memory safety error (Use-After-Free): '{name}' was already released by {api} at {}:{}",
                                    rspan.line, rspan.col
                                ),
                            );
                        }
                    }
                    self.check_expr_guards(value, *span);
                    if *op == AssignOp::Assign {
                        self.released_vars.remove(name);
                    }
                    if let Some(info) = self.lookup(name).cloned() {
                        if info.is_const {
                            self.error(*span, format!("Cannot reassign const variable '{name}'"));
                        }
                        if let (Some(expected), Some(actual)) = (&info.ty, self.infer_expr(value)) {
                            if !Self::types_compatible(expected, &actual) {
                                self.error(
                                    *span,
                                    format!(
                                        "Type mismatch in assignment to '{name}': expected {expected:?}, got {actual:?}"
                                    ),
                                );
                            }
                        }
                    } else if *op != AssignOp::Assign {
                        self.error(*span, format!("Undefined variable '{name}'"));
                    }
                }
                Stmt::If {
                    cond,
                    then_body,
                    else_body,
                    span,
                } => {
                    self.check_expr_guards(cond, *span);
                    let before = self.released_vars.clone();
                    self.push_scope();
                    self.check_block(then_body);
                    self.pop_scope();
                    let after_then = self.released_vars.clone();
                    let then_exits = Self::block_always_exits(then_body);

                    let (after_else, else_exits) = if !else_body.is_empty() {
                        self.released_vars = before.clone();
                        self.push_scope();
                        self.check_block(else_body);
                        self.pop_scope();
                        (self.released_vars.clone(), Self::block_always_exits(else_body))
                    } else {
                        (before.clone(), false)
                    };

                    if then_exits && !else_exits {
                        self.released_vars = after_else;
                    } else if !then_exits && else_exits {
                        self.released_vars = after_then;
                    } else {
                        let mut merged = HashMap::new();
                        for (k, v) in after_then {
                            if !before.contains_key(&k) || after_else.contains_key(&k) {
                                merged.insert(k, v);
                            }
                        }
                        for (k, v) in after_else {
                            if !before.contains_key(&k) {
                                merged.entry(k).or_insert(v);
                            }
                        }
                        self.released_vars = merged;
                    }
                }
                Stmt::Match { subject, arms, span } => {
                    self.check_expr_guards(subject, *span);
                    let subj_ty = self.infer_expr(subject);
                    let enum_info = match &subj_ty {
                        Some(TypeName::Custom(en)) => self.enums.get(en).cloned().map(|(tp, vs)| (en.clone(), tp, Vec::new(), vs)),
                        Some(TypeName::Generic(en, targs)) => self.enums.get(en).cloned().map(|(tp, vs)| (en.clone(), tp, targs.clone(), vs)),
                        _ => None,
                    };
                    let mut covered: HashSet<String> = HashSet::new();
                    let mut has_wildcard = false;
                    for arm in arms {
                        self.push_scope();
                        match &arm.pattern {
                            MatchPattern::Wildcard => {
                                has_wildcard = true;
                            }
                            MatchPattern::Expr(p) => {
                                self.check_expr_guards(p, *span);
                            }
                            MatchPattern::Variant { enum_name: _, variant, bindings } => {
                                covered.insert(variant.clone());
                                if let Some((ref ename, ref tparams, ref targs, ref variants)) = enum_info {
                                    if let Some(vdef) = variants.iter().find(|v| v.name == *variant) {
                                        if !bindings.is_empty() && bindings.len() != vdef.fields.len() {
                                            self.error(
                                                *span,
                                                format!("Variant '{ename}.{variant}' expects {} binding(s), found {}", vdef.fields.len(), bindings.len()),
                                            );
                                        }
                                        let sub_map: HashMap<String, TypeName> = tparams.iter().cloned().zip(targs.iter().cloned()).collect();
                                        for (bname, (_, fty)) in bindings.iter().zip(vdef.fields.iter()) {
                                            let resolved = if sub_map.is_empty() { fty.clone() } else { crate::mono::subst_type(fty, &sub_map) };
                                            self.define(bname.clone(), VarInfo { ty: Some(resolved), is_const: false });
                                        }
                                    } else {
                                        self.error(*span, format!("Unknown variant '{variant}' on enum '{ename}'"));
                                    }
                                } else {
                                    for b in bindings {
                                        self.define(b.clone(), VarInfo { ty: Some(TypeName::Any), is_const: false });
                                    }
                                }
                            }
                        }
                        self.check_block(&arm.body);
                        self.pop_scope();
                    }
                    if let Some((ename, _, _, variants)) = enum_info {
                        if !has_wildcard {
                            let missing: Vec<String> = variants
                                .iter()
                                .filter(|v| !covered.contains(&v.name))
                                .map(|v| v.name.clone())
                                .collect();
                            if !missing.is_empty() {
                                self.error(
                                    *span,
                                    format!("Non-exhaustive match on enum '{ename}': missing variant(s): {}", missing.join(", ")),
                                );
                            }
                        }
                    }
                }
                Stmt::ForRange {
                    var,
                    start,
                    end,
                    step,
                    body,
                    span,
                } => {
                    self.check_expr_guards(start, *span);
                    self.check_expr_guards(end, *span);
                    self.check_expr_guards(step, *span);
                    if let Expr::Number(v, _) = step {
                        if *v == 0.0 {
                            self.error(*span, "for range step cannot be 0");
                        }
                    }
                    let outer_vars = self.all_scope_vars();
                    let before_rel = self.released_vars.clone();
                    self.push_scope();
                    self.define(
                        var.clone(),
                        VarInfo {
                            ty: Some(TypeName::Num),
                            is_const: false,
                        },
                    );
                    self.check_block(body);
                    self.pop_scope();
                    if !Self::block_always_exits(body) {
                        for (k, (api, rspan)) in self.released_vars.clone() {
                            if outer_vars.contains(&k) && !before_rel.contains_key(&k) {
                                self.error(
                                    rspan,
                                    format!(
                                        "Memory safety error (Double-Free): outer variable '{k}' is released by {api} inside a loop without reassignment or exiting"
                                    ),
                                );
                            }
                        }
                    }
                }
                Stmt::ForIn { var, iter, body, span } => {
                    self.check_expr_guards(iter, *span);
                    let elem_ty = match self.infer_expr(iter) {
                        Some(TypeName::List(inner)) => *inner,
                        _ => TypeName::Any,
                    };
                    let iter_name = match iter {
                        Expr::Ident(n) => Some(n.clone()),
                        _ => None,
                    };
                    let outer_vars = self.all_scope_vars();
                    let before_rel = self.released_vars.clone();
                    if let Some(ref cn) = iter_name {
                        self.iterated_containers.push(cn.clone());
                    }
                    self.push_scope();
                    self.define(
                        var.clone(),
                        VarInfo {
                            ty: Some(elem_ty),
                            is_const: false,
                        },
                    );
                    self.check_block(body);
                    self.pop_scope();
                    if iter_name.is_some() {
                        self.iterated_containers.pop();
                    }
                    if !Self::block_always_exits(body) {
                        for (k, (api, rspan)) in self.released_vars.clone() {
                            if outer_vars.contains(&k) && !before_rel.contains_key(&k) {
                                self.error(
                                    rspan,
                                    format!(
                                        "Memory safety error (Double-Free): outer variable '{k}' is released by {api} inside a loop without reassignment or exiting"
                                    ),
                                );
                            }
                        }
                    }
                }
                Stmt::IndexAssign { name, index, value, span } => {
                    if let Some((api, rspan)) = self.released_vars.get(name).cloned() {
                        self.error(
                            *span,
                            format!(
                                "Memory safety error (Use-After-Free): '{name}' was already released by {api} at {}:{}",
                                rspan.line, rspan.col
                            ),
                        );
                    }
                    self.check_expr_guards(index, *span);
                    self.check_expr_guards(value, *span);
                }
                Stmt::Loop { body, .. } => {
                    let outer_vars = self.all_scope_vars();
                    let before_rel = self.released_vars.clone();
                    self.push_scope();
                    self.check_block(body);
                    self.pop_scope();
                    if !Self::block_always_exits(body) {
                        for (k, (api, rspan)) in self.released_vars.clone() {
                            if outer_vars.contains(&k) && !before_rel.contains_key(&k) {
                                self.error(
                                    rspan,
                                    format!(
                                        "Memory safety error (Double-Free): outer variable '{k}' is released by {api} inside a loop without reassignment or exiting"
                                    ),
                                );
                            }
                        }
                    }
                }
                Stmt::While { cond, body, span } => {
                    self.check_expr_guards(cond, *span);
                    let outer_vars = self.all_scope_vars();
                    let before_rel = self.released_vars.clone();
                    self.push_scope();
                    self.check_block(body);
                    self.pop_scope();
                    if !Self::block_always_exits(body) {
                        for (k, (api, rspan)) in self.released_vars.clone() {
                            if outer_vars.contains(&k) && !before_rel.contains_key(&k) {
                                self.error(
                                    rspan,
                                    format!(
                                        "Memory safety error (Double-Free): outer variable '{k}' is released by {api} inside a loop without reassignment or exiting"
                                    ),
                                );
                            }
                        }
                    }
                }
                Stmt::Expr(expr, span) => {
                    if let Some((api, target_name)) = Self::is_release_call(expr) {
                        if let Some((prev_api, prev_span)) = self.released_vars.get(&target_name).cloned() {
                            self.error(
                                *span,
                                format!(
                                    "Memory safety error (Double-Free): '{target_name}' was already released by {prev_api} at {}:{}",
                                    prev_span.line, prev_span.col
                                ),
                            );
                        } else {
                            self.released_vars.insert(target_name, (api, *span));
                        }
                    }
                    self.check_expr_guards(expr, *span);
                    if let Expr::Call { callee, args, .. } = expr {
                        if matches!(callee.as_ref(), Expr::Ident(n) if n == "input") {
                            for arg in args {
                                if arg.name.as_deref() == Some("bind") {
                                    if let Expr::Ident(var_name) = &arg.value {
                                        let is_num = self
                                            .lookup(var_name)
                                            .and_then(|v| v.ty.as_ref())
                                            .is_some_and(|t| {
                                                matches!(t, TypeName::Num | TypeName::Int)
                                            });
                                        if is_num && checked_set.insert(var_name.clone()) {
                                            nan_bound_vars.push((var_name.clone(), *span));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                Stmt::Return(expr_opt, span) => {
                    if let Some(expr) = expr_opt {
                        self.check_expr_guards(expr, *span);
                    }
                    if let (Some(expected), Some(expr)) = (&self.current_ret_ty.clone(), expr_opt) {
                        if let Some(actual) = self.infer_expr(expr) {
                            if !Self::types_compatible(expected, &actual) {
                                self.error(
                                    *span,
                                    format!(
                                        "Return type mismatch: expected {expected:?}, got {actual:?}"
                                    ),
                                );
                            }
                        }
                    }
                }
                Stmt::TryCatch {
                    try_body,
                    catch_var,
                    catch_body,
                    finally_body,
                    ..
                } => {
                    self.push_scope();
                    self.check_block(try_body);
                    self.pop_scope();
                    if !catch_body.is_empty() {
                        self.push_scope();
                        if let Some(cv) = catch_var {
                            self.define(
                                cv.clone(),
                                VarInfo {
                                    ty: Some(TypeName::Text),
                                    is_const: false,
                                },
                            );
                        }
                        self.check_block(catch_body);
                        self.pop_scope();
                    }
                    if !finally_body.is_empty() {
                        self.push_scope();
                        self.check_block(finally_body);
                        self.pop_scope();
                    }
                }
                Stmt::Throw { value, span } => {
                    self.check_expr_guards(value, *span);
                    let _ = self.infer_expr(value);
                }
                Stmt::TimerHook {
                    delay_ms,
                    body,
                    span,
                    ..
                } => {
                    if self.doc_type != DocType::Script {
                        self.error(
                            *span,
                            "'after'/'every' timers are only allowed in <!DOCTYPE script>",
                        );
                    }
                    let _ = self.infer_expr(delay_ms);
                    self.push_scope();
                    self.check_block(body);
                    self.pop_scope();
                }
                Stmt::ServerConfig { value, span, .. } => {
                    if self.doc_type != DocType::Script {
                        self.error(
                            *span,
                            "Server configuration ('port'/'cors') is only allowed in <!DOCTYPE script>",
                        );
                    }
                    let _ = self.infer_expr(value);
                }
                Stmt::StaticMount { span, .. } => {
                    if self.doc_type != DocType::Script {
                        self.error(
                            *span,
                            "'static' mount is only allowed in <!DOCTYPE script>",
                        );
                    }
                }
                Stmt::BeforeHook {
                    req_param,
                    body,
                    span,
                } => {
                    if self.doc_type != DocType::Script {
                        self.error(
                            *span,
                            "'before' hook is only allowed in <!DOCTYPE script>",
                        );
                    }
                    self.push_scope();
                    self.define(
                        req_param.clone(),
                        VarInfo {
                            ty: Some(TypeName::Any),
                            is_const: true,
                        },
                    );
                    self.check_block(body);
                    self.pop_scope();
                }
                Stmt::Route {
                    method,
                    path,
                    req_param,
                    body,
                    span,
                } => {
                    if self.doc_type != DocType::Script {
                        self.error(
                            *span,
                            format!(
                                "Route '{method} {path}' is only allowed in <!DOCTYPE script>"
                            ),
                        );
                    }
                    self.push_scope();
                    self.define(
                        req_param.clone(),
                        VarInfo {
                            ty: Some(TypeName::Any),
                            is_const: true,
                        },
                    );
                    self.check_block(body);
                    self.pop_scope();
                }
                Stmt::Break(_) | Stmt::Continue(_) => {}
            }
        }

        // Enforce NaN guard rule for numeric variables bound via input(...)
        for (var_name, span) in nan_bound_vars {
            if !Self::block_has_nan_guard(stmts, &var_name) {
                self.error(
                    span,
                    format!(
                        "Numeric variable '{var_name}' receives external input without a '{var_name}.NaN' guard in this block"
                    ),
                );
            }
        }
    }
    fn nodes_call_component(nodes: &[WebNode], target: &str) -> bool {
        nodes.iter().any(|n| match n {
            WebNode::ComponentCall { name, children, .. } => {
                name == target || Self::nodes_call_component(children, target)
            }
            WebNode::Element { children, .. } => Self::nodes_call_component(children, target),
            WebNode::If {
                then_nodes,
                else_nodes,
                ..
            } => {
                Self::nodes_call_component(then_nodes, target)
                    || Self::nodes_call_component(else_nodes, target)
            }
            WebNode::Match { arms, .. } => arms
                .iter()
                .any(|(_, b)| Self::nodes_call_component(b, target)),
            WebNode::ForIn { body, .. } | WebNode::ForRange { body, .. } => {
                Self::nodes_call_component(body, target)
            }
            WebNode::Router { routes, .. } => routes
                .iter()
                .any(|(_, b)| Self::nodes_call_component(b, target)),
            _ => false,
        })
    }
}

pub fn check(program: &Program) -> Result<(), Vec<CheckError>> {
    check_with_warnings(program).map(|_| ())
}

pub fn check_with_warnings(program: &Program) -> Result<Vec<String>, Vec<CheckError>> {
    let mut checker = Checker::new(program.doc_type);
    // Pre-register top-level extensions so forward-referenced helpers/computed expressions see them
    for s in &program.stmts {
        if let Stmt::Ext { name, .. } = s {
            checker.exts.insert(name.clone());
        }
    }
    if program.doc_type == DocType::Web {
        if !program.stmts.is_empty() {
            checker.check_block(&program.stmts);
        }
        checker.check_web_nodes(&program.web_nodes);
    } else {
        checker.check_block(&program.stmts);
    }
    checker.check_arc_cycles();
    if checker.errors.is_empty() {
        Ok(checker.warnings)
    } else {
        Err(checker.errors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;
    use crate::parser::parse;

    fn check_src(src: &str) -> Result<(), Vec<CheckError>> {
        let tokens = tokenize(src).expect("lex ok");
        let prog = parse(&tokens).expect("parse ok");
        check(&prog)
    }

    #[test]
    fn reject_reassign_const() {
        let src = "<!DOCTYPE app.windows>\nconst X:num = 10\nX = 20\n";
        let errs = check_src(src).expect_err("should reject const reassignment");
        assert!(errs.iter().any(|e| e.message.contains("const")));
    }

    #[test]
    fn reject_text_assigned_to_num() {
        let src = "<!DOCTYPE app.windows>\nvar score:num = \"abc\"\n";
        let errs = check_src(src).expect_err("should reject type mismatch");
        assert!(errs.iter().any(|e| e.message.contains("Type mismatch")));
    }

    #[test]
    fn reject_for_zero_step() {
        let src = "<!DOCTYPE app.windows>\nfor i in 1, 5, 0:\n\tprint(\"x\")\n";
        let errs = check_src(src).expect_err("should reject zero step");
        assert!(errs.iter().any(|e| e.message.contains("step")));
    }

    #[test]
    fn reject_unguarded_nan_input() {
        let src = r#"<!DOCTYPE app.windows>
var temp:num
loop:
	input(placeholder = "num:", bind = temp)
	print("value")
"#;
        let errs = check_src(src).expect_err("should reject unguarded NaN input");
        assert!(errs.iter().any(|e| e.message.contains("NaN")));
    }

    #[test]
    fn allow_guarded_nan_input() {
        let src = r#"<!DOCTYPE app.windows>
var temp:num
loop:
	input(placeholder = "num:", bind = temp)
	if temp.NaN {
		print("not a number")
		continue
	}
	break
"#;
        assert!(check_src(src).is_ok());
    }

    #[test]
    fn reject_fs_in_web_doctype() {
        let src = "<!DOCTYPE web>\nbody:\n\tfs.readText(path = \"secret.txt\")\n";
        let errs = check_src(src).expect_err("should reject fs in web");
        assert!(errs.iter().any(|e| e.message.contains("fs")));
    }

    #[test]
    fn allow_valid_web_page() {
        let src = r#"<!DOCTYPE web>
title = "Demo"
css = "./style.css"
body:
	div.card:
		h1 "Hello"
"#;
        assert!(check_src(src).is_ok());
    }

    #[test]
    fn untyped_var_defaults_to_any_and_accepts_reassignment() {
        let src = "<!DOCTYPE app.windows>\nvar x = 10\nx = \"hello\"\n";
        assert!(check_src(src).is_ok());
    }

    #[test]
    fn explicit_any_accepts_mixed_reassignments() {
        let src = "<!DOCTYPE app.windows>\nvar z:any = 10\nz = \"ok\"\nz = true\n";
        assert!(check_src(src).is_ok());
    }

    #[test]
    fn typed_num_still_rejects_text_reassignment() {
        let src = "<!DOCTYPE app.windows>\nvar y:num = 10\ny = \"hello\"\n";
        let errs = check_src(src).expect_err("should reject text assigned to num");
        assert!(errs.iter().any(|e| e.message.contains("Type mismatch")));
    }

    #[test]
    fn func_checks_return_type_and_infers_call() {
        let ok_src = r#"<!DOCTYPE app.windows>
func add(a:num, b:num):num {
	return a + b
}
var res:num = add(3, 4)
"#;
        assert!(check_src(ok_src).is_ok());

        let bad_ret = r#"<!DOCTYPE app.windows>
func bad():num {
	return "not a number"
}
"#;
        let errs = check_src(bad_ret).expect_err("should reject mismatched return type");
        assert!(errs.iter().any(|e| e.message.contains("Return type mismatch")));
    }

    #[test]
    fn route_allowed_in_zscript_rejected_in_app_windows() {
        let ok_src = r#"<!DOCTYPE script>
get "/api/status" (req) {
	return "ok"
}
"#;
        assert!(check_src(ok_src).is_ok());

        let bad_src = r#"<!DOCTYPE app.windows>
get "/api/status" (req) {
	return "ok"
}
"#;
        let errs = check_src(bad_src).expect_err("should reject route in app.windows");
        assert!(errs.iter().any(|e| e.message.contains("script")));
    }

    #[test]
    fn ext_guards_window_and_stage() {
        let missing_win = "<!DOCTYPE app.windows>\nwindow \"App\" (400 x 300):\n\tlabel \"hi\"\n";
        assert!(check_src(missing_win).is_err());
        let ok_win = "<!DOCTYPE app.windows>\next window\nwindow \"App\" (400 x 300):\n\tlabel \"hi\"\n";
        assert!(check_src(ok_win).is_ok());

        let missing_stage = "<!DOCTYPE app.windows>\nstage \"G\" (320 x 240):\n\ton draw:\n\t\tdraw.clear(\"#000000\")\n";
        assert!(check_src(missing_stage).is_err());
        let ok_2d = "<!DOCTYPE app.windows>\next game.2d\nstage \"G\" (320 x 240):\n\ton draw:\n\t\tdraw.clear(\"#000000\")\n";
        assert!(check_src(ok_2d).is_ok());
        let ok_3d = "<!DOCTYPE app.windows>\next game.3d\nstage \"G\" (320 x 240):\n\ton draw:\n\t\tdraw3d.clear(\"#000000\")\n";
        assert!(check_src(ok_3d).is_ok());
    }

    #[test]
    fn a11y_warnings_are_non_blocking() {
        let src = "<!DOCTYPE web>\nbody:\n\timg(src = \"a.png\")\n\tbutton\n\tinput(type = \"text\")\n";
        let tokens = tokenize(src).expect("lex ok");
        let prog = parse(&tokens).expect("parse ok");
        let warnings = check_with_warnings(&prog).expect("warnings must not fail check");
        assert!(warnings.iter().any(|w| w.contains("alt")), "warnings={warnings:?}");
        assert!(warnings.iter().any(|w| w.contains("aria-label")), "warnings={warnings:?}");
        assert!(warnings.len() >= 3, "warnings={warnings:?}");
    }

    #[test]
    fn ext_math_guards_advanced_math_but_allows_basic_math() {
        let basic_ok = r#"<!DOCTYPE app.windows>
var a:num = math.sqrt(16) + math.abs(-3) + math.clamp(12, 0, 10) + math.round(math.sin(math.PI / 2)) + math.pow(2, 3) + math.hypot(3, 4)
print("{a}")
"#;
        assert!(check_src(basic_ok).is_ok(), "basic math must work without ext math");

        for bad in [
            "<!DOCTYPE app.windows>\nvar f:num = 5!\n",
            "<!DOCTYPE app.windows>\nvar c:num = math.comb(5, 2)\n",
            "<!DOCTYPE app.windows>\nvar p:num = math.normPdf(0, 0, 1)\n",
            "<!DOCTYPE app.windows>\nlist xs:num = [1, 2, 3]\nvar m:num = stat.mean(xs)\n",
            "<!DOCTYPE app.windows>\nfunc f(x:num):num { return x * x }\nvar d:num = calc.diff(f, 2)\n",
            "<!DOCTYPE app.windows>\nvar l:num = vec.len2(3, 4)\n",
            "<!DOCTYPE app.windows>\nlist xs:num = [1, 2, 3]\nprint(\"{stat.sum(xs)}\")\n",
            "<!DOCTYPE web>\nlist xs:num = [1, 2]\ncomputed avg = stat.mean(xs)\nbody:\n\tp \"{avg}\"\n",
        ] {
            let errs = check_src(bad).expect_err(&format!("expected ext math error for: {bad}"));
            assert!(
                errs.iter().any(|e| e.message.contains("ext math")),
                "expected 'ext math' error for {bad}, got {errs:?}"
            );
        }

        let ok_native = "<!DOCTYPE app.windows>\next math\nlist xs:num = [1, 2, 3]\nvar f:num = 5!\nprint(\"{f},{stat.mean(xs)},{vec.len2(3, 4)}\")\n";
        assert!(check_src(ok_native).is_ok());

        let ok_web = "<!DOCTYPE web>\next math\nlist xs:num = [1, 2, 3]\ncomputed avg = stat.mean(xs)\nbody:\n\tp \"{avg}\"\n";
        assert!(check_src(ok_web).is_ok());
    }

    #[test]
    fn ext_game_unifies_2d_and_3d() {
        let unified = "<!DOCTYPE app.windows>\next game\nstage \"Unified\" (640 x 480):\n\ton draw:\n\t\tdraw.clear(\"#000000\")\n\t\tdraw.box(0, 0, 0, 1, 1, 1, 0, 0, 0, \"#38bdf8\")\n\t\tdraw.text(10, 10, \"HUD\", 2, \"#ffffff\")\n";
        assert!(check_src(unified).is_ok());
        let legacy_2d = "<!DOCTYPE app.windows>\next game.2d\nstage \"Legacy2D\" (320 x 240):\n\ton draw:\n\t\tdraw.clear(\"#000000\")\n";
        assert!(check_src(legacy_2d).is_ok());
        let legacy_3d = "<!DOCTYPE app.windows>\next game.3d\nstage \"Legacy3D\" (320 x 240):\n\ton draw:\n\t\tdraw3d.clear(\"#000000\")\n";
        assert!(check_src(legacy_3d).is_ok());
    }

    #[test]
    fn m2_enum_exhaustiveness_and_optional_and_generics() {
        let non_exhaustive = r#"<!DOCTYPE app.windows>
enum Shape {
    Circle(r: num)
    Rect(w: num, h: num)
    Point
}
var s: Shape = Shape.Point
match s:
    Shape.Circle(r) ->
        print("{r}")
    Shape.Rect(w, h) ->
        print("{w * h}")
"#;
        let errs = check_src(non_exhaustive).expect_err("non-exhaustive match must fail");
        assert!(
            errs.iter().any(|e| e.message.contains("Point") || e.message.contains("窮舉") || e.message.contains("exhaustive") || e.message.contains("未處理")),
            "unexpected errs: {errs:?}"
        );

        let exhaustive_ok = r#"<!DOCTYPE app.windows>
enum Result<T, E> {
    Ok(val: T)
    Err(msg: E)
}
type Box<T> {
    item: T
}
extend Box<T> {
    func get():T {
        return this.item
    }
}
func identity<T>(x: T):T {
    return x
}
var r: Result<num, text> = Result.Ok(42)
match r:
    Result.Ok(v) ->
        print("{v}")
    Result.Err(m) ->
        print("{m}")
var b: Box<num> = Box<num>(item = identity<num>(7))
var n: num? = null
print("{b.get()} {n ?? 9}")
"#;
        assert!(check_src(exhaustive_ok).is_ok(), "got {:?}", check_src(exhaustive_ok).err());
    }

    #[test]
    fn memory_safety_blocks_use_after_release_and_double_free() {
        let uaf = "<!DOCTYPE app.windows>\nvar s: text = \"hi\"\narc.release(s)\nprint(s)\n";
        let errs = check_src(uaf).expect_err("should catch use-after-release");
        assert!(errs.iter().any(|e| e.message.contains("Use-After-Free")), "got {errs:?}");

        let dbl = "<!DOCTYPE app.windows>\nvar s: text = \"hi\"\narc.release(s)\narc.release(s)\n";
        let errs = check_src(dbl).expect_err("should catch double-free");
        assert!(errs.iter().any(|e| e.message.contains("Double-Free")), "got {errs:?}");

        let ffi_uaf = "<!DOCTYPE app.windows>\next ffi\nvar p: num = ffi.alloc(16)\nffi.free(p)\nprint(\"{ffi.readText(p)}\")\n";
        let errs = check_src(ffi_uaf).expect_err("should catch ffi use-after-free");
        assert!(errs.iter().any(|e| e.message.contains("Use-After-Free")), "got {errs:?}");

        let reinit_ok = "<!DOCTYPE app.windows>\nvar s: text = \"a\"\narc.release(s)\ns = \"b\"\nprint(s)\n";
        assert!(check_src(reinit_ok).is_ok(), "reinit should be allowed: {:?}", check_src(reinit_ok).err());

        let loop_local_ok = "<!DOCTYPE app.windows>\nvar i: num = 0\nwhile i < 5 {\n    var s: text = \"x\"\n    arc.release(s)\n    i += 1\n}\n";
        assert!(check_src(loop_local_ok).is_ok(), "loop-local release should be allowed: {:?}", check_src(loop_local_ok).err());

        let loop_outer_dbl = "<!DOCTYPE app.windows>\nvar s: text = \"x\"\nvar i: num = 0\nwhile i < 5 {\n    arc.release(s)\n    i += 1\n}\n";
        let errs = check_src(loop_outer_dbl).expect_err("outer release inside loop should fail");
        assert!(errs.iter().any(|e| e.message.contains("Double-Free")), "got {errs:?}");
    }

    #[test]
    fn memory_safety_blocks_data_race_in_spawn() {
        let mut_outer = "<!DOCTYPE app.windows>\nvar n: num = 0\nvar t = spawn {\n    n += 1\n    return n\n}\n";
        let errs = check_src(mut_outer).expect_err("should block mutating outer var in spawn");
        assert!(errs.iter().any(|e| e.message.contains("Data Race")), "got {errs:?}");

        let capture_list = "<!DOCTYPE app.windows>\nlist xs: num = [1, 2, 3]\nvar t = spawn {\n    return xs.length()\n}\n";
        let errs = check_src(capture_list).expect_err("should block capturing mutable list in spawn");
        assert!(errs.iter().any(|e| e.message.contains("Data Race")), "got {errs:?}");

        let safe_sync = "<!DOCTYPE app.windows>\nconst K: num = 5\nvar ch: Channel<num> = channel<num>()\nvar m: Mutex<num> = mutex<num>(0)\nvar t = spawn {\n    ch.send(K)\n    m.set(K)\n    return K\n}\n";
        assert!(check_src(safe_sync).is_ok(), "const/Channel/Mutex should pass: {:?}", check_src(safe_sync).err());
    }

    #[test]
    fn memory_safety_blocks_iterator_invalidation() {
        let bad_add = "<!DOCTYPE app.windows>\nlist xs: num = [1, 2, 3]\nfor x in xs {\n    xs.add(x)\n}\n";
        let errs = check_src(bad_add).expect_err("should block add during for-in");
        assert!(errs.iter().any(|e| e.message.contains("Iterator Invalidation")), "got {errs:?}");

        let bad_clear = "<!DOCTYPE app.windows>\nlist xs: num = [1, 2, 3]\nfor x in xs {\n    xs.clear()\n}\n";
        let errs = check_src(bad_clear).expect_err("should block clear during for-in");
        assert!(errs.iter().any(|e| e.message.contains("Iterator Invalidation")), "got {errs:?}");

        let good_other = "<!DOCTYPE app.windows>\nlist xs: num = [1, 2, 3]\nlist ys: num = []\nfor x in xs {\n    ys.add(x + xs.length())\n}\n";
        assert!(check_src(good_other).is_ok(), "mutating another list should pass: {:?}", check_src(good_other).err());
    }

    #[test]
    fn memory_safety_detects_strong_arc_cycles() {
        let cycle_err = "<!DOCTYPE app.windows>\ntype A {\n    b: B?\n}\ntype B {\n    a: A?\n}\n";
        let errs = check_src(cycle_err).expect_err("should detect strong A <-> B cycle");
        assert!(errs.iter().any(|e| e.message.contains("ARC Reference Cycle")), "got {errs:?}");

        let cycle_broken = "<!DOCTYPE app.windows>\ntype A {\n    b: B?\n}\ntype B {\n    a: weak A\n}\n";
        let tokens = tokenize(cycle_broken).expect("lex ok");
        let prog = parse(&tokens).expect("parse ok");
        let warns = check_with_warnings(&prog).expect("weak should break cycle");
        assert!(warns.is_empty(), "expected no warnings: {warns:?}");

        let self_strong = "<!DOCTYPE app.windows>\ntype Node {\n    next: Node?\n}\n";
        let tokens = tokenize(self_strong).expect("lex ok");
        let prog = parse(&tokens).expect("parse ok");
        let warns = check_with_warnings(&prog).expect("self strong link should warn not error");
        assert!(warns.iter().any(|w| w.contains("ARC warning")), "expected ARC warning: {warns:?}");
    }
}
