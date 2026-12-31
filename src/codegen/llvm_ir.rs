use crate::ast::{AssignOp, BinOp, Expr, Program, Stmt, UnaryOp};
use crate::codegen::TargetPlatform;
use std::collections::HashMap;
use std::fmt::Write as _;

struct LlvmEmitter {
    globals: String,
    funcs_ir: String,
    entry_allocas: String,
    body: String,
    str_count: usize,
    tmp_count: usize,
    lbl_count: usize,
    vars: HashMap<String, String>,
    lists: HashMap<String, String>,
    list_order: Vec<String>,
    user_funcs: HashMap<String, (String, usize)>, // name -> (mangled_sym, arity)
    loop_stack: Vec<(String, String)>, // (continue_lbl, break_lbl)
    needs_printf: bool,
    needs_random: bool,
    needs_input: bool,
    needs_list: bool,
}

impl LlvmEmitter {
    fn new() -> Self {
        Self {
            globals: String::new(),
            funcs_ir: String::new(),
            entry_allocas: String::new(),
            body: String::new(),
            str_count: 0,
            tmp_count: 0,
            lbl_count: 0,
            vars: HashMap::new(),
            lists: HashMap::new(),
            list_order: Vec::new(),
            user_funcs: HashMap::new(),
            loop_stack: Vec::new(),
            needs_printf: false,
            needs_random: false,
            needs_input: false,
            needs_list: false,
        }
    }

    fn mangle_fn_name(name: &str) -> String {
        let mut out = String::from("zeng_fn_");
        for ch in name.chars() {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                out.push(ch);
            } else {
                let _ = write!(out, "u{:04x}", ch as u32);
            }
        }
        out
    }

    fn parse_interp_expr(raw: &str) -> Option<Expr> {
        let wrapped = format!("<!DOCTYPE app.windows>\nvar _z = {raw}\n");
        let tokens = crate::lexer::tokenize(&wrapped).ok()?;
        let prog = crate::parser::parse(&tokens).ok()?;
        if let Some(Stmt::VarDecl { init: Some(expr), .. }) = prog.stmts.first() {
            Some(expr.clone())
        } else {
            None
        }
    }

    fn split_interpolation(s: &str) -> Vec<(bool, String)> {
        let mut parts = Vec::new();
        let mut buf = String::new();
        let mut chars = s.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '{' {
                if !buf.is_empty() {
                    parts.push((false, std::mem::take(&mut buf)));
                }
                let mut expr_buf = String::new();
                let mut depth = 1usize;
                for ic in chars.by_ref() {
                    if ic == '{' {
                        depth += 1;
                        expr_buf.push(ic);
                    } else if ic == '}' {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                        expr_buf.push(ic);
                    } else {
                        expr_buf.push(ic);
                    }
                }
                if !expr_buf.trim().is_empty() {
                    parts.push((true, expr_buf.trim().to_string()));
                }
            } else {
                buf.push(c);
            }
        }
        if !buf.is_empty() {
            parts.push((false, buf));
        }
        parts
    }

    fn next_tmp(&mut self) -> String {
        let id = self.tmp_count;
        self.tmp_count += 1;
        format!("%t{id}")
    }

    fn next_label(&mut self, prefix: &str) -> String {
        let id = self.lbl_count;
        self.lbl_count += 1;
        format!("{prefix}.{id}")
    }

    fn escape_llvm_bytes(s: &str) -> (String, usize) {
        let bytes = s.as_bytes();
        let mut out = String::new();
        for &b in bytes {
            if (0x20..=0x7E).contains(&b) && b != b'"' && b != b'\\' {
                out.push(b as char);
            } else {
                let _ = write!(out, "\\{b:02X}");
            }
        }
        out.push_str("\\00");
        (out, bytes.len() + 1)
    }

    fn add_string_global(&mut self, content: &str) -> (String, usize) {
        let id = self.str_count;
        self.str_count += 1;
        let name = format!("@.str.{id}");
        let (escaped, byte_len) = Self::escape_llvm_bytes(content);
        let _ = writeln!(
            self.globals,
            "{name} = private unnamed_addr constant [{byte_len} x i8] c\"{escaped}\", align 1"
        );
        (name, byte_len)
    }

    fn ensure_var(&mut self, name: &str) -> String {
        if let Some(slot) = self.vars.get(name) {
            return slot.clone();
        }
        let slot = format!("%var_{}", self.vars.len());
        let _ = writeln!(self.entry_allocas, "  {slot} = alloca double, align 8");
        let _ = writeln!(self.entry_allocas, "  store double 0.000000e+00, ptr {slot}, align 8");
        self.vars.insert(name.to_string(), slot.clone());
        slot
    }

    fn format_double(val: f64) -> String {
        if !val.is_finite() {
            return "0.000000e+00".to_string();
        }
        let s = format!("{val:.6e}");
        if let Some((mant, exp_str)) = s.split_once('e') {
            if let Ok(exp) = exp_str.parse::<i32>() {
                return format!("{mant}e{exp:+03}");
            }
        }
        s
    }

    fn emit_expr_double(&mut self, expr: &Expr) -> String {
        match expr {
            Expr::Number(v, _) => Self::format_double(*v),
            Expr::Bool(b) => Self::format_double(if *b { 1.0 } else { 0.0 }),
            Expr::Null | Expr::Undefined => "0.000000e+00".to_string(),
            Expr::Ident(name) => {
                let slot = self.ensure_var(name);
                let tmp = self.next_tmp();
                let _ = writeln!(self.body, "  {tmp} = load double, ptr {slot}, align 8");
                tmp
            }
            Expr::Unary { op, operand } => {
                let v = self.emit_expr_double(operand);
                let tmp = self.next_tmp();
                match op {
                    UnaryOp::Neg => {
                        let _ = writeln!(self.body, "  {tmp} = fneg double {v}");
                    }
                    UnaryOp::Not => {
                        let cmp = self.next_tmp();
                        let _ = writeln!(self.body, "  {cmp} = fcmp oeq double {v}, 0.000000e+00");
                        let _ = writeln!(self.body, "  {tmp} = uitofp i1 {cmp} to double");
                    }
                    UnaryOp::Fact => {
                        let _ = writeln!(self.body, "  {tmp} = fadd double {v}, 0.000000e+00");
                    }
                }
                tmp
            }
            Expr::Binary { left, op, right } => {
                let lv = self.emit_expr_double(left);
                let rv = self.emit_expr_double(right);
                let tmp = self.next_tmp();
                match op {
                    BinOp::Add => {
                        let _ = writeln!(self.body, "  {tmp} = fadd double {lv}, {rv}");
                    }
                    BinOp::Sub => {
                        let _ = writeln!(self.body, "  {tmp} = fsub double {lv}, {rv}");
                    }
                    BinOp::Mul => {
                        let _ = writeln!(self.body, "  {tmp} = fmul double {lv}, {rv}");
                    }
                    BinOp::Div => {
                        let _ = writeln!(self.body, "  {tmp} = fdiv double {lv}, {rv}");
                    }
                    BinOp::Mod => {
                        let _ = writeln!(self.body, "  {tmp} = frem double {lv}, {rv}");
                    }
                    BinOp::Pow => {
                        let _ = writeln!(self.body, "  {tmp} = fmul double {lv}, {rv}");
                    }
                    _ => {
                        let b = self.emit_expr_bool(expr);
                        let _ = writeln!(self.body, "  {tmp} = uitofp i1 {b} to double");
                    }
                }
                tmp
            }
            Expr::Member { object, name } if name == "NaN" => {
                let v = self.emit_expr_double(object);
                let cmp = self.next_tmp();
                let tmp = self.next_tmp();
                let _ = writeln!(self.body, "  {cmp} = fcmp uno double {v}, {v}");
                let _ = writeln!(self.body, "  {tmp} = uitofp i1 {cmp} to double");
                tmp
            }
            Expr::Call { callee, args, .. } => {
                if let Expr::Ident(fn_name) = callee.as_ref() {
                    if fn_name == "random" {
                        self.needs_random = true;
                        let lo = args
                            .first()
                            .map(|a| self.emit_expr_double(&a.value))
                            .unwrap_or_else(|| "0.000000e+00".to_string());
                        let hi = args
                            .get(1)
                            .map(|a| self.emit_expr_double(&a.value))
                            .unwrap_or_else(|| "1.000000e+00".to_string());
                        let tmp = self.next_tmp();
                        let _ = writeln!(
                            self.body,
                            "  {tmp} = call double @zeng_random_range(double {lo}, double {hi})"
                        );
                        return tmp;
                    }
                    if let Some((sym, _)) = self.user_funcs.get(fn_name).cloned() {
                        let mut arg_vals = Vec::new();
                        for a in args {
                            let v = self.emit_expr_double(&a.value);
                            arg_vals.push(format!("double {v}"));
                        }
                        let tmp = self.next_tmp();
                        let _ = writeln!(
                            self.body,
                            "  {tmp} = call double @{sym}({})",
                            arg_vals.join(", ")
                        );
                        return tmp;
                    }
                }
                if let Expr::Member { object, name } = callee.as_ref() {
                    if name == "length" {
                        if let Expr::Ident(list_name) = object.as_ref() {
                            if let Some(slot) = self.lists.get(list_name).cloned() {
                                self.needs_list = true;
                                let tmp = self.next_tmp();
                                let _ = writeln!(
                                    self.body,
                                    "  {tmp} = call double @zeng_list_len(ptr {slot})"
                                );
                                return tmp;
                            }
                        }
                    }
                }
                "0.000000e+00".to_string()
            }
            _ => "0.000000e+00".to_string(),
        }
    }

    fn emit_expr_bool(&mut self, expr: &Expr) -> String {
        match expr {
            Expr::Bool(b) => (if *b { "true" } else { "false" }).to_string(),
            Expr::Member { object, name } if name == "NaN" => {
                let v = self.emit_expr_double(object);
                let tmp = self.next_tmp();
                let _ = writeln!(self.body, "  {tmp} = fcmp uno double {v}, {v}");
                tmp
            }
            Expr::Unary {
                op: UnaryOp::Not,
                operand,
            } => {
                let b = self.emit_expr_bool(operand);
                let tmp = self.next_tmp();
                let _ = writeln!(self.body, "  {tmp} = xor i1 {b}, true");
                tmp
            }
            Expr::Binary { left, op, right } => match op {
                BinOp::And => {
                    let lb = self.emit_expr_bool(left);
                    let rb = self.emit_expr_bool(right);
                    let tmp = self.next_tmp();
                    let _ = writeln!(self.body, "  {tmp} = and i1 {lb}, {rb}");
                    tmp
                }
                BinOp::Or => {
                    let lb = self.emit_expr_bool(left);
                    let rb = self.emit_expr_bool(right);
                    let tmp = self.next_tmp();
                    let _ = writeln!(self.body, "  {tmp} = or i1 {lb}, {rb}");
                    tmp
                }
                BinOp::Eq | BinOp::NotEq | BinOp::Lt | BinOp::LtEq | BinOp::Gt | BinOp::GtEq => {
                    let lv = self.emit_expr_double(left);
                    let rv = self.emit_expr_double(right);
                    let pred = match op {
                        BinOp::Eq => "oeq",
                        BinOp::NotEq => "one",
                        BinOp::Lt => "olt",
                        BinOp::LtEq => "ole",
                        BinOp::Gt => "ogt",
                        BinOp::GtEq => "oge",
                        _ => unreachable!(),
                    };
                    let tmp = self.next_tmp();
                    let _ = writeln!(self.body, "  {tmp} = fcmp {pred} double {lv}, {rv}");
                    tmp
                }
                _ => {
                    let v = self.emit_expr_double(expr);
                    let tmp = self.next_tmp();
                    let _ = writeln!(self.body, "  {tmp} = fcmp one double {v}, 0.000000e+00");
                    tmp
                }
            },
            _ => {
                let v = self.emit_expr_double(expr);
                let tmp = self.next_tmp();
                let _ = writeln!(self.body, "  {tmp} = fcmp one double {v}, 0.000000e+00");
                tmp
            }
        }
    }

    fn emit_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::VarDecl { name, init, .. } => {
                let slot = self.ensure_var(name);
                if let Some(expr) = init {
                    let val = self.emit_expr_double(expr);
                    let _ = writeln!(self.body, "  store double {val}, ptr {slot}, align 8");
                }
            }
            Stmt::ListDecl { name, .. } => {
                self.needs_list = true;
                let slot = format!("%list_{}", self.list_order.len());
                let _ = writeln!(
                    self.entry_allocas,
                    "  {slot} = alloca %struct.ZengList, align 8"
                );
                let _ = writeln!(
                    self.entry_allocas,
                    "  store %struct.ZengList zeroinitializer, ptr {slot}, align 8"
                );
                self.lists.insert(name.clone(), slot.clone());
                self.list_order.push(slot);
            }
            Stmt::FuncDecl {
                name,
                params,
                body,
                ..
            } => {
                let sym = self
                    .user_funcs
                    .get(name)
                    .map(|(s, _)| s.clone())
                    .unwrap_or_else(|| Self::mangle_fn_name(name));
                let saved_allocas = std::mem::take(&mut self.entry_allocas);
                let saved_body = std::mem::take(&mut self.body);
                let saved_vars = std::mem::take(&mut self.vars);
                let saved_loops = std::mem::take(&mut self.loop_stack);
                let saved_tmp = self.tmp_count;
                let saved_lbl = self.lbl_count;
                self.tmp_count = 0;
                self.lbl_count = 0;

                let mut param_sig = Vec::new();
                for (pname, _, _) in params {
                    let arg_name = if pname.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                        format!("%{pname}")
                    } else {
                        format!("%arg_{}", self.vars.len())
                    };
                    param_sig.push(format!("double {arg_name}"));
                    let slot = format!("%slot_{}", self.vars.len());
                    let _ = writeln!(self.entry_allocas, "  {slot} = alloca double, align 8");
                    let _ = writeln!(
                        self.entry_allocas,
                        "  store double {arg_name}, ptr {slot}, align 8"
                    );
                    self.vars.insert(pname.clone(), slot);
                }

                let mut has_return = false;
                for s in body {
                    if matches!(s, Stmt::Return(_, _)) {
                        has_return = true;
                    }
                    self.emit_stmt(s);
                }
                if !has_return {
                    let _ = writeln!(self.body, "  ret double 0.000000e+00");
                }

                let _ = writeln!(
                    self.funcs_ir,
                    "define double @{sym}({}) {{",
                    param_sig.join(", ")
                );
                let _ = writeln!(self.funcs_ir, "entry:");
                self.funcs_ir.push_str(&self.entry_allocas);
                self.funcs_ir.push_str(&self.body);
                let _ = writeln!(self.funcs_ir, "}}");
                let _ = writeln!(self.funcs_ir);

                self.entry_allocas = saved_allocas;
                self.body = saved_body;
                self.vars = saved_vars;
                self.loop_stack = saved_loops;
                self.tmp_count = saved_tmp;
                self.lbl_count = saved_lbl;
            }
            Stmt::Assign {
                name, op, value, ..
            } => {
                let slot = self.ensure_var(name);
                let rhs = self.emit_expr_double(value);
                let final_val = match op {
                    AssignOp::Assign => rhs,
                    AssignOp::AddAssign => {
                        let cur = self.next_tmp();
                        let res = self.next_tmp();
                        let _ = writeln!(self.body, "  {cur} = load double, ptr {slot}, align 8");
                        let _ = writeln!(self.body, "  {res} = fadd double {cur}, {rhs}");
                        res
                    }
                    AssignOp::SubAssign => {
                        let cur = self.next_tmp();
                        let res = self.next_tmp();
                        let _ = writeln!(self.body, "  {cur} = load double, ptr {slot}, align 8");
                        let _ = writeln!(self.body, "  {res} = fsub double {cur}, {rhs}");
                        res
                    }
                    AssignOp::MulAssign => {
                        let cur = self.next_tmp();
                        let res = self.next_tmp();
                        let _ = writeln!(self.body, "  {cur} = load double, ptr {slot}, align 8");
                        let _ = writeln!(self.body, "  {res} = fmul double {cur}, {rhs}");
                        res
                    }
                    AssignOp::DivAssign => {
                        let cur = self.next_tmp();
                        let res = self.next_tmp();
                        let _ = writeln!(self.body, "  {cur} = load double, ptr {slot}, align 8");
                        let _ = writeln!(self.body, "  {res} = fdiv double {cur}, {rhs}");
                        res
                    }
                    AssignOp::ModAssign => {
                        let cur = self.next_tmp();
                        let res = self.next_tmp();
                        let _ = writeln!(self.body, "  {cur} = load double, ptr {slot}, align 8");
                        let _ = writeln!(self.body, "  {res} = frem double {cur}, {rhs}");
                        res
                    }
                };
                let _ = writeln!(self.body, "  store double {final_val}, ptr {slot}, align 8");
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let cond_val = self.emit_expr_bool(cond);
                let then_lbl = self.next_label("if.then");
                let else_lbl = self.next_label("if.else");
                let end_lbl = self.next_label("if.end");
                let _ = writeln!(
                    self.body,
                    "  br i1 {cond_val}, label %{then_lbl}, label %{}",
                    if else_body.is_empty() {
                        &end_lbl
                    } else {
                        &else_lbl
                    }
                );
                let _ = writeln!(self.body, "{then_lbl}:");
                for s in then_body {
                    self.emit_stmt(s);
                }
                let _ = writeln!(self.body, "  br label %{end_lbl}");
                if !else_body.is_empty() {
                    let _ = writeln!(self.body, "{else_lbl}:");
                    for s in else_body {
                        self.emit_stmt(s);
                    }
                    let _ = writeln!(self.body, "  br label %{end_lbl}");
                }
                let _ = writeln!(self.body, "{end_lbl}:");
            }
            Stmt::ForRange {
                var,
                start,
                end,
                step,
                body,
                ..
            } => {
                let slot = self.ensure_var(var);
                let start_v = self.emit_expr_double(start);
                let end_v = self.emit_expr_double(end);
                let step_v = self.emit_expr_double(step);
                let cond_lbl = self.next_label("for.cond");
                let body_lbl = self.next_label("for.body");
                let step_lbl = self.next_label("for.step");
                let end_lbl = self.next_label("for.end");

                let _ = writeln!(self.body, "  store double {start_v}, ptr {slot}, align 8");
                let _ = writeln!(self.body, "  br label %{cond_lbl}");
                let _ = writeln!(self.body, "{cond_lbl}:");
                let cur = self.next_tmp();
                let _ = writeln!(self.body, "  {cur} = load double, ptr {slot}, align 8");
                let is_neg = matches!(step, Expr::Unary { op: UnaryOp::Neg, .. })
                    || matches!(step, Expr::Number(v, _) if *v < 0.0);
                let cmp = self.next_tmp();
                let pred = if is_neg { "oge" } else { "ole" };
                let _ = writeln!(self.body, "  {cmp} = fcmp {pred} double {cur}, {end_v}");
                let _ = writeln!(
                    self.body,
                    "  br i1 {cmp}, label %{body_lbl}, label %{end_lbl}"
                );

                let _ = writeln!(self.body, "{body_lbl}:");
                self.loop_stack.push((step_lbl.clone(), end_lbl.clone()));
                for s in body {
                    self.emit_stmt(s);
                }
                self.loop_stack.pop();
                let _ = writeln!(self.body, "  br label %{step_lbl}");

                let _ = writeln!(self.body, "{step_lbl}:");
                let cur2 = self.next_tmp();
                let next = self.next_tmp();
                let _ = writeln!(self.body, "  {cur2} = load double, ptr {slot}, align 8");
                let _ = writeln!(self.body, "  {next} = fadd double {cur2}, {step_v}");
                let _ = writeln!(self.body, "  store double {next}, ptr {slot}, align 8");
                let _ = writeln!(self.body, "  br label %{cond_lbl}");

                let _ = writeln!(self.body, "{end_lbl}:");
            }
            Stmt::Loop { body, .. } => {
                let body_lbl = self.next_label("loop.body");
                let end_lbl = self.next_label("loop.end");
                let _ = writeln!(self.body, "  br label %{body_lbl}");
                let _ = writeln!(self.body, "{body_lbl}:");
                self.loop_stack.push((body_lbl.clone(), end_lbl.clone()));
                for s in body {
                    self.emit_stmt(s);
                }
                self.loop_stack.pop();
                let _ = writeln!(self.body, "  br label %{body_lbl}");
                let _ = writeln!(self.body, "{end_lbl}:");
            }
            Stmt::While { cond, body, .. } => {
                let cond_lbl = self.next_label("while.cond");
                let body_lbl = self.next_label("while.body");
                let end_lbl = self.next_label("while.end");
                let _ = writeln!(self.body, "  br label %{cond_lbl}");
                let _ = writeln!(self.body, "{cond_lbl}:");
                let c = self.emit_expr_bool(cond);
                let _ = writeln!(self.body, "  br i1 {c}, label %{body_lbl}, label %{end_lbl}");
                let _ = writeln!(self.body, "{body_lbl}:");
                self.loop_stack.push((cond_lbl.clone(), end_lbl.clone()));
                for s in body {
                    self.emit_stmt(s);
                }
                self.loop_stack.pop();
                let _ = writeln!(self.body, "  br label %{cond_lbl}");
                let _ = writeln!(self.body, "{end_lbl}:");
            }
            Stmt::Break(_) => {
                if let Some((_, brk)) = self.loop_stack.last().cloned() {
                    let _ = writeln!(self.body, "  br label %{brk}");
                    let dead = self.next_label("after.break");
                    let _ = writeln!(self.body, "{dead}:");
                }
            }
            Stmt::Continue(_) => {
                if let Some((cont, _)) = self.loop_stack.last().cloned() {
                    let _ = writeln!(self.body, "  br label %{cont}");
                    let dead = self.next_label("after.continue");
                    let _ = writeln!(self.body, "{dead}:");
                }
            }
            Stmt::Expr(Expr::Call { callee, args, .. }, _) => {
                if matches!(callee.as_ref(), Expr::Ident(n) if n == "print") {
                    self.needs_printf = true;
                    let raw = match args.first().map(|a| &a.value) {
                        Some(Expr::Str(s)) => s.clone(),
                        _ => String::new(),
                    };
                    let parts = Self::split_interpolation(&raw);
                    let mut fmt = String::new();
                    let mut fmt_args: Vec<String> = Vec::new();
                    for (is_expr, seg) in parts {
                        if is_expr {
                            if let Some(expr) = Self::parse_interp_expr(&seg) {
                                let v = self.emit_expr_double(&expr);
                                fmt.push_str("%g");
                                fmt_args.push(format!("double {v}"));
                            } else {
                                fmt.push('{');
                                fmt.push_str(&seg.replace('%', "%%"));
                                fmt.push('}');
                            }
                        } else {
                            fmt.push_str(&seg.replace('%', "%%"));
                        }
                    }
                    fmt.push('\n');
                    let (gname, len) = self.add_string_global(&fmt);
                    let ptr_tmp = self.next_tmp();
                    let call_tmp = self.next_tmp();
                    let _ = writeln!(
                        self.body,
                        "  {ptr_tmp} = getelementptr inbounds [{len} x i8], ptr {gname}, i64 0, i64 0"
                    );
                    if fmt_args.is_empty() {
                        let _ = writeln!(
                            self.body,
                            "  {call_tmp} = call i32 (ptr, ...) @printf(ptr {ptr_tmp})"
                        );
                    } else {
                        let _ = writeln!(
                            self.body,
                            "  {call_tmp} = call i32 (ptr, ...) @printf(ptr {ptr_tmp}, {})",
                            fmt_args.join(", ")
                        );
                    }
                } else if matches!(callee.as_ref(), Expr::Ident(n) if n == "input") {
                    self.needs_input = true;
                    let mut prompt = String::new();
                    let mut bind_var: Option<String> = None;
                    for a in args {
                        match a.name.as_deref() {
                            Some("placeholder") => {
                                if let Expr::Str(s) = &a.value {
                                    prompt = s.clone();
                                }
                            }
                            Some("bind") => {
                                if let Expr::Ident(vname) = &a.value {
                                    bind_var = Some(vname.clone());
                                }
                            }
                            None => {
                                if prompt.is_empty() {
                                    if let Expr::Str(s) = &a.value {
                                        prompt = s.clone();
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    let (gname, len) = self.add_string_global(&prompt);
                    let ptr_tmp = self.next_tmp();
                    let val_tmp = self.next_tmp();
                    let _ = writeln!(
                        self.body,
                        "  {ptr_tmp} = getelementptr inbounds [{len} x i8], ptr {gname}, i64 0, i64 0"
                    );
                    let _ = writeln!(
                        self.body,
                        "  {val_tmp} = call double @zeng_input_num(ptr {ptr_tmp})"
                    );
                    if let Some(vname) = bind_var {
                        let slot = self.ensure_var(&vname);
                        let _ = writeln!(
                            self.body,
                            "  store double {val_tmp}, ptr {slot}, align 8"
                        );
                    }
                } else if let Expr::Member { object, name } = callee.as_ref() {
                    if name == "add" {
                        if let Expr::Ident(list_name) = object.as_ref() {
                            if let Some(slot) = self.lists.get(list_name).cloned() {
                                self.needs_list = true;
                                let v = args
                                    .first()
                                    .map(|a| self.emit_expr_double(&a.value))
                                    .unwrap_or_else(|| "0.000000e+00".to_string());
                                let _ = writeln!(
                                    self.body,
                                    "  call void @zeng_list_add_f64(ptr {slot}, double {v})"
                                );
                            }
                        }
                    }
                }
            }
            Stmt::Return(expr_opt, _) => {
                if let Some(expr) = expr_opt {
                    let v = self.emit_expr_double(expr);
                    let _ = writeln!(self.body, "  ret double {v}");
                } else {
                    let _ = writeln!(self.body, "  ret double 0.000000e+00");
                }
            }
            Stmt::Route { method, path, .. } => {
                self.needs_printf = true;
                let msg = format!("[Zscript] registered {method} {path}\n");
                let (gname, len) = self.add_string_global(&msg);
                let ptr_tmp = self.next_tmp();
                let call_tmp = self.next_tmp();
                let _ = writeln!(
                    self.body,
                    "  {ptr_tmp} = getelementptr inbounds [{len} x i8], ptr {gname}, i64 0, i64 0"
                );
                let _ = writeln!(
                    self.body,
                    "  {call_tmp} = call i32 (ptr, ...) @printf(ptr {ptr_tmp})"
                );
            }
            Stmt::WindowDecl { .. }
            | Stmt::StageDecl { .. }
            | Stmt::Ext { .. }
            | Stmt::MapDecl { .. }
            | Stmt::TypeDecl { .. }
            | Stmt::EnumDecl { .. }
            | Stmt::ChainIndexAssign { .. }
            | Stmt::ChainFieldAssign { .. }
            | Stmt::Use { .. }
            | Stmt::Pub(_)
            | Stmt::ExtendDecl { .. }
            | Stmt::FieldAssign { .. }
            | Stmt::Match { .. }
            | Stmt::IndexAssign { .. }
            | Stmt::ForIn { .. }
            | Stmt::ComponentDecl { .. }
            | Stmt::Computed { .. }
            | Stmt::Watch { .. }
            | Stmt::OnMount { .. }
            | Stmt::WsDecl { .. }
            | Stmt::ServerConfig { .. }
            | Stmt::StaticMount { .. }
            | Stmt::BeforeHook { .. }
            | Stmt::TryCatch { .. }
            | Stmt::Throw { .. }
            | Stmt::TimerHook { .. }
            | Stmt::Expr(_, _) => {}
        }
    }

    fn finish(self, target: TargetPlatform) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "; Generated by zeng v0.1.0 (Zheng / .bag)");
        let _ = writeln!(out, "target triple = \"{}\"", target.triple());
        let _ = writeln!(out);
        if self.needs_list {
            let _ = writeln!(out, "%struct.ZengList = type {{ ptr, i64, i64 }}");
            let _ = writeln!(out);
        }
        if !self.globals.is_empty() {
            out.push_str(&self.globals);
            let _ = writeln!(out);
        }
        let mut declared = false;
        if self.needs_printf {
            let _ = writeln!(out, "declare i32 @printf(ptr, ...)");
            declared = true;
        }
        if self.needs_random {
            let _ = writeln!(out, "declare double @zeng_random_range(double, double)");
            declared = true;
        }
        if self.needs_input {
            let _ = writeln!(out, "declare double @zeng_input_num(ptr)");
            declared = true;
        }
        if self.needs_list {
            let _ = writeln!(out, "declare void @zeng_list_add_f64(ptr, double)");
            let _ = writeln!(out, "declare double @zeng_list_len(ptr)");
            let _ = writeln!(out, "declare void @zeng_list_free(ptr)");
            declared = true;
        }
        if declared {
            let _ = writeln!(out);
        }
        if !self.funcs_ir.is_empty() {
            out.push_str(&self.funcs_ir);
        }
        let _ = writeln!(out, "define i32 @main() {{");
        let _ = writeln!(out, "entry:");
        out.push_str(&self.entry_allocas);
        out.push_str(&self.body);
        for slot in &self.list_order {
            let _ = writeln!(out, "  call void @zeng_list_free(ptr {slot})");
        }
        let _ = writeln!(out, "  ret i32 0");
        let _ = writeln!(out, "}}");
        out
    }
}

pub fn emit_llvm_ir(program: &Program, target: TargetPlatform) -> String {
    let mut emitter = LlvmEmitter::new();
    for stmt in &program.stmts {
        if let Stmt::FuncDecl { name, params, .. } = stmt {
            let sym = LlvmEmitter::mangle_fn_name(name);
            emitter.user_funcs.insert(name.clone(), (sym, params.len()));
        }
    }
    for stmt in &program.stmts {
        emitter.emit_stmt(stmt);
    }
    emitter.finish(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checker::check;
    use crate::lexer::tokenize;
    use crate::parser::parse;

    fn compile_ir(src: &str) -> String {
        let tokens = tokenize(src).expect("lex ok");
        let prog = parse(&tokens).expect("parse ok");
        check(&prog).expect("check ok");
        emit_llvm_ir(&prog, TargetPlatform::from_doctype(prog.doc_type))
    }

    #[test]
    fn emits_windows_opaque_ptr_ir_with_for_and_nan() {
        let src = r#"<!DOCTYPE app.windows>
const MAX:num = 5
var temp:num = 0
print("你好，臻！")
for step in 1, MAX, 1:
	print("step")
if temp.NaN {
	print("nan")
}
"#;
        let ir = compile_ir(src);
        assert!(ir.contains("target triple = \"x86_64-pc-windows-msvc\""));
        assert!(ir.contains("define i32 @main()"));
        assert!(ir.contains("declare i32 @printf(ptr, ...)"));
        assert!(ir.contains("fcmp uno double"));
        assert!(ir.contains("5.000000e+00"));
        assert!(ir.contains("1.000000e+00"));
        assert!(ir.contains("ret i32 0"));
        assert!(ir.contains("\\E4\\BD\\A0\\E5\\A5\\BD")); // "你好" UTF-8 escaped
    }

    #[test]
    fn emits_user_func_and_print_interpolation() {
        let src = r#"<!DOCTYPE app.windows>
func add(a:num, b:num):num {
	return a + b
}
var res:num = add(3, 4)
print("結果={res}")
"#;
        let ir = compile_ir(src);
        assert!(ir.contains("define double @zeng_fn_add(double %a, double %b)"));
        assert!(ir.contains("call double @zeng_fn_add("));
        assert!(ir.contains("%g"));
        assert!(ir.contains("double %"));
    }

    #[test]
    fn emits_full_guess_number_ir() {
        let src = r#"<!DOCTYPE app.windows>
var rnum:num = random(1, 100)
list guess:num
var temp:num
loop:
	input(placeholder = "請輸入數字(1~100)：", bind = temp)
	if temp.NaN {
		print("你輸入的不是數字，請重新輸入")
		continue
	}
	guess.add(temp)
	if temp == rnum {
		break
	}
print("答案是{rnum}，你猜了{guess.length()}次")
"#;
        let ir = compile_ir(src);
        assert!(ir.contains("%struct.ZengList = type { ptr, i64, i64 }"));
        assert!(ir.contains("declare double @zeng_random_range(double, double)"));
        assert!(ir.contains("declare double @zeng_input_num(ptr)"));
        assert!(ir.contains("declare void @zeng_list_add_f64(ptr, double)"));
        assert!(ir.contains("declare double @zeng_list_len(ptr)"));
        assert!(ir.contains("declare void @zeng_list_free(ptr)"));
        assert!(ir.contains("fcmp uno double"));
    }
}
