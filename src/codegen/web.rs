use crate::ast::{AssignOp, BinOp, Expr, Program, Stmt, UnaryOp, WebAttr, WebNode};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn escape_attr_single(s: &str) -> String {
    escape_html(s).replace('\'', "&#39;")
}

fn emit_js_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn is_void_tag(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn is_bool_dom_attr(attr: &str) -> bool {
    matches!(
        attr,
        "disabled" | "checked" | "readonly" | "hidden" | "required" | "selected" | "open" | "autofocus" | "multiple"
    )
}

fn is_raw_text_tag(tag: &str) -> bool {
    matches!(tag, "option" | "textarea" | "title")
}

fn is_svg_tag(tag: &str) -> bool {
    matches!(
        tag,
        "svg"
            | "g"
            | "path"
            | "rect"
            | "circle"
            | "ellipse"
            | "line"
            | "polyline"
            | "polygon"
            | "text"
            | "tspan"
            | "defs"
            | "linearGradient"
            | "radialGradient"
            | "stop"
            | "clipPath"
            | "use"
    )
}

fn svg_attr_name(k: &str) -> String {
    match k {
        "viewBox" | "preserveAspectRatio" | "gradientUnits" | "patternUnits" | "clipPathUnits" => {
            k.to_string()
        }
        other => {
            if other.contains('-') {
                other.to_string()
            } else {
                let mut out = String::with_capacity(other.len() + 4);
                for ch in other.chars() {
                    if ch.is_ascii_uppercase() {
                        out.push('-');
                        out.push(ch.to_ascii_lowercase());
                    } else {
                        out.push(ch);
                    }
                }
                out
            }
        }
    }
}

fn input_kind_from_attrs(tag: &str, attrs: &[WebAttr]) -> &'static str {
    if tag == "select" {
        return "select";
    }
    if tag == "textarea" {
        return "textarea";
    }
    for a in attrs {
        if let WebAttr::KeyValue { key, value } = a {
            if key == "type" {
                return match value.as_str() {
                    "checkbox" => "checkbox",
                    "radio" => "radio",
                    "number" | "range" | "num" | "int" => "number",
                    _ => "text",
                };
            }
        }
    }
    "text"
}

fn split_template(text: &str) -> Vec<(bool, String)> {
    let mut parts = Vec::new();
    let mut buf = String::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '{' {
            if !buf.is_empty() {
                parts.push((false, std::mem::take(&mut buf)));
            }
            let mut depth = 1usize;
            let mut expr = String::new();
            for ic in chars.by_ref() {
                if ic == '{' {
                    depth += 1;
                    expr.push(ic);
                } else if ic == '}' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    expr.push(ic);
                } else {
                    expr.push(ic);
                }
            }
            if !expr.trim().is_empty() {
                parts.push((true, expr.trim().to_string()));
            }
        } else {
            buf.push(ch);
        }
    }
    if !buf.is_empty() {
        parts.push((false, buf));
    }
    parts
}

#[derive(Default)]
struct FeatureFlags {
    math: bool,
    stat: bool,
    chart: bool,
    fetch: bool,
    ws: bool,
    storage: bool,
    net: bool,
    nav: bool,
    theme: bool,
    fact: bool,
}

#[derive(Clone)]
struct ComponentDef {
    params: Vec<(String, Option<Expr>)>,
    body: Vec<WebNode>,
}

struct WebEmitter {
    bindings: Vec<(String, String)>, // (js_expr, mode: "span" | "text" | "value")
    models: Vec<(String, String)>,   // (var_name, kind)
    dyn_attrs: Vec<(String, String, String, String)>, // (id, attr, js_expr, base_class)
    slots: Vec<String>,              // JS body inside __zg_mount(idx, (_frag) => { ... })
    link_active: Vec<(String, String)>, // (id, to_path)
    dom_counter: usize,
    type_names: HashSet<String>,
    state_vars: Vec<String>,
    components: HashMap<String, ComponentDef>,
    prop_subst: Vec<HashMap<String, Expr>>,
    event_subst: Vec<HashMap<String, Vec<Stmt>>>,
    features: FeatureFlags,
    base_dir: Option<std::path::PathBuf>,
}

impl WebEmitter {
    fn new(program: &Program, base_dir: Option<&std::path::Path>) -> Self {
        let mut type_names = HashSet::new();
        let mut state_vars = Vec::new();
        let mut components = HashMap::new();
        for stmt in &program.stmts {
            match stmt {
                Stmt::TypeDecl { name, .. } => {
                    type_names.insert(name.clone());
                }
                Stmt::VarDecl { name, .. }
                | Stmt::ListDecl { name, .. }
                | Stmt::MapDecl { name, .. }
                | Stmt::Computed { name, .. } => {
                    if !state_vars.contains(name) {
                        state_vars.push(name.clone());
                    }
                }
                Stmt::ComponentDecl {
                    name, params, body, ..
                } => {
                    components.insert(
                        name.clone(),
                        ComponentDef {
                            params: params.iter().map(|(n, _, d)| (n.clone(), d.clone())).collect(),
                            body: body.clone(),
                        },
                    );
                }
                _ => {}
            }
        }
        Self {
            bindings: Vec::new(),
            models: Vec::new(),
            dyn_attrs: Vec::new(),
            slots: Vec::new(),
            link_active: Vec::new(),
            dom_counter: 0,
            type_names,
            state_vars,
            components,
            prop_subst: Vec::new(),
            event_subst: Vec::new(),
            features: FeatureFlags::default(),
            base_dir: base_dir.map(|p| p.to_path_buf()),
        }
    }

    fn resolve_prop(&self, name: &str) -> Option<Expr> {
        for scope in self.prop_subst.iter().rev() {
            if let Some(expr) = scope.get(name) {
                return Some(expr.clone());
            }
        }
        None
    }

    fn substitute_expr(&self, expr: &Expr) -> Expr {
        if self.prop_subst.is_empty() {
            return expr.clone();
        }
        match expr {
            Expr::Ident(n) => self.resolve_prop(n).unwrap_or_else(|| expr.clone()),
            Expr::Binary { left, op, right } => Expr::Binary {
                left: Box::new(self.substitute_expr(left)),
                op: *op,
                right: Box::new(self.substitute_expr(right)),
            },
            Expr::Unary { op, operand } => Expr::Unary {
                op: *op,
                operand: Box::new(self.substitute_expr(operand)),
            },
            Expr::Member { object, name } => Expr::Member {
                object: Box::new(self.substitute_expr(object)),
                name: name.clone(),
            },
            Expr::Call { callee, type_args, args } => Expr::Call {
                callee: Box::new(self.substitute_expr(callee)),
                type_args: type_args.clone(),
                args: args
                    .iter()
                    .map(|a| crate::ast::CallArg {
                        name: a.name.clone(),
                        value: self.substitute_expr(&a.value),
                    })
                    .collect(),
            },
            Expr::Index { object, index } => Expr::Index {
                object: Box::new(self.substitute_expr(object)),
                index: Box::new(self.substitute_expr(index)),
            },
            Expr::Ternary {
                cond,
                then_expr,
                else_expr,
            } => Expr::Ternary {
                cond: Box::new(self.substitute_expr(cond)),
                then_expr: Box::new(self.substitute_expr(then_expr)),
                else_expr: Box::new(self.substitute_expr(else_expr)),
            },
            Expr::ListLiteral(items) => {
                Expr::ListLiteral(items.iter().map(|i| self.substitute_expr(i)).collect())
            }
            Expr::ObjectLiteral(pairs) => Expr::ObjectLiteral(
                pairs
                    .iter()
                    .map(|(k, v)| (k.clone(), self.substitute_expr(v)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }

    fn note_feature_ident(&mut self, name: &str) {
        match name {
            "math" => self.features.math = true,
            "stat" => self.features.stat = true,
            "storage" => self.features.storage = true,
            "net" => self.features.net = true,
            "nav" => self.features.nav = true,
            "theme" => {
                self.features.theme = true;
                self.features.storage = true;
            }
            _ => {}
        }
    }

    fn emit_js_expr(&mut self, expr: &Expr) -> String {
        let expr = self.substitute_expr(expr);
        self.emit_js_expr_inner(&expr)
    }

    fn emit_js_expr_inner(&mut self, expr: &Expr) -> String {
        match expr {
            Expr::Number(_, raw) => raw.clone(),
            Expr::Str(s) => emit_js_str(s),
            Expr::Bool(b) => (if *b { "true" } else { "false" }).to_string(),
            Expr::Null => "null".to_string(),
            Expr::Undefined => "undefined".to_string(),
            Expr::Weak(inner) => self.emit_js_expr_inner(inner),
            Expr::Await(inner) => format!("(await {})", self.emit_js_expr_inner(inner)),
            Expr::Spawn(inner) => format!("Promise.resolve().then({})", self.emit_js_expr_inner(inner)),
            Expr::Ident(n) => {
                self.note_feature_ident(n);
                n.clone()
            }
            Expr::ListLiteral(items) => {
                let parts: Vec<String> = items.iter().map(|e| self.emit_js_expr_inner(e)).collect();
                format!("[{}]", parts.join(", "))
            }
            Expr::ObjectLiteral(pairs) => {
                let parts: Vec<String> = pairs
                    .iter()
                    .map(|(k, v)| format!("{}: {}", emit_js_str(k), self.emit_js_expr_inner(v)))
                    .collect();
                format!("({{ {} }})", parts.join(", "))
            }
            Expr::Unary { op, operand } => match op {
                UnaryOp::Not => format!("(!{})", self.emit_js_expr_inner(operand)),
                UnaryOp::Neg => format!("(-{})", self.emit_js_expr_inner(operand)),
                UnaryOp::Fact => {
                    self.features.fact = true;
                    format!("__zeng_fact({})", self.emit_js_expr_inner(operand))
                }
            },
            Expr::Binary { left, op, right } => {
                let op_s = match op {
                    BinOp::Coalesce => "??",
                    BinOp::Or => "||",
                    BinOp::And => "&&",
                    BinOp::Eq => "===",
                    BinOp::NotEq => "!==",
                    BinOp::Lt => "<",
                    BinOp::LtEq => "<=",
                    BinOp::Gt => ">",
                    BinOp::GtEq => ">=",
                    BinOp::Add => "+",
                    BinOp::Sub => "-",
                    BinOp::Mul => "*",
                    BinOp::Div => "/",
                    BinOp::Mod => "%",
                    BinOp::Pow => "**",
                };
                format!(
                    "({} {op_s} {})",
                    self.emit_js_expr_inner(left),
                    self.emit_js_expr_inner(right)
                )
            }
            Expr::Member { object, name } if name == "NaN" => {
                format!("Number.isNaN({})", self.emit_js_expr_inner(object))
            }
            Expr::Member { object, name } => {
                if let Expr::Ident(n) = object.as_ref() {
                    self.note_feature_ident(n);
                }
                format!("{}.{name}", self.emit_js_expr_inner(object))
            }
            Expr::ArrowFn { params, body, .. } => {
                let pstr = params.join(", ");
                let bjs = self.emit_js_expr_inner(body);
                format!("(({pstr}) => ({bjs}))")
            }
            Expr::Closure { params, body, .. } => {
                let pstr: Vec<String> = params.iter().map(|(n, _)| n.clone()).collect();
                let bjs: Vec<String> = body
                    .iter()
                    .map(|s| self.emit_js_stmt(s))
                    .filter(|s| !s.is_empty())
                    .collect();
                format!("(({}) => {{ {} }})", pstr.join(", "), bjs.join(" "))
            }
            Expr::AsyncCallback {
                callee,
                args,
                params,
                body,
            } => {
                if let Expr::Member { object, name } = callee.as_ref() {
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "fetch") {
                        self.features.fetch = true;
                        let method = match name.as_str() {
                            "post" => "POST",
                            "put" => "PUT",
                            "delete" => "DELETE",
                            _ => "GET",
                        };
                        let url_js = args
                            .first()
                            .map(|a| self.emit_js_expr_inner(&a.value))
                            .unwrap_or_else(|| "\"\"".to_string());
                        let body_js = args
                            .get(1)
                            .map(|a| self.emit_js_expr_inner(&a.value))
                            .unwrap_or_else(|| "null".to_string());
                        let pstr = params.join(", ");
                        let bjs: Vec<String> = body
                            .iter()
                            .map(|s| self.emit_js_stmt(s))
                            .filter(|s| !s.is_empty())
                            .collect();
                        return format!(
                            "__zg_fetch(\"{method}\", {url_js}, {body_js}, ({pstr}) => {{ {} __zeng_render(); }})",
                            bjs.join(" ")
                        );
                    }
                }
                let pstr = params.join(", ");
                let bjs: Vec<String> = body
                    .iter()
                    .map(|s| self.emit_js_stmt(s))
                    .filter(|s| !s.is_empty())
                    .collect();
                let arg_s: Vec<String> =
                    args.iter().map(|a| self.emit_js_expr_inner(&a.value)).collect();
                let mut all_args = arg_s;
                all_args.push(format!("({pstr}) => {{ {} __zeng_render(); }}", bjs.join(" ")));
                format!("{}({})", self.emit_js_expr_inner(callee), all_args.join(", "))
            }
            Expr::Call { callee, args, .. } => {
                if let Expr::Ident(fn_name) = callee.as_ref() {
                    if self.type_names.contains(fn_name) {
                        let fields: Vec<String> = args
                            .iter()
                            .filter_map(|a| {
                                a.name.as_ref().map(|k| {
                                    format!("{k}: {}", self.emit_js_expr_inner(&a.value))
                                })
                            })
                            .collect();
                        return format!("({{ {} }})", fields.join(", "));
                    }
                    if fn_name == "toText" && args.len() == 1 {
                        return format!("String({})", self.emit_js_expr_inner(&args[0].value));
                    }
                    if fn_name == "toNum" && args.len() == 1 {
                        return format!("Number({})", self.emit_js_expr_inner(&args[0].value));
                    }
                    if fn_name == "print" {
                        let arg_s: Vec<String> = args
                            .iter()
                            .map(|a| self.emit_js_expr_inner(&a.value))
                            .collect();
                        return format!("console.log({})", arg_s.join(", "));
                    }
                    if fn_name == "random" && args.len() == 2 {
                        let lo = self.emit_js_expr_inner(&args[0].value);
                        let hi = self.emit_js_expr_inner(&args[1].value);
                        return format!("Math.floor(Math.random() * (({hi}) - ({lo}) + 1) + ({lo}))");
                    }
                }
                if let Expr::Member { object, name } = callee.as_ref() {
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "fetch") {
                        self.features.fetch = true;
                        let method = match name.as_str() {
                            "post" => "POST",
                            "put" => "PUT",
                            "delete" => "DELETE",
                            _ => "GET",
                        };
                        let url_js = args
                            .first()
                            .map(|a| self.emit_js_expr_inner(&a.value))
                            .unwrap_or_else(|| "\"\"".to_string());
                        let body_js = args
                            .get(1)
                            .map(|a| self.emit_js_expr_inner(&a.value))
                            .unwrap_or_else(|| "null".to_string());
                        return format!("__zg_fetch(\"{method}\", {url_js}, {body_js}, () => {{ __zeng_render(); }})");
                    }
                    let obj_js = self.emit_js_expr_inner(object);
                    let arg_s: Vec<String> = args
                        .iter()
                        .map(|a| self.emit_js_expr_inner(&a.value))
                        .collect();
                    match name.as_str() {
                        "add" => return format!("{obj_js}.push({})", arg_s.join(", ")),
                        "clear" if args.is_empty() => {
                            return format!(
                                "(Array.isArray({obj_js}) ? ({obj_js}.length = 0) : Object.keys({obj_js}).forEach((_k) => delete {obj_js}[_k]))"
                            );
                        }
                        "length" if args.is_empty() => {
                            return format!(
                                "(Array.isArray({obj_js}) || typeof {obj_js} === 'string' ? {obj_js}.length : Object.keys({obj_js}).length)"
                            );
                        }
                        "upper" if args.is_empty() => return format!("{obj_js}.toUpperCase()"),
                        "lower" if args.is_empty() => return format!("{obj_js}.toLowerCase()"),
                        "contains" => return format!("{obj_js}.includes({})", arg_s.join(", ")),
                        "has" if arg_s.len() == 1 => {
                            return format!("Object.prototype.hasOwnProperty.call({obj_js}, {})", arg_s[0]);
                        }
                        "remove" if arg_s.len() == 1 => {
                            return format!("delete {obj_js}[{}]", arg_s[0]);
                        }
                        "keys" if args.is_empty() => return format!("Object.keys({obj_js})"),
                        "values" if args.is_empty() => return format!("Object.values({obj_js})"),
                        "sort" if args.is_empty() => {
                            return format!("{obj_js}.sort((a, b) => (typeof a === 'number' && typeof b === 'number') ? a - b : String(a).localeCompare(String(b)))");
                        }
                        _ => {}
                    }
                    return format!("{obj_js}.{name}({})", arg_s.join(", "));
                }
                let arg_s: Vec<String> = args
                    .iter()
                    .map(|a| self.emit_js_expr_inner(&a.value))
                    .collect();
                format!("{}({})", self.emit_js_expr_inner(callee), arg_s.join(", "))
            }
            Expr::Index { object, index } => {
                format!(
                    "{}[{}]",
                    self.emit_js_expr_inner(object),
                    self.emit_js_expr_inner(index)
                )
            }
            Expr::Ternary {
                cond,
                then_expr,
                else_expr,
            } => {
                format!(
                    "({} ? {} : {})",
                    self.emit_js_expr_inner(cond),
                    self.emit_js_expr_inner(then_expr),
                    self.emit_js_expr_inner(else_expr)
                )
            }
        }
    }

    fn emit_js_assign_op(op: AssignOp) -> &'static str {
        match op {
            AssignOp::Assign => "=",
            AssignOp::AddAssign => "+=",
            AssignOp::SubAssign => "-=",
            AssignOp::MulAssign => "*=",
            AssignOp::DivAssign => "/=",
            AssignOp::ModAssign => "%=",
        }
    }

    fn emit_js_stmt(&mut self, stmt: &Stmt) -> String {
        match stmt {
            Stmt::VarDecl {
                is_const,
                name,
                init,
                ..
            } => {
                let kw = if *is_const { "const" } else { "let" };
                let val = init
                    .as_ref()
                    .map(|e| self.emit_js_expr(e))
                    .unwrap_or_else(|| "undefined".to_string());
                format!("{kw} {name} = {val};")
            }
            Stmt::Computed { name, .. } => format!("let {name} = undefined;"),
            Stmt::Assign {
                name, op, value, ..
            } => {
                let op_s = Self::emit_js_assign_op(*op);
                format!("{name} {op_s} {};", self.emit_js_expr(value))
            }
            Stmt::IndexAssign {
                name, index, value, ..
            } => {
                format!(
                    "{name}[{}] = {};",
                    self.emit_js_expr(index),
                    self.emit_js_expr(value)
                )
            }
            Stmt::FieldAssign {
                object,
                field,
                op,
                value,
                ..
            } => {
                let op_s = Self::emit_js_assign_op(*op);
                format!("{object}.{field} {op_s} {};", self.emit_js_expr(value))
            }
            Stmt::ListDecl { name, init, .. } => {
                let vals: Vec<String> = init.iter().map(|e| self.emit_js_expr(e)).collect();
                format!("let {name} = [{}];", vals.join(", "))
            }
            Stmt::MapDecl { name, init, .. } => {
                let pairs: Vec<String> = init
                    .iter()
                    .map(|(k, v)| format!("[{}]: {}", self.emit_js_expr(k), self.emit_js_expr(v)))
                    .collect();
                format!("let {name} = {{ {} }};", pairs.join(", "))
            }
            Stmt::FuncDecl {
                name, params, body, ..
            } => {
                let pnames: Vec<String> = params
                    .iter()
                    .map(|(n, _, d)| match d {
                        Some(de) => format!("{n} = {}", self.emit_js_expr(de)),
                        None => n.clone(),
                    })
                    .collect();
                let b: Vec<String> = body
                    .iter()
                    .map(|s| self.emit_js_stmt(s))
                    .filter(|s| !s.is_empty())
                    .collect();
                format!("function {name}({}) {{ {} }}", pnames.join(", "), b.join(" "))
            }
            Stmt::TryCatch {
                try_body,
                catch_var,
                catch_body,
                finally_body,
                ..
            } => {
                let tb: Vec<String> = try_body
                    .iter()
                    .map(|s| self.emit_js_stmt(s))
                    .filter(|s| !s.is_empty())
                    .collect();
                let mut s = format!("try {{ {} }}", tb.join(" "));
                if !catch_body.is_empty() || catch_var.is_some() {
                    let cb: Vec<String> = catch_body
                        .iter()
                        .map(|x| self.emit_js_stmt(x))
                        .filter(|x| !x.is_empty())
                        .collect();
                    let cv = catch_var.as_deref().unwrap_or("_err");
                    let _ = write!(s, " catch ({cv}) {{ {} }}", cb.join(" "));
                }
                if !finally_body.is_empty() {
                    let fb: Vec<String> = finally_body
                        .iter()
                        .map(|x| self.emit_js_stmt(x))
                        .filter(|x| !x.is_empty())
                        .collect();
                    let _ = write!(s, " finally {{ {} }}", fb.join(" "));
                }
                s
            }
            Stmt::Throw { value, .. } => format!("throw {};", self.emit_js_expr(value)),
            Stmt::Return(expr_opt, _) => match expr_opt {
                Some(e) => format!("return {};", self.emit_js_expr(e)),
                None => "return;".to_string(),
            },
            Stmt::Break(_) => "break;".to_string(),
            Stmt::Continue(_) => "continue;".to_string(),
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let cond_js = self.emit_js_expr(cond);
                let t: Vec<String> = then_body
                    .iter()
                    .map(|s| self.emit_js_stmt(s))
                    .filter(|s| !s.is_empty())
                    .collect();
                if else_body.is_empty() {
                    format!("if ({cond_js}) {{ {} }}", t.join(" "))
                } else {
                    let e: Vec<String> = else_body
                        .iter()
                        .map(|s| self.emit_js_stmt(s))
                        .filter(|s| !s.is_empty())
                        .collect();
                    format!("if ({cond_js}) {{ {} }} else {{ {} }}", t.join(" "), e.join(" "))
                }
            }
            Stmt::Match { subject, arms, .. } => {
                let subj = self.emit_js_expr(subject);
                let mut out = String::new();
                for (i, arm) in arms.iter().enumerate() {
                    let body: Vec<String> = arm
                        .body
                        .iter()
                        .map(|s| self.emit_js_stmt(s))
                        .filter(|s| !s.is_empty())
                        .collect();
                    match &arm.pattern {
                        crate::ast::MatchPattern::Expr(pat) => {
                            let pjs = self.emit_js_expr(pat);
                            let kw = if i == 0 { "if" } else { "else if" };
                            let _ = write!(out, "{kw} (({subj}) === ({pjs})) {{ {} }} ", body.join(" "));
                        }
                        crate::ast::MatchPattern::Wildcard => {
                            let _ = write!(out, "else {{ {} }} ", body.join(" "));
                        }
                        crate::ast::MatchPattern::Variant { variant, bindings, .. } => {
                            let kw = if i == 0 { "if" } else { "else if" };
                            let bind_js: String = bindings
                                .iter()
                                .enumerate()
                                .map(|(bi, bn)| format!("const {bn} = ({subj})._fields[{bi}];"))
                                .collect::<Vec<_>>()
                                .join(" ");
                            let _ = write!(out, "{kw} (({subj}) && ({subj})._tag === \"{variant}\") {{ {bind_js} {} }} ", body.join(" "));
                        }
                    }
                }
                out
            }
            Stmt::ForIn {
                var, iter, body, ..
            } => {
                let it = self.emit_js_expr(iter);
                let b: Vec<String> = body
                    .iter()
                    .map(|s| self.emit_js_stmt(s))
                    .filter(|s| !s.is_empty())
                    .collect();
                format!("for (const {var} of {it}) {{ {} }}", b.join(" "))
            }
            Stmt::ForRange {
                var,
                start,
                end,
                step,
                body,
                ..
            } => {
                let is_neg = matches!(step, Expr::Unary { op: UnaryOp::Neg, .. })
                    || matches!(step, Expr::Number(v, _) if *v < 0.0);
                let cmp = if is_neg { ">=" } else { "<=" };
                let s = self.emit_js_expr(start);
                let e = self.emit_js_expr(end);
                let st = self.emit_js_expr(step);
                let b: Vec<String> = body
                    .iter()
                    .map(|x| self.emit_js_stmt(x))
                    .filter(|x| !x.is_empty())
                    .collect();
                format!("for (let {var} = {s}; {var} {cmp} {e}; {var} += {st}) {{ {} }}", b.join(" "))
            }
            Stmt::While { cond, body, .. } => {
                let c = self.emit_js_expr(cond);
                let b: Vec<String> = body
                    .iter()
                    .map(|x| self.emit_js_stmt(x))
                    .filter(|x| !x.is_empty())
                    .collect();
                format!("while ({c}) {{ {} }}", b.join(" "))
            }
            Stmt::Loop { body, .. } => {
                let b: Vec<String> = body
                    .iter()
                    .map(|x| self.emit_js_stmt(x))
                    .filter(|x| !x.is_empty())
                    .collect();
                format!("while (true) {{ {} }}", b.join(" "))
            }
            Stmt::ChainIndexAssign { target, index, value, .. } => {
                let t = self.emit_js_expr(target);
                let i = self.emit_js_expr(index);
                let v = self.emit_js_expr(value);
                format!("{t}[{i}] = {v};")
            }
            Stmt::ChainFieldAssign { target, field, op, value, .. } => {
                let t = self.emit_js_expr(target);
                let op_s = Self::emit_js_assign_op(*op);
                let v = self.emit_js_expr(value);
                format!("{t}.{field} {op_s} {v};")
            }
            Stmt::EnumDecl { .. } => String::new(),
            Stmt::Expr(expr, _) => format!("{};", self.emit_js_expr(expr)),
            Stmt::TypeDecl { .. }
            | Stmt::ComponentDecl { .. }
            | Stmt::Watch { .. }
            | Stmt::OnMount { .. }
            | Stmt::WsDecl { .. } => String::new(),
            _ => String::new(),
        }
    }

    fn interp_segment_js(&mut self, raw_expr: &str) -> String {
        let fake = format!("<!DOCTYPE app.windows>\nvar _ = {raw_expr}\n");
        if let Ok(tokens) = crate::lexer::tokenize(&fake) {
            if let Ok(prog) = crate::parser::parse(&tokens) {
                if let Some(Stmt::VarDecl {
                    init: Some(expr), ..
                }) = prog.stmts.first()
                {
                    return self.emit_js_expr(expr);
                }
            }
        }
        raw_expr.to_string()
    }

    fn emit_template_js_expr(&mut self, text: &str) -> String {
        let parts = split_template(text);
        if parts.is_empty() {
            return "\"\"".to_string();
        }
        let mut js_parts = Vec::new();
        for (is_expr, seg) in parts {
            if is_expr {
                let e = self.interp_segment_js(&seg);
                js_parts.push(format!("String({e})"));
            } else {
                js_parts.push(emit_js_str(&seg));
            }
        }
        js_parts.join(" + ")
    }

    fn render_text(&mut self, text: &str, mode: &str) -> String {
        if !text.contains('{') {
            return escape_html(text);
        }
        if mode == "text" {
            return String::new();
        }
        let mut out = String::new();
        for (is_expr, seg) in split_template(text) {
            if is_expr {
                let js_expr = self.interp_segment_js(&seg);
                let idx = self.bindings.len();
                self.bindings.push((js_expr, "span".to_string()));
                let _ = write!(out, "<span data-zg-bind=\"{idx}\"></span>");
            } else {
                out.push_str(&escape_html(&seg));
            }
        }
        out
    }

    fn expand_slot_children(nodes: &[WebNode], slot_content: &[WebNode]) -> Vec<WebNode> {
        let mut out = Vec::new();
        for n in nodes {
            match n {
                WebNode::Slot(_) => out.extend(slot_content.iter().cloned()),
                WebNode::Element {
                    tag,
                    classes,
                    attrs,
                    text,
                    children,
                    span,
                } => out.push(WebNode::Element {
                    tag: tag.clone(),
                    classes: classes.clone(),
                    attrs: attrs.clone(),
                    text: text.clone(),
                    children: Self::expand_slot_children(children, slot_content),
                    span: *span,
                }),
                WebNode::If {
                    cond,
                    then_nodes,
                    else_nodes,
                    span,
                } => out.push(WebNode::If {
                    cond: cond.clone(),
                    then_nodes: Self::expand_slot_children(then_nodes, slot_content),
                    else_nodes: Self::expand_slot_children(else_nodes, slot_content),
                    span: *span,
                }),
                WebNode::ForIn {
                    var,
                    index_var,
                    iter,
                    body,
                    span,
                } => out.push(WebNode::ForIn {
                    var: var.clone(),
                    index_var: index_var.clone(),
                    iter: iter.clone(),
                    body: Self::expand_slot_children(body, slot_content),
                    span: *span,
                }),
                WebNode::ForRange {
                    var,
                    start,
                    end,
                    step,
                    body,
                    span,
                } => out.push(WebNode::ForRange {
                    var: var.clone(),
                    start: start.clone(),
                    end: end.clone(),
                    step: step.clone(),
                    body: Self::expand_slot_children(body, slot_content),
                    span: *span,
                }),
                WebNode::Match {
                    subject,
                    arms,
                    span,
                } => out.push(WebNode::Match {
                    subject: subject.clone(),
                    arms: arms
                        .iter()
                        .map(|(p, b)| (p.clone(), Self::expand_slot_children(b, slot_content)))
                        .collect(),
                    span: *span,
                }),
                other => out.push(other.clone()),
            }
        }
        out
    }

    fn emit_chart_cfg_js(&mut self, attrs: &[(String, Expr)]) -> String {
        self.features.chart = true;
        self.features.stat = true;
        let mut parts = Vec::new();
        for (k, v) in attrs {
            let vjs = self.emit_js_expr(v);
            parts.push(format!("{}: {vjs}", emit_js_str(k)));
        }
        format!("{{ {} }}", parts.join(", "))
    }

    fn emit_dom_builder_js(
        &mut self,
        parent_var: &str,
        node: &WebNode,
        out: &mut String,
        in_svg: bool,
    ) {
        match node {
            WebNode::ComponentCall {
                name,
                props,
                events,
                children,
                ..
            } => {
                if let Some(def) = self.components.get(name).cloned() {
                    let mut pmap = HashMap::new();
                    for (pname, default) in &def.params {
                        if let Some((_, val)) = props.iter().find(|(k, _)| k == pname) {
                            pmap.insert(pname.clone(), self.substitute_expr(val));
                        } else if let Some(d) = default {
                            pmap.insert(pname.clone(), d.clone());
                        }
                    }
                    let mut emap = HashMap::new();
                    for (ek, eb) in events {
                        emap.insert(ek.clone(), eb.clone());
                    }
                    let body = Self::expand_slot_children(&def.body, children);
                    self.prop_subst.push(pmap);
                    self.event_subst.push(emap);
                    for cn in &body {
                        self.emit_dom_builder_js(parent_var, cn, out, in_svg);
                    }
                    self.prop_subst.pop();
                    self.event_subst.pop();
                }
            }
            WebNode::Chart { attrs, .. } => {
                let id = self.dom_counter;
                self.dom_counter += 1;
                let v = format!("_n{id}");
                let cfg = self.emit_chart_cfg_js(attrs);
                let _ = write!(
                    out,
                    "const {v} = document.createElement('div'); {v}.className = 'zg-chart'; __zg_chart({v}, {cfg}); {parent_var}.appendChild({v}); "
                );
            }
            WebNode::Element {
                tag,
                classes,
                attrs,
                text,
                children,
                ..
            } => {
                // SPA link(to = "...") bypasses HTML void <link>
                let link_to = if tag == "link" {
                    attrs.iter().find_map(|a| match a {
                        WebAttr::KeyValue { key, value } if key == "to" => Some(value.clone()),
                        _ => None,
                    })
                } else {
                    None
                };
                let effective_tag = if link_to.is_some() { "a" } else { tag.as_str() };
                let now_svg = in_svg || is_svg_tag(effective_tag);
                let id = self.dom_counter;
                self.dom_counter += 1;
                let v = format!("_n{id}");
                if now_svg {
                    let _ = write!(
                        out,
                        "const {v} = document.createElementNS('http://www.w3.org/2000/svg', {}); ",
                        emit_js_str(effective_tag)
                    );
                } else {
                    let _ = write!(
                        out,
                        "const {v} = document.createElement({}); ",
                        emit_js_str(effective_tag)
                    );
                }
                let mut base_cls = classes.join(" ");
                if let Some(ref to_path) = link_to {
                    self.features.nav = true;
                    let _ = write!(
                        out,
                        "{v}.setAttribute('href', '#' + {}); if (nav.path === {}) {{ {v}.setAttribute('aria-current', 'page'); {v}.classList.add('active'); }} ",
                        emit_js_str(to_path),
                        emit_js_str(to_path)
                    );
                }
                if !base_cls.is_empty() {
                    if now_svg {
                        let _ = write!(out, "{v}.setAttribute('class', {}); ", emit_js_str(&base_cls));
                    } else {
                        let _ = write!(out, "{v}.className = {}; ", emit_js_str(&base_cls));
                    }
                }
                let kind = input_kind_from_attrs(effective_tag, attrs);
                for attr in attrs {
                    match attr {
                        WebAttr::KeyValue { key, value } => {
                            if link_to.is_some() && key == "to" {
                                continue;
                            }
                            let ak = if now_svg { svg_attr_name(key) } else { key.clone() };
                            let av = if effective_tag == "input" && key == "type" && (value == "num" || value == "int") {
                                "number"
                            } else {
                                value.as_str()
                            };
                            let _ = write!(
                                out,
                                "{v}.setAttribute({}, {}); ",
                                emit_js_str(&ak),
                                emit_js_str(av)
                            );
                        }
                        WebAttr::ExprAttr { key, expr } => {
                            let ak = if now_svg { svg_attr_name(key) } else { key.clone() };
                            let ejs = self.emit_js_expr(expr);
                            let _ = write!(out, "{v}.setAttribute({}, String({ejs})); ", emit_js_str(&ak));
                        }
                        WebAttr::DynamicAttr { key, expr } => {
                            let ejs = self.emit_js_expr(expr);
                            if key == "class" {
                                let _ = write!(
                                    out,
                                    "__zg_apply_class({v}, {}, {ejs}); ",
                                    emit_js_str(&base_cls)
                                );
                                base_cls.clear();
                            } else if key == "style" {
                                let _ = write!(out, "__zg_apply_style({v}, {ejs}); ");
                            } else {
                                let ak = if now_svg { svg_attr_name(key) } else { key.clone() };
                                let _ = write!(
                                    out,
                                    "__zg_apply_attr({v}, {}, {ejs}, {}); ",
                                    emit_js_str(&ak),
                                    if is_bool_dom_attr(&ak) { "true" } else { "false" }
                                );
                            }
                        }
                        WebAttr::BoolAttr(key) => {
                            let _ = write!(out, "{v}.setAttribute({}, ''); ", emit_js_str(key));
                        }
                        WebAttr::Bind(var_name) => {
                            match kind {
                                "checkbox" => {
                                    let _ = write!(
                                        out,
                                        "{v}.checked = Boolean({var_name}); {v}.addEventListener('change', () => {{ {var_name} = Boolean({v}.checked); __zeng_render(); }}); "
                                    );
                                }
                                "radio" => {
                                    let _ = write!(
                                        out,
                                        "{v}.checked = (String({var_name}) === {v}.value); {v}.addEventListener('change', () => {{ if ({v}.checked) {{ {var_name} = {v}.value; __zeng_render(); }} }}); "
                                    );
                                }
                                "number" => {
                                    let _ = write!(
                                        out,
                                        "{v}.value = String({var_name}); {v}.addEventListener('input', () => {{ {var_name} = Number({v}.value); __zeng_render(); }}); "
                                    );
                                }
                                "select" => {
                                    let _ = write!(
                                        out,
                                        "{v}.addEventListener('change', () => {{ {var_name} = {v}.value; __zeng_render(); }}); "
                                    );
                                }
                                _ => {
                                    let _ = write!(
                                        out,
                                        "{v}.value = String({var_name}); {v}.addEventListener('input', () => {{ {var_name} = {v}.value; __zeng_render(); }}); "
                                    );
                                }
                            }
                        }
                        WebAttr::OnClickHref(url) => {
                            let _ = write!(
                                out,
                                "{v}.addEventListener('click', () => {{ location.href = {}; }}); ",
                                emit_js_str(url)
                            );
                        }
                        WebAttr::OnClickStmts(stmts) => {
                            let js_parts: Vec<String> = stmts
                                .iter()
                                .map(|s| self.emit_js_stmt(s))
                                .filter(|s| !s.is_empty())
                                .collect();
                            let _ = write!(
                                out,
                                "{v}.addEventListener('click', () => {{ {} __zeng_render(); }}); ",
                                js_parts.join(" ")
                            );
                        }
                        WebAttr::EventStmts { event, stmts } => {
                            let ev_name = event.strip_prefix("on").unwrap_or(event);
                            let prevent = if event == "onsubmit" {
                                "event.preventDefault(); "
                            } else {
                                ""
                            };
                            let js_parts: Vec<String> = stmts
                                .iter()
                                .map(|s| self.emit_js_stmt(s))
                                .filter(|s| !s.is_empty())
                                .collect();
                            let _ = write!(
                                out,
                                "{v}.addEventListener({}, (event) => {{ {prevent}{} __zeng_render(); }}); ",
                                emit_js_str(ev_name),
                                js_parts.join(" ")
                            );
                        }
                    }
                }
                if let Some(t) = text {
                    let tjs = self.emit_template_js_expr(t);
                    if children.is_empty() {
                        let _ = write!(out, "{v}.textContent = {tjs}; ");
                    } else {
                        let _ = write!(out, "{v}.appendChild(document.createTextNode({tjs})); ");
                    }
                }
                for child in children {
                    self.emit_dom_builder_js(&v, child, out, now_svg);
                }
                if kind == "select" {
                    if let Some(WebAttr::Bind(var_name)) =
                        attrs.iter().find(|a| matches!(a, WebAttr::Bind(_)))
                    {
                        let _ = write!(out, "{v}.value = String({var_name}); ");
                    }
                }
                let _ = write!(out, "{parent_var}.appendChild({v}); ");
            }
            WebNode::If {
                cond,
                then_nodes,
                else_nodes,
                ..
            } => {
                let cjs = self.emit_js_expr(cond);
                let _ = write!(out, "if ({cjs}) {{ ");
                for n in then_nodes {
                    self.emit_dom_builder_js(parent_var, n, out, in_svg);
                }
                if !else_nodes.is_empty() {
                    let _ = write!(out, "}} else {{ ");
                    for n in else_nodes {
                        self.emit_dom_builder_js(parent_var, n, out, in_svg);
                    }
                }
                let _ = write!(out, "}} ");
            }
            WebNode::Match { subject, arms, .. } => {
                let subj = self.emit_js_expr(subject);
                for (i, (pat, body)) in arms.iter().enumerate() {
                    if let Some(p) = pat {
                        let pjs = self.emit_js_expr(p);
                        let kw = if i == 0 { "if" } else { "else if" };
                        let _ = write!(out, "{kw} (({subj}) === ({pjs})) {{ ");
                    } else {
                        let _ = write!(out, "else {{ ");
                    }
                    for n in body {
                        self.emit_dom_builder_js(parent_var, n, out, in_svg);
                    }
                    let _ = write!(out, "}} ");
                }
            }
            WebNode::ForIn {
                var,
                index_var,
                iter,
                body,
                ..
            } => {
                let it = self.emit_js_expr(iter);
                if let Some(idx_v) = index_var {
                    let _ = write!(out, "({it}).forEach(({var}, {idx_v}) => {{ ");
                    for n in body {
                        self.emit_dom_builder_js(parent_var, n, out, in_svg);
                    }
                    let _ = write!(out, "}}); ");
                } else {
                    let _ = write!(out, "for (const {var} of {it}) {{ ");
                    for n in body {
                        self.emit_dom_builder_js(parent_var, n, out, in_svg);
                    }
                    let _ = write!(out, "}} ");
                }
            }
            WebNode::ForRange {
                var,
                start,
                end,
                step,
                body,
                ..
            } => {
                let is_neg = matches!(step, Expr::Unary { op: UnaryOp::Neg, .. })
                    || matches!(step, Expr::Number(v, _) if *v < 0.0);
                let cmp = if is_neg { ">=" } else { "<=" };
                let s = self.emit_js_expr(start);
                let e = self.emit_js_expr(end);
                let st = self.emit_js_expr(step);
                let _ = write!(out, "for (let {var} = {s}; {var} {cmp} {e}; {var} += {st}) {{ ");
                for n in body {
                    self.emit_dom_builder_js(parent_var, n, out, in_svg);
                }
                let _ = write!(out, "}} ");
            }
            WebNode::Router { routes, .. } => {
                self.features.nav = true;
                let mut has_wildcard = false;
                for (i, (path, body)) in routes.iter().enumerate() {
                    if path == "*" {
                        has_wildcard = true;
                        continue;
                    }
                    let kw = if i == 0 { "if" } else { "else if" };
                    let _ = write!(out, "{kw} (nav.path === {}) {{ ", emit_js_str(path));
                    for n in body {
                        self.emit_dom_builder_js(parent_var, n, out, in_svg);
                    }
                    let _ = write!(out, "}} ");
                }
                if has_wildcard {
                    if let Some((_, body)) = routes.iter().find(|(p, _)| p == "*") {
                        let _ = write!(out, "else {{ ");
                        for n in body {
                            self.emit_dom_builder_js(parent_var, n, out, in_svg);
                        }
                        let _ = write!(out, "}} ");
                    }
                }
            }
            WebNode::RawHtml(html, _) => {
                let _ = write!(
                    out,
                    "const _rh = document.createElement('template'); _rh.innerHTML = {}; {parent_var}.appendChild(_rh.content); ",
                    emit_js_str(html)
                );
            }
            _ => {}
        }
    }

    fn emit_slot_anchor(&mut self, out: &mut String, node: &WebNode, pad: &str) {
        let idx = self.slots.len();
        let mut js = String::new();
        self.emit_dom_builder_js("_frag", node, &mut js, false);
        self.slots.push(js);
        let _ = writeln!(out, "{pad}<template data-zg-slot=\"{idx}\"></template>");
    }

    fn emit_node(&mut self, out: &mut String, node: &WebNode, indent: usize) {
        let pad = "  ".repeat(indent);
        match node {
            WebNode::ComponentCall {
                name,
                props,
                events,
                children,
                ..
            } => {
                if let Some(def) = self.components.get(name).cloned() {
                    let mut pmap = HashMap::new();
                    for (pname, default) in &def.params {
                        if let Some((_, val)) = props.iter().find(|(k, _)| k == pname) {
                            pmap.insert(pname.clone(), self.substitute_expr(val));
                        } else if let Some(d) = default {
                            pmap.insert(pname.clone(), d.clone());
                        }
                    }
                    let mut emap = HashMap::new();
                    for (ek, eb) in events {
                        emap.insert(ek.clone(), eb.clone());
                    }
                    let body = Self::expand_slot_children(&def.body, children);
                    self.prop_subst.push(pmap);
                    self.event_subst.push(emap);
                    for cn in &body {
                        self.emit_node(out, cn, indent);
                    }
                    self.prop_subst.pop();
                    self.event_subst.pop();
                } else {
                    let _ = writeln!(out, "{pad}<!-- unknown component: {name} -->");
                }
            }
            WebNode::Chart { attrs, .. } => {
                let idx = self.slots.len();
                let cfg = self.emit_chart_cfg_js(attrs);
                self.slots.push(format!(
                    "const _c = document.createElement('div'); _c.className = 'zg-chart'; __zg_chart(_c, {cfg}); _frag.appendChild(_c);"
                ));
                let _ = writeln!(out, "{pad}<template data-zg-slot=\"{idx}\"></template>");
            }
            WebNode::If { .. }
            | WebNode::Match { .. }
            | WebNode::ForIn { .. }
            | WebNode::ForRange { .. }
            | WebNode::Router { .. } => {
                self.emit_slot_anchor(out, node, &pad);
            }
            WebNode::ScriptRaw(code, _) => {
                let _ = writeln!(out, "{pad}<script>");
                for line in code.lines() {
                    if !line.trim().is_empty() {
                        let _ = writeln!(out, "{pad}  {}", line.trim());
                    }
                }
                let _ = writeln!(out, "{pad}</script>");
            }
            WebNode::ScriptAttrRaw { attrs, code, .. } => {
                let _ = writeln!(out, "{pad}<script {attrs}>");
                for line in code.lines() {
                    if !line.trim().is_empty() {
                        let _ = writeln!(out, "{pad}  {}", line.trim());
                    }
                }
                let _ = writeln!(out, "{pad}</script>");
            }
            WebNode::ScriptPath(path, _) => {
                let _ = writeln!(out, "{pad}<script src=\"{}\"></script>", escape_html(path));
            }
            WebNode::StyleRaw(css, _) => {
                let _ = writeln!(out, "{pad}<style>");
                for line in css.lines() {
                    if !line.trim().is_empty() {
                        let _ = writeln!(out, "{pad}  {}", line.trim());
                    }
                }
                let _ = writeln!(out, "{pad}</style>");
            }
            WebNode::RawHtml(html, _) => {
                let _ = writeln!(out, "{pad}{html}");
            }
            WebNode::Include(rel_path, _) => {
                if let Some(base) = self.base_dir.clone() {
                    let full = base.join(rel_path);
                    if let Ok(raw_src) = std::fs::read_to_string(&full) {
                        let wrapped = if raw_src.trim_start().starts_with("<!DOCTYPE") {
                            raw_src
                        } else {
                            format!("<!DOCTYPE web>\n{raw_src}")
                        };
                        if let Ok(tokens) = crate::lexer::tokenize(&wrapped) {
                            if let Ok(partial) = crate::parser::parse(&tokens) {
                                let prev_base = self.base_dir.clone();
                                self.base_dir = full.parent().map(|p| p.to_path_buf());
                                for pn in &partial.web_nodes {
                                    self.emit_node(out, pn, indent);
                                }
                                self.base_dir = prev_base;
                            }
                        }
                    }
                }
            }
            WebNode::Slot(_) => {}
            WebNode::Element {
                tag,
                classes,
                attrs,
                text,
                children,
                ..
            } => {
                // SPA link(to = "...") bypasses HTML void <link>
                let link_to = if tag == "link" {
                    attrs.iter().find_map(|a| match a {
                        WebAttr::KeyValue { key, value } if key == "to" => Some(value.clone()),
                        _ => None,
                    })
                } else {
                    None
                };
                let effective_tag = if link_to.is_some() { "a" } else { tag.as_str() };
                let base_cls = classes.join(" ");
                let _ = write!(out, "{pad}<{effective_tag}");
                if let Some(ref to_path) = link_to {
                    self.features.nav = true;
                    let lid = format!("lnk{}", self.link_active.len());
                    self.link_active.push((lid.clone(), to_path.clone()));
                    let _ = write!(
                        out,
                        " href=\"#{}\" data-zg-link=\"{lid}\"",
                        escape_html(to_path)
                    );
                }
                if !base_cls.is_empty() {
                    let _ = write!(out, " class=\"{}\"", escape_html(&base_cls));
                }
                let kind = input_kind_from_attrs(effective_tag, attrs);
                for attr in attrs {
                    match attr {
                        WebAttr::KeyValue { key, value } => {
                            if link_to.is_some() && key == "to" {
                                continue;
                            }
                            let av = if effective_tag == "input" && key == "type" && (value == "num" || value == "int") {
                                "number"
                            } else {
                                value.as_str()
                            };
                            let _ = write!(out, " {key}=\"{}\"", escape_html(av));
                        }
                        WebAttr::ExprAttr { key, expr } => {
                            let id = self.dyn_attrs.len().to_string();
                            let ejs = self.emit_js_expr(expr);
                            self.dyn_attrs
                                .push((id.clone(), key.clone(), ejs, base_cls.clone()));
                            let _ = write!(out, " data-zg-d{id}=\"\"");
                        }
                        WebAttr::DynamicAttr { key, expr } => {
                            let id = self.dyn_attrs.len().to_string();
                            let ejs = self.emit_js_expr(expr);
                            self.dyn_attrs
                                .push((id.clone(), key.clone(), ejs, base_cls.clone()));
                            let _ = write!(out, " data-zg-d{id}=\"\"");
                        }
                        WebAttr::BoolAttr(key) => {
                            let _ = write!(out, " {key}");
                        }
                        WebAttr::Bind(var_name) => {
                            if !self
                                .models
                                .iter()
                                .any(|(n, k)| n == var_name && k == kind)
                            {
                                self.models.push((var_name.clone(), kind.to_string()));
                            }
                            let handler = match kind {
                                "checkbox" => format!(
                                    "onchange=\"{var_name} = Boolean(this.checked); __zeng_render();\""
                                ),
                                "radio" => format!(
                                    "onchange=\"if (this.checked) {{ {var_name} = this.value; __zeng_render(); }}\""
                                ),
                                "number" => format!(
                                    "oninput=\"{var_name} = Number(this.value); __zeng_render();\""
                                ),
                                "select" => format!(
                                    "onchange=\"{var_name} = this.value; __zeng_render();\""
                                ),
                                _ => format!(
                                    "oninput=\"{var_name} = this.value; __zeng_render();\""
                                ),
                            };
                            let _ = write!(
                                out,
                                " data-zg-model=\"{}\" {handler}",
                                escape_html(var_name)
                            );
                        }
                        WebAttr::OnClickHref(url) => {
                            let _ = write!(
                                out,
                                " onclick=\"location.href='{}'\"",
                                escape_attr_single(url)
                            );
                        }
                        WebAttr::OnClickStmts(stmts) => {
                            let mut js_parts: Vec<String> = stmts
                                .iter()
                                .map(|s| self.emit_js_stmt(s))
                                .filter(|s| !s.is_empty())
                                .collect();
                            js_parts.push("__zeng_render();".to_string());
                            let _ = write!(out, " onclick=\"{}\"", escape_html(&js_parts.join(" ")));
                        }
                        WebAttr::EventStmts { event, stmts } => {
                            let mut js_parts = Vec::new();
                            if event == "onsubmit" {
                                js_parts.push("event.preventDefault();".to_string());
                            }
                            js_parts.extend(
                                stmts
                                    .iter()
                                    .map(|s| self.emit_js_stmt(s))
                                    .filter(|s| !s.is_empty()),
                            );
                            js_parts.push("__zeng_render();".to_string());
                            let _ = write!(out, " {event}=\"{}\"", escape_html(&js_parts.join(" ")));
                        }
                    }
                }
                if is_raw_text_tag(effective_tag) && text.as_ref().is_some_and(|t| t.contains('{'))
                {
                    let tjs = self.emit_template_js_expr(text.as_deref().unwrap_or(""));
                    let idx = self.bindings.len();
                    let mode = if effective_tag == "textarea" {
                        "value"
                    } else {
                        "text"
                    };
                    self.bindings.push((tjs, mode.to_string()));
                    let _ = write!(out, " data-zg-bind=\"{idx}\"></{effective_tag}>");
                    let _ = writeln!(out);
                    return;
                }
                let _ = write!(out, ">");
                if link_to.is_none() && is_void_tag(effective_tag) && children.is_empty() {
                    let _ = writeln!(out);
                } else if children.is_empty() {
                    if let Some(t) = text {
                        let _ = write!(out, "{}", self.render_text(t, "span"));
                    }
                    let _ = writeln!(out, "</{effective_tag}>");
                } else {
                    let _ = writeln!(out);
                    if let Some(t) = text {
                        let _ = writeln!(out, "{pad}  {}", self.render_text(t, "span"));
                    }
                    for child in children {
                        self.emit_node(out, child, indent + 1);
                    }
                    let _ = writeln!(out, "{pad}</{effective_tag}>");
                }
            }
        }
    }

    fn emit_inline_runtimes(&self, out: &mut String) {
        // Helpers always emitted cleanly if needed
        let _ = writeln!(
            out,
            "    function __zg_apply_class(el, base, val) {{ const list = base ? base.split(/\\s+/).filter(Boolean) : []; if (typeof val === 'string') {{ list.push(...val.split(/\\s+/).filter(Boolean)); }} else if (val && typeof val === 'object') {{ for (const [k, v] of Object.entries(val)) if (v) list.push(k); }} if (el instanceof SVGElement) el.setAttribute('class', list.join(' ')); else el.className = list.join(' '); }}"
        );
        let _ = writeln!(
            out,
            "    function __zg_apply_style(el, val) {{ if (typeof val === 'string') el.setAttribute('style', val); else if (val && typeof val === 'object') {{ for (const [k, v] of Object.entries(val)) el.style.setProperty(k, String(v)); }} }}"
        );
        let _ = writeln!(
            out,
            "    function __zg_apply_attr(el, k, val, isBool) {{ if (isBool) {{ if (val) el.setAttribute(k, ''); else el.removeAttribute(k); }} else if (val === null || val === undefined || val === false) {{ el.removeAttribute(k); }} else {{ el.setAttribute(k, String(val)); }} }}"
        );
        let _ = writeln!(
            out,
            "    function __zg_mount(idx, fn) {{ const anchor = document.querySelector('template[data-zg-slot=\"' + idx + '\"]'); if (!anchor) return; if (anchor.__zgNodes) {{ for (const n of anchor.__zgNodes) n.remove(); }} const frag = document.createDocumentFragment(); fn(frag); const nodes = Array.from(frag.childNodes); anchor.__zgNodes = nodes; anchor.after(frag); }}"
        );

        if self.features.fact || self.features.math || self.features.stat || self.features.chart {
            let _ = writeln!(
                out,
                "    function __zeng_fact(n) {{ if (n < 0) return NaN; if (n <= 1) return 1; let r = 1; for (let i = 2; i <= Math.floor(n); i++) r *= i; return r; }}"
            );
        }

        if self.features.math {
            let _ = writeln!(
                out,
                "    const math = {{ PI: Math.PI, E: Math.E, TAU: Math.PI * 2, abs: Math.abs, sqrt: Math.sqrt, pow: Math.pow, floor: Math.floor, ceil: Math.ceil, round: Math.round, min: Math.min, max: Math.max, clamp: (x, lo, hi) => Math.max(lo, Math.min(hi, x)), lerp: (a, b, t) => a + (b - a) * t, sin: Math.sin, cos: Math.cos, tan: Math.tan, asin: Math.asin, acos: Math.acos, atan: Math.atan, atan2: Math.atan2, log: (x) => Math.log10(x), ln: Math.log, log2: Math.log2, exp: Math.exp, fact: __zeng_fact, comb: (n, k) => (k < 0 || k > n) ? 0 : __zeng_fact(n) / (__zeng_fact(k) * __zeng_fact(n - k)), perm: (n, k) => (k < 0 || k > n) ? 0 : __zeng_fact(n) / __zeng_fact(n - k), gcd: (a, b) => {{ let x = Math.abs(Math.trunc(a)), y = Math.abs(Math.trunc(b)); while (y) {{ const t = y; y = x % y; x = t; }} return x; }}, lcm: (a, b) => {{ const g = math.gcd(a, b); return g ? Math.abs(a * b) / g : 0; }}, deg: (r) => r * 180 / Math.PI, rad: (d) => d * Math.PI / 180, sign: Math.sign, cbrt: Math.cbrt, hypot: Math.hypot, sinh: Math.sinh, cosh: Math.cosh, tanh: Math.tanh, trunc: Math.trunc, normPdf: (x, mu = 0, sigma = 1) => Math.exp(-0.5 * ((x - mu) / sigma) ** 2) / (sigma * Math.sqrt(2 * Math.PI)), normCdf: (x, mu = 0, sigma = 1) => {{ const z = (x - mu) / (sigma * Math.SQRT2); const t = 1 / (1 + 0.3275911 * Math.abs(z)); const erf = 1 - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * Math.exp(-z * z); return 0.5 * (1 + (z >= 0 ? erf : -erf)); }} }};"
            );
        }

        if self.features.stat || self.features.chart {
            let _ = writeln!(
                out,
                "    const stat = {{ sum: (a) => a.reduce((s, v) => s + Number(v), 0), mean: (a) => a.length ? stat.sum(a) / a.length : 0, min: (a) => a.length ? Math.min(...a) : 0, max: (a) => a.length ? Math.max(...a) : 0, range: (a) => a.length ? Math.max(...a) - Math.min(...a) : 0, median: (a) => {{ if (!a.length) return 0; const s = [...a].sort((x, y) => x - y); const m = Math.floor(s.length / 2); return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2; }}, mode: (a) => {{ if (!a.length) return 0; const c = new Map(); let best = a[0], maxC = 0; for (const v of a) {{ const n = (c.get(v) || 0) + 1; c.set(v, n); if (n > maxC) {{ maxC = n; best = v; }} }} return best; }}, variance: (a) => {{ if (!a.length) return 0; const m = stat.mean(a); return a.reduce((s, v) => s + (v - m) ** 2, 0) / a.length; }}, stdev: (a) => Math.sqrt(stat.variance(a)), percentile: (a, p) => {{ if (!a.length) return 0; const s = [...a].sort((x, y) => x - y); const idx = (Math.max(0, Math.min(100, p)) / 100) * (s.length - 1); const lo = Math.floor(idx), hi = Math.ceil(idx); return s[lo] + (s[hi] - s[lo]) * (idx - lo); }}, cov: (x, y) => {{ const n = Math.min(x.length, y.length); if (!n) return 0; const mx = stat.mean(x.slice(0, n)), my = stat.mean(y.slice(0, n)); let s = 0; for (let i = 0; i < n; i++) s += (x[i] - mx) * (y[i] - my); return s / n; }}, corr: (x, y) => {{ const sx = stat.stdev(x), sy = stat.stdev(y); return (sx && sy) ? stat.cov(x, y) / (sx * sy) : 0; }}, linregSlope: (x, y) => {{ const vx = stat.variance(x); return vx ? stat.cov(x, y) / vx : 0; }}, linregIntercept: (x, y) => stat.mean(y) - stat.linregSlope(x, y) * stat.mean(x), zscore: (a, v) => {{ const s = stat.stdev(a); return s ? (v - stat.mean(a)) / s : 0; }}, rms: (a) => a.length ? Math.sqrt(a.reduce((s, v) => s + v * v, 0) / a.length) : 0 }};"
            );
        }

        if self.features.chart {
            let _ = writeln!(
                out,
                r#"    function __zg_chart(el, cfg) {{
      const NS = 'http://www.w3.org/2000/svg';
      const mk = (tag, attrs = {{}}) => {{ const n = document.createElementNS(NS, tag); for (const [k, v] of Object.entries(attrs)) n.setAttribute(k, String(v)); return n; }};
      const data = Array.isArray(cfg.data) ? cfg.data.map(Number) : [];
      const labels = Array.isArray(cfg.labels) ? cfg.labels.map(String) : data.map((_, i) => '#' + (i + 1));
      const type = String(cfg.type || 'line');
      const W = 560, H = Number(cfg.height || 220), PAD = 38;
      const color = String(cfg.color || '#38bdf8');
      const title = String(cfg.title || '統計圖表');
      const svg = mk('svg', {{ viewBox: `0 0 ${{W}} ${{H}}`, role: 'img', 'aria-label': title, style: 'width:100%;height:auto;display:block;' }});
      svg.appendChild(Object.assign(mk('title'), {{ textContent: title }}));
      if (!data.length) {{
        const t = mk('text', {{ x: W / 2, y: H / 2, 'text-anchor': 'middle', fill: 'currentColor', opacity: '0.6', 'font-size': '14' }});
        t.textContent = '尚無數據';
        svg.appendChild(t); el.appendChild(svg); return;
      }}
      const palette = ['#38bdf8', '#818cf8', '#34d399', '#fbbf24', '#f472b6', '#fb7185', '#a78bfa', '#22d3ee'];
      if (type === 'pie') {{
        const total = Math.max(1e-9, data.reduce((s, v) => s + Math.max(0, v), 0));
        const cx = W * 0.38, cy = H / 2, r = Math.min(cx - 24, cy - 18);
        let ang = -Math.PI / 2;
        data.forEach((v, i) => {{
          const slice = (Math.max(0, v) / total) * Math.PI * 2;
          const x1 = cx + r * Math.cos(ang), y1 = cy + r * Math.sin(ang);
          ang += slice;
          const x2 = cx + r * Math.cos(ang), y2 = cy + r * Math.sin(ang);
          const large = slice > Math.PI ? 1 : 0;
          const p = mk('path', {{ d: `M ${{cx}} ${{cy}} L ${{x1}} ${{y1}} A ${{r}} ${{r}} 0 ${{large}} 1 ${{x2}} ${{y2}} Z`, fill: palette[i % palette.length], stroke: 'var(--bg, #0f172a)', 'stroke-width': '2' }});
          p.appendChild(Object.assign(mk('title'), {{ textContent: `${{labels[i] || i}}: ${{v}} (${{(Math.max(0, v) / total * 100).toFixed(1)}}%)` }}));
          svg.appendChild(p);
          const ly = 28 + i * 20;
          if (ly < H - 10) {{
            svg.appendChild(mk('rect', {{ x: W * 0.66, y: ly - 10, width: 12, height: 12, rx: 3, fill: palette[i % palette.length] }}));
            const lt = mk('text', {{ x: W * 0.66 + 18, y: ly, fill: 'currentColor', 'font-size': '12' }});
            lt.textContent = `${{labels[i] || i}}: ${{v}}`;
            svg.appendChild(lt);
          }}
        }});
        el.appendChild(svg); return;
      }}
      const maxV = Math.max(...data, 1), minV = Math.min(...data, 0), span = Math.max(1e-6, maxV - minV);
      const pw = W - PAD * 2, ph = H - PAD * 2;
      for (let i = 0; i <= 4; i++) {{
        const y = PAD + (ph / 4) * i;
        svg.appendChild(mk('line', {{ x1: PAD, y1: y, x2: W - PAD, y2: y, stroke: 'currentColor', opacity: '0.14', 'stroke-dasharray': '4 4' }}));
        const val = maxV - (span / 4) * i;
        const lbl = mk('text', {{ x: PAD - 6, y: y + 4, 'text-anchor': 'end', fill: 'currentColor', opacity: '0.65', 'font-size': '10' }});
        lbl.textContent = Math.round(val * 10) / 10;
        svg.appendChild(lbl);
      }}
      const pts = data.map((v, i) => [PAD + (data.length === 1 ? pw / 2 : (pw / (data.length - 1)) * i), PAD + ph - ((v - minV) / span) * ph]);
      if (type === 'bar') {{
        const bw = Math.max(8, (pw / data.length) * 0.64);
        data.forEach((v, i) => {{
          const x = PAD + (pw / data.length) * i + (pw / data.length - bw) / 2;
          const bh = Math.max(2, ((v - minV) / span) * ph);
          const y = PAD + ph - bh;
          const rect = mk('rect', {{ x, y, width: bw, height: bh, rx: 4, fill: color }});
          rect.appendChild(Object.assign(mk('title'), {{ textContent: `${{labels[i] || i}}: ${{v}}` }}));
          svg.appendChild(rect);
          const lt = mk('text', {{ x: x + bw / 2, y: H - PAD + 16, 'text-anchor': 'middle', fill: 'currentColor', opacity: '0.7', 'font-size': '10' }});
          lt.textContent = labels[i] || '';
          svg.appendChild(lt);
        }});
      }} else {{
        if (type === 'area' && pts.length) {{
          const dArea = `M ${{pts[0][0]}} ${{PAD + ph}} ` + pts.map(p => `L ${{p[0]}} ${{p[1]}}`).join(' ') + ` L ${{pts[pts.length - 1][0]}} ${{PAD + ph}} Z`;
          svg.appendChild(mk('path', {{ d: dArea, fill: color, opacity: '0.2' }}));
        }}
        const dLine = pts.map((p, i) => `${{i === 0 ? 'M' : 'L'}} ${{p[0]}} ${{p[1]}}`).join(' ');
        svg.appendChild(mk('path', {{ d: dLine, fill: 'none', stroke: color, 'stroke-width': '2.6', 'stroke-linejoin': 'round', 'stroke-linecap': 'round' }}));
        pts.forEach((p, i) => {{
          const dot = mk('circle', {{ cx: p[0], cy: p[1], r: 4.5, fill: color, stroke: 'var(--bg, #0f172a)', 'stroke-width': '2' }});
          dot.appendChild(Object.assign(mk('title'), {{ textContent: `${{labels[i] || i}}: ${{data[i]}}` }}));
          svg.appendChild(dot);
          const lt = mk('text', {{ x: p[0], y: H - PAD + 16, 'text-anchor': 'middle', fill: 'currentColor', opacity: '0.7', 'font-size': '10' }});
          lt.textContent = labels[i] || '';
          svg.appendChild(lt);
        }});
      }}
      el.appendChild(svg);
    }}"#
            );
        }

        if self.features.storage {
            let _ = writeln!(
                out,
                "    const storage = {{ get: (k, def = null) => {{ try {{ const v = localStorage.getItem(k); return v === null ? def : JSON.parse(v); }} catch (_) {{ return def; }} }}, set: (k, v) => {{ try {{ localStorage.setItem(k, JSON.stringify(v)); }} catch (_) {{}} }}, remove: (k) => {{ try {{ localStorage.removeItem(k); }} catch (_) {{}} }}, clear: () => {{ try {{ localStorage.clear(); }} catch (_) {{}} }} }};"
            );
        }

        if self.features.net {
            let _ = writeln!(
                out,
                "    const net = {{ online: typeof navigator !== 'undefined' ? navigator.onLine : true }}; window.addEventListener('online', () => {{ net.online = true; __zeng_render(); }}); window.addEventListener('offline', () => {{ net.online = false; __zeng_render(); }});"
            );
        }

        if self.features.theme {
            let _ = writeln!(
                out,
                "    const theme = {{ mode: storage.get('zheng-theme', (typeof matchMedia !== 'undefined' && matchMedia('(prefers-color-scheme: light)').matches) ? 'light' : 'dark'), set: (m) => {{ theme.mode = m; document.documentElement.dataset.theme = m; storage.set('zheng-theme', m); __zeng_render(); }}, toggle: () => theme.set(theme.mode === 'dark' ? 'light' : 'dark') }}; document.documentElement.dataset.theme = theme.mode;"
            );
        }

        if self.features.nav {
            let _ = writeln!(
                out,
                "    const nav = {{ path: (location.hash.replace(/^#/, '') || '/'), go: (p) => {{ location.hash = '#' + p; }} }}; window.addEventListener('hashchange', () => {{ nav.path = location.hash.replace(/^#/, '') || '/'; __zeng_render(); }});"
            );
        }

        if self.features.fetch {
            let _ = writeln!(
                out,
                "    function __zg_fetch(method, url, body, cb) {{ const opts = {{ method }}; if (body !== null && body !== undefined) {{ opts.headers = {{ 'Content-Type': 'application/json' }}; opts.body = typeof body === 'string' ? body : JSON.stringify(body); }} window.fetch(url, opts).then(async (res) => {{ const text = await res.text(); if (!res.ok) {{ cb(null, 'HTTP ' + res.status + ': ' + res.statusText); return; }} try {{ cb(JSON.parse(text), null); }} catch (_) {{ cb(text, null); }} }}).catch((err) => {{ cb(null, String(err && err.message ? err.message : err)); }}); }}"
            );
        }
    }
}

pub fn emit_html(program: &Program) -> String {
    emit_html_with_base(program, None)
}

pub fn emit_html_with_base(program: &Program, base_dir: Option<&std::path::Path>) -> String {
    let mut out = String::new();
    let title = program.web_meta.title.as_deref().unwrap_or("Zheng App");
    let lang = program.web_meta.lang.as_deref().unwrap_or("zh-Hant");
    let _ = writeln!(out, "<!DOCTYPE html>");
    let _ = writeln!(out, "<html lang=\"{}\">", escape_html(lang));
    let _ = writeln!(out, "<head>");
    let _ = writeln!(out, "  <meta charset=\"UTF-8\">");
    let _ = writeln!(
        out,
        "  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">"
    );
    for meta in &program.web_meta.metas {
        let _ = write!(out, "  <meta");
        for (k, v) in meta {
            let _ = write!(out, " {k}=\"{}\"", escape_html(v));
        }
        let _ = writeln!(out, ">");
    }
    let _ = writeln!(out, "  <title>{}</title>", escape_html(title));
    if let Some(icon) = &program.web_meta.icon {
        let _ = writeln!(out, "  <link rel=\"icon\" href=\"{}\">", escape_html(icon));
    }
    for css in &program.web_meta.css {
        let _ = writeln!(out, "  <link rel=\"stylesheet\" href=\"{}\">", escape_html(css));
    }
    let mut style_emitter = WebEmitter::new(program, base_dir);
    for node in &program.web_nodes {
        if let WebNode::StyleRaw(_, _) = node {
            style_emitter.emit_node(&mut out, node, 1);
        }
    }
    let _ = writeln!(out, "</head>");
    let _ = writeln!(out, "<body>");

    let mut emitter = WebEmitter::new(program, base_dir);
    let mut deferred_scripts: Vec<&WebNode> = Vec::new();
    for node in &program.web_nodes {
        if matches!(node, WebNode::StyleRaw(_, _)) {
            continue;
        }
        if matches!(
            node,
            WebNode::ScriptRaw(_, _) | WebNode::ScriptAttrRaw { .. } | WebNode::ScriptPath(_, _)
        ) {
            deferred_scripts.push(node);
            continue;
        }
        if let WebNode::Element { tag, children, .. } = node {
            if tag == "body" {
                for child in children {
                    if matches!(
                        child,
                        WebNode::ScriptRaw(_, _)
                            | WebNode::ScriptAttrRaw { .. }
                            | WebNode::ScriptPath(_, _)
                    ) {
                        deferred_scripts.push(child);
                    } else {
                        emitter.emit_node(&mut out, child, 1);
                    }
                }
                continue;
            }
        }
        emitter.emit_node(&mut out, node, 1);
    }

    // Also pre-scan stmts so feature flags (math/stat/storage/net/theme/fetch/ws) are detected
    let mut stmt_lines = Vec::new();
    let mut computed_lines = Vec::new();
    let mut watch_defs = Vec::new();
    let mut mount_lines = Vec::new();
    let mut ws_lines = Vec::new();

    for stmt in &program.stmts {
        match stmt {
            Stmt::Computed { name, expr, .. } => {
                stmt_lines.push(format!("let {name} = undefined;"));
                computed_lines.push(format!("{name} = {};", emitter.emit_js_expr(expr)));
            }
            Stmt::Watch { expr, body, .. } => {
                let ejs = emitter.emit_js_expr(expr);
                let bjs: Vec<String> = body
                    .iter()
                    .map(|s| emitter.emit_js_stmt(s))
                    .filter(|s| !s.is_empty())
                    .collect();
                watch_defs.push((ejs, bjs.join(" ")));
            }
            Stmt::OnMount { body, .. } => {
                for s in body {
                    let line = emitter.emit_js_stmt(s);
                    if !line.is_empty() {
                        mount_lines.push(line);
                    }
                }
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
                emitter.features.ws = true;
                let ujs = emitter.emit_js_expr(url);
                let open_js: Vec<String> = on_open
                    .iter()
                    .map(|s| emitter.emit_js_stmt(s))
                    .filter(|s| !s.is_empty())
                    .collect();
                let close_js: Vec<String> = on_close
                    .iter()
                    .map(|s| emitter.emit_js_stmt(s))
                    .filter(|s| !s.is_empty())
                    .collect();
                let msg_js = if let Some((param, body)) = on_message {
                    let b: Vec<String> = body
                        .iter()
                        .map(|s| emitter.emit_js_stmt(s))
                        .filter(|s| !s.is_empty())
                        .collect();
                    format!(
                        "_sock.addEventListener('message', (ev) => {{ const {param} = ev.data; {} __zeng_render(); }});",
                        b.join(" ")
                    )
                } else {
                    String::new()
                };
                let err_js = if let Some((param, body)) = on_error {
                    let b: Vec<String> = body
                        .iter()
                        .map(|s| emitter.emit_js_stmt(s))
                        .filter(|s| !s.is_empty())
                        .collect();
                    format!(
                        "_sock.addEventListener('error', ({param}) => {{ {} __zeng_render(); }});",
                        b.join(" ")
                    )
                } else {
                    String::new()
                };
                ws_lines.push(format!(
                    "const {name} = {{ connected: false, _sock: null, connect(u) {{ try {{ const _sock = new WebSocket(u || {ujs}); this._sock = _sock; _sock.addEventListener('open', () => {{ this.connected = true; {} __zeng_render(); }}); _sock.addEventListener('close', () => {{ this.connected = false; {} __zeng_render(); }}); {msg_js} {err_js} }} catch (_) {{ this.connected = false; }} }}, send(m) {{ if (this._sock && this._sock.readyState === 1) this._sock.send(typeof m === 'string' ? m : JSON.stringify(m)); }}, close() {{ if (this._sock) this._sock.close(); }} }}; {name}.connect({ujs});",
                    open_js.join(" "),
                    close_js.join(" ")
                ));
            }
            other => {
                let line = emitter.emit_js_stmt(other);
                if !line.is_empty() {
                    stmt_lines.push(line);
                }
            }
        }
    }

    let _ = writeln!(out, "  <script>");
    emitter.emit_inline_runtimes(&mut out);
    for line in stmt_lines {
        let _ = writeln!(out, "    {line}");
    }
    for (idx, _) in watch_defs.iter().enumerate() {
        let _ = writeln!(out, "    let __zg_wprev_{idx} = undefined;");
    }
    let _ = writeln!(out, "    let __zg_rendering = false;");
    let _ = writeln!(out, "    function __zeng_render() {{");
    let _ = writeln!(out, "      if (__zg_rendering) return; __zg_rendering = true;");
    let _ = writeln!(out, "      try {{");
    for line in &computed_lines {
        let _ = writeln!(out, "        {line}");
    }
    for (idx, (expr, mode)) in emitter.bindings.iter().enumerate() {
        match mode.as_str() {
            "value" => {
                let _ = writeln!(
                    out,
                    "        const _el{idx} = document.querySelector('[data-zg-bind=\"{idx}\"]'); if (_el{idx}) _el{idx}.value = String({expr});"
                );
            }
            _ => {
                let _ = writeln!(
                    out,
                    "        const _el{idx} = document.querySelector('[data-zg-bind=\"{idx}\"]'); if (_el{idx}) _el{idx}.textContent = String({expr});"
                );
            }
        }
    }
    for (id, attr, ejs, base_cls) in &emitter.dyn_attrs {
        if attr == "class" {
            let _ = writeln!(
                out,
                "        const _da{id} = document.querySelector('[data-zg-d{id}]'); if (_da{id}) __zg_apply_class(_da{id}, {}, {ejs});",
                emit_js_str(base_cls)
            );
        } else if attr == "style" {
            let _ = writeln!(
                out,
                "        const _da{id} = document.querySelector('[data-zg-d{id}]'); if (_da{id}) __zg_apply_style(_da{id}, {ejs});"
            );
        } else {
            let is_b = if is_bool_dom_attr(attr) { "true" } else { "false" };
            let _ = writeln!(
                out,
                "        const _da{id} = document.querySelector('[data-zg-d{id}]'); if (_da{id}) __zg_apply_attr(_da{id}, {}, {ejs}, {is_b});",
                emit_js_str(attr)
            );
        }
    }
    for (lid, to_path) in &emitter.link_active {
        let p = emit_js_str(to_path);
        let _ = writeln!(
            out,
            "        const _lk_{lid} = document.querySelector('[data-zg-link=\"{lid}\"]'); if (_lk_{lid}) {{ const _act = nav.path === {p}; _lk_{lid}.classList.toggle('active', _act); if (_act) _lk_{lid}.setAttribute('aria-current', 'page'); else _lk_{lid}.removeAttribute('aria-current'); }}"
        );
    }
    // Mount dynamic slots BEFORE syncing <select> value
    for (idx, js) in emitter.slots.iter().enumerate() {
        let _ = writeln!(out, "        __zg_mount({idx}, (_frag) => {{ {js} }});");
    }
    for (model, kind) in &emitter.models {
        match kind.as_str() {
            "checkbox" => {
                let _ = writeln!(
                    out,
                    "        document.querySelectorAll('[data-zg-model=\"{model}\"]').forEach((el) => {{ if (el.type === 'checkbox') el.checked = Boolean({model}); }});"
                );
            }
            "radio" => {
                let _ = writeln!(
                    out,
                    "        document.querySelectorAll('[data-zg-model=\"{model}\"]').forEach((el) => {{ if (el.type === 'radio') el.checked = (String({model}) === el.value); }});"
                );
            }
            _ => {
                let _ = writeln!(
                    out,
                    "        document.querySelectorAll('[data-zg-model=\"{model}\"]').forEach((el) => {{ if (el.value !== String({model})) el.value = String({model}); }});"
                );
            }
        }
    }
    let _ = writeln!(out, "      }} finally {{ __zg_rendering = false; }}");
    for (idx, (ejs, bjs)) in watch_defs.iter().enumerate() {
        let _ = writeln!(
            out,
            "      const __zg_wnext_{idx} = JSON.stringify({ejs}); if (__zg_wprev_{idx} !== undefined && __zg_wprev_{idx} !== __zg_wnext_{idx}) {{ __zg_wprev_{idx} = __zg_wnext_{idx}; {bjs} }} else {{ __zg_wprev_{idx} = __zg_wnext_{idx}; }}"
        );
    }
    let _ = writeln!(out, "    }}");

    // Global interop bridge
    let get_cases: Vec<String> = emitter
        .state_vars
        .iter()
        .map(|n| format!("case {}: return {n};", emit_js_str(n)))
        .collect();
    let set_cases: Vec<String> = emitter
        .state_vars
        .iter()
        .map(|n| format!("case {}: {n} = v; __zeng_render(); break;", emit_js_str(n)))
        .collect();
    let _ = writeln!(
        out,
        "    window.__braiter = window.__zheng = {{ render: __zeng_render, get: (k) => {{ switch (k) {{ {} default: return undefined; }} }}, set: (k, v) => {{ switch (k) {{ {} }} }} }};",
        get_cases.join(" "),
        set_cases.join(" ")
    );

    let _ = writeln!(out, "    __zeng_render();");
    for line in ws_lines {
        let _ = writeln!(out, "    {line}");
    }
    for line in mount_lines {
        let _ = writeln!(out, "    {line}");
    }
    let _ = writeln!(out, "  </script>");

    for node in deferred_scripts {
        emitter.emit_node(&mut out, node, 1);
    }

    let _ = writeln!(out, "</body>");
    let _ = writeln!(out, "</html>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checker::check;
    use crate::lexer::tokenize;
    use crate::parser::parse;

    fn compile_html(src: &str) -> String {
        let tokens = tokenize(src).expect("lex ok");
        let prog = parse(&tokens).expect("parse ok");
        check(&prog).expect("check ok");
        emit_html(&prog)
    }

    #[test]
    fn emits_clean_html_with_css_scripts_and_xss_escape() {
        let src = r#"<!DOCTYPE web>

title = "臻網頁"
css = "./style.css"

header:
	a.headbutton(href = "https://example.com") "首頁"

body:
	div.card:
		h5 "<script>alert(1)</script>"
		button.floatbtn(onclick(href = "https://example.com")) "按我"
		script{
			console.log("animation");
		}
		script{"../script/animation.js"}
"#;
        let html = compile_html(src);
        assert!(html.contains("<!DOCTYPE html>"));
        assert!(html.contains("<title>臻網頁</title>"));
        assert!(html.contains("<link rel=\"stylesheet\" href=\"./style.css\">"));
        assert!(html.contains("<header>"));
        assert!(html.contains("<a class=\"headbutton\" href=\"https://example.com\">首頁</a>"));
        assert!(html.contains("<div class=\"card\">"));
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(html.contains(
            "<button class=\"floatbtn\" onclick=\"location.href='https://example.com'\">按我</button>"
        ));
        assert!(html.contains("<script>"));
        assert!(html.contains("console.log(\"animation\");"));
        assert!(html.contains("<script src=\"../script/animation.js\"></script>"));
    }

    #[test]
    fn emits_reactive_web_counter_js() {
        let src = r#"<!DOCTYPE web>
title = "計數器"
var count:num = 0
body:
	p "目前次數：{count}"
	button(onclick = { count += 1 }) "+1"
"#;
        let html = compile_html(src);
        assert!(html.contains("<span data-zg-bind=\"0\"></span>"));
        assert!(html.contains("let count = 0;"));
        assert!(html.contains("function __zeng_render()"));
        assert!(html.contains("count += 1; __zeng_render();"));
    }

    #[test]
    fn emits_full_html5_meta_style_void_attrs_bind_events_and_raw() {
        let src = r#"<!DOCTYPE web>
lang = "zh-TW"
icon = "./fav.ico"
meta(name = "description", content = "臻示範")
style{
	.card { padding: 16px; }
}
var name:text = ""
var submitted:bool = false
body:
	img(src = "a.png", alt = "圖", data-role = "hero")
	br
	hr
	form(onsubmit = { submitted = true }):
		input(type = "text", placeholder = "姓名", bind = name, required)
		button(type = "submit") "送出"
	raw "<strong>強調</strong>"
"#;
        let html = compile_html(src);
        assert!(html.contains("<html lang=\"zh-TW\">"), "html={html}");
        assert!(html.contains("<link rel=\"icon\" href=\"./fav.ico\">"), "html={html}");
        assert!(html.contains("<meta name=\"description\" content=\"臻示範\">"), "html={html}");
        assert!(html.contains("<style>") && html.contains(".card { padding: 16px; }"), "html={html}");
        assert!(html.contains("<img src=\"a.png\" alt=\"圖\" data-role=\"hero\">"), "html={html}");
        assert!(!html.contains("</img>"), "html={html}");
        assert!(html.contains("<br>") && !html.contains("</br>"), "html={html}");
        assert!(html.contains("<hr>") && !html.contains("</hr>"), "html={html}");
        assert!(html.contains(" required"), "html={html}");
        assert!(html.contains("data-zg-model=\"name\""), "html={html}");
        assert!(html.contains("oninput=\"name = this.value; __zeng_render();\""), "html={html}");
        assert!(html.contains("onsubmit=\"event.preventDefault(); submitted = true; __zeng_render();\""), "html={html}");
        assert!(html.contains("<strong>強調</strong>"), "html={html}");
    }

    #[test]
    fn emits_php_style_if_for_list_and_func_in_web() {
        let src = r#"<!DOCTYPE web>
var isAdmin:bool = true
list items:text = ["鍵盤", "滑鼠"]
func greet(n:text):text {
	return "嗨 " + n
}
body:
	if isAdmin:
		p "管理員模式"
	else:
		p "訪客模式"
	ul:
		for item in items:
			li "{item}"
	for i in 1, 3, 1:
		span "第{i}項"
"#;
        let html = compile_html(src);
        assert!(html.contains("let items = [\"鍵盤\", \"滑鼠\"];"), "html={html}");
        assert!(html.contains("function greet(n)"), "html={html}");
        assert!(html.contains("<template data-zg-slot="), "html={html}");
        assert!(!html.contains("<div data-zg-for="), "must not emit invalid div inside ul");
        assert!(!html.contains("<div data-zg-if="), "must not emit invalid div for if");
        assert!(html.contains("textContent"), "html={html}");
    }

    #[test]
    fn emits_web_page_with_php_style_include() {
        let dir = std::env::temp_dir().join("zheng_web_include_test");
        let _ = std::fs::create_dir_all(&dir);
        let nav_path = dir.join("nav.bag");
        std::fs::write(&nav_path, "nav.topbar:\n\ta(href = \"/\") \"首頁\"\n").unwrap();

        let src = r#"<!DOCTYPE web>
body:
	include "nav.bag"
	p "內容"
"#;
        let (prog, _) = crate::parse_and_check_with_base(src, Some(&dir)).expect("ok");
        let html = emit_html_with_base(&prog, Some(&dir));
        let _ = std::fs::remove_dir_all(&dir);

        assert!(html.contains("<nav class=\"topbar\">"), "html={html}");
        assert!(html.contains("<a href=\"/\">首頁</a>"), "html={html}");
    }

    #[test]
    fn emits_full_bind_dynamic_attrs_match_and_for_index() {
        let src = r#"<!DOCTYPE web>
var name:text = "小明"
var level:num = 50
var agree:bool = true
var role:text = "dev"
var bio:text = "你好"
list tags:text = ["統計", "連線"]
body:
	input(type = "text", placeholder = "姓名", bind = name)
	input(type = "range", aria-label = "等級", bind = level)
	input(type = "checkbox", aria-label = "同意", bind = agree)
	input(type = "radio", value = "dev", aria-label = "開發", bind = role)
	select(aria-label = "角色", bind = role):
		option(value = "dev") "開發者"
		option(value = "pm") "PM"
	textarea(placeholder = "簡介", bind = bio)
	div.box(:class = { "ok": agree }, :disabled = !agree, :aria-label = name)
	match role:
		"dev":
			p "工程模式"
		else:
			p "一般模式"
	ul:
		for (t, idx) in tags:
			li "{idx}: {t}"
"#;
        let html = compile_html(src);
        assert!(html.contains("Boolean(this.checked)"), "checkbox bind: {html}");
        assert!(html.contains("Number(this.value)"), "range bind: {html}");
        assert!(html.contains("el.type === 'radio'"), "radio sync: {html}");
        assert!(html.contains("__zg_apply_class("), "dynamic class: {html}");
        assert!(html.contains("tags).forEach((t, idx)"), "for-in index: {html}");
        assert!(html.contains("=== (\"dev\")"), "template match: {html}");
    }

    #[test]
    fn emits_components_computed_watch_stats_chart_fetch_ws_router_and_theme() {
        let src = r#"<!DOCTYPE web>
ext math
title = "整合測試"
component KpiCard(label:text, val:num = 0):
	article.kpi(:aria-label = label):
		span "{label}"
		strong "{val}"
		slot

list scores:num = [70, 80, 90]
computed avg = stat.mean(scores)
var msg:text = ""
var apiRes:text = ""

watch msg -> {
	storage.set("msg", msg)
}

on mount:
	fetch.get("https://example.com/data") -> (data, err) {
		if err == null {
			apiRes = "ok"
		}
	}

ws "wss://echo.websocket.events":
	on message(data):
		msg = data

nav:
	link(to = "/") "首頁"
	link(to = "/stats") "統計"

body:
	button(onclick = { theme.toggle() }) "切換主題"
	p "網路：{net.online} 路徑：{nav.path}"
	router:
		route "/":
			KpiCard(label = "平均分", val = avg):
				small "即時"
		route "/stats":
			chart(type = "bar", data = scores, height = 200, title = "分數")
		route "*":
			p "404"
	script(type = "module"){
		// module comment ok
		const ok = true;
	}
"#;
        let html = compile_html(src);
        assert!(html.contains("const math =") || html.contains("const stat ="), "stat runtime missing");
        assert!(html.contains("function __zeng_fact("), "fact missing");
        assert!(html.contains("function __zg_chart("), "chart runtime missing");
        assert!(html.contains("function __zg_fetch("), "fetch runtime missing");
        assert!(html.contains("const storage ="), "storage missing");
        assert!(html.contains("const net ="), "net missing");
        assert!(html.contains("const theme ="), "theme missing");
        assert!(html.contains("const nav ="), "nav missing");
        assert!(html.contains("new WebSocket("), "ws missing");
        assert!(html.contains("window.__zheng ="), "bridge missing");
        assert!(html.contains("<script type = \"module\">"), "module script missing");
        assert!(html.contains("href=\"#/stats\""), "SPA link missing");
        assert!(!html.contains("<link to="), "must rewrite link(to=...) to <a>");
        assert!(html.contains("即時"), "component slot missing");
    }
}
