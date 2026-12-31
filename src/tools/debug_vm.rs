use crate::ast::{AssignOp, BinOp, Expr, Program, Stmt, UnaryOp};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone)]
pub enum DbgVal {
    Num(f64),
    Text(String),
    Bool(bool),
    Null,
    List(Vec<DbgVal>),
    Map(HashMap<String, DbgVal>),
    Struct(String, HashMap<String, DbgVal>),
}

impl DbgVal {
    pub fn display(&self) -> String {
        match self {
            DbgVal::Num(n) => crate::runtime::format_num(*n),
            DbgVal::Text(s) => s.clone(),
            DbgVal::Bool(b) => if *b { "true" } else { "false" }.to_string(),
            DbgVal::Null => "null".to_string(),
            DbgVal::List(vs) => {
                let ps: Vec<String> = vs.iter().map(DbgVal::display).collect();
                format!("[{}]", ps.join(", "))
            }
            DbgVal::Map(m) => {
                let ps: Vec<String> = m.iter().map(|(k, v)| format!("\"{k}\": {}", v.display())).collect();
                format!("{{{}}}", ps.join(", "))
            }
            DbgVal::Struct(name, fs) => {
                let ps: Vec<String> = fs.iter().map(|(k, v)| format!("{k}={}", v.display())).collect();
                format!("{name}({})", ps.join(", "))
            }
        }
    }

    pub fn type_name(&self) -> &'static str {
        match self {
            DbgVal::Num(_) => "num",
            DbgVal::Text(_) => "text",
            DbgVal::Bool(_) => "bool",
            DbgVal::Null => "null",
            DbgVal::List(_) => "list",
            DbgVal::Map(_) => "map",
            DbgVal::Struct(_, _) => "type",
        }
    }

    pub fn as_f64(&self) -> f64 {
        match self {
            DbgVal::Num(n) => *n,
            DbgVal::Bool(b) => if *b { 1.0 } else { 0.0 },
            DbgVal::Text(s) => s.parse::<f64>().unwrap_or(0.0),
            _ => 0.0,
        }
    }

    pub fn is_truthy(&self) -> bool {
        match self {
            DbgVal::Bool(b) => *b,
            DbgVal::Num(n) => *n != 0.0 && !n.is_nan(),
            DbgVal::Text(s) => !s.is_empty(),
            DbgVal::Null => false,
            _ => true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FrameInfo {
    pub id: usize,
    pub name: String,
    pub file: String,
    pub line: usize,
    pub locals: HashMap<String, DbgVal>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopReason {
    Entry,
    Breakpoint,
    Step,
    Terminated,
}

#[derive(Debug, Clone, Copy)]
pub enum StepMode {
    Continue,
    StepOver(usize),
    StepIn,
    StepOut(usize),
}

#[derive(Clone)]
struct ExecFrame {
    name: String,
    file: String,
    stmts: Vec<Stmt>,
    pc: usize,
    locals: HashMap<String, DbgVal>,
    line: usize,
    is_loop: bool,
    loop_cond: Option<Expr>,
}

pub struct DebugVm {
    pub file: String,
    funcs: HashMap<String, (Vec<String>, Vec<Stmt>)>,
    stack: Vec<ExecFrame>,
    pub breakpoints: HashMap<String, HashSet<usize>>,
    pub outputs: Vec<String>,
    pub finished: bool,
    last_return: Option<DbgVal>,
}

impl DebugVm {
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let src = std::fs::read_to_string(path).map_err(|e| format!("Failed to read '{}': {e}", path.display()))?;
        let (prog, _) = crate::parse_and_check_with_file(&src, path).map_err(|e| e.join("\n"))?;
        Ok(Self::from_program(&prog, &path.to_string_lossy()))
    }

    pub fn from_program(prog: &Program, file: &str) -> Self {
        let mut funcs = HashMap::new();
        for s in &prog.stmts {
            if let Stmt::FuncDecl { name, params, body, .. } = s {
                let pnames: Vec<String> = params.iter().map(|(n, _, _)| n.clone()).collect();
                funcs.insert(name.clone(), (pnames, body.clone()));
            }
        }
        let main_frame = ExecFrame {
            name: "<main>".to_string(),
            file: file.to_string(),
            stmts: prog.stmts.clone(),
            pc: 0,
            locals: HashMap::new(),
            line: 1,
            is_loop: false,
            loop_cond: None,
        };
        Self {
            file: file.to_string(),
            funcs,
            stack: vec![main_frame],
            breakpoints: HashMap::new(),
            outputs: Vec::new(),
            finished: false,
            last_return: None,
        }
    }

    pub fn set_breakpoints(&mut self, file: &str, lines: Vec<usize>) {
        self.breakpoints.insert(file.to_string(), lines.into_iter().collect());
    }

    pub fn frames(&self) -> Vec<FrameInfo> {
        self.stack
            .iter()
            .enumerate()
            .rev()
            .map(|(i, f)| FrameInfo {
                id: i + 1,
                name: f.name.clone(),
                file: f.file.clone(),
                line: f.line,
                locals: f.locals.clone(),
            })
            .collect()
    }

    pub fn stack_depth(&self) -> usize {
        self.stack.len()
    }

    fn hits_breakpoint(&self, file: &str, line: usize) -> bool {
        if let Some(set) = self.breakpoints.get(file) {
            if set.contains(&line) {
                return true;
            }
        }
        let norm = file.replace('\\', "/");
        for (k, set) in &self.breakpoints {
            if k.replace('\\', "/") == norm && set.contains(&line) {
                return true;
            }
        }
        false
    }

    fn stmt_line(s: &Stmt) -> usize {
        match s {
            Stmt::VarDecl { span, .. }
            | Stmt::ListDecl { span, .. }
            | Stmt::MapDecl { span, .. }
            | Stmt::Assign { span, .. }
            | Stmt::If { span, .. }
            | Stmt::While { span, .. }
            | Stmt::ForRange { span, .. }
            | Stmt::ForIn { span, .. }
            | Stmt::Return(_, span)
            | Stmt::Expr(_, span) => span.line,
            _ => 0,
        }
    }

    pub fn run_until_stop(&mut self, mode: StepMode) -> StopReason {
        let mut stepped = false;
        loop {
            while let Some(top) = self.stack.last() {
                if top.pc >= top.stmts.len() {
                    if top.is_loop {
                        let cond = top.loop_cond.clone();
                        let still = cond.map(|c| self.eval_expr(&c).is_truthy()).unwrap_or(true);
                        if still {
                            if let Some(f) = self.stack.last_mut() {
                                f.pc = 0;
                            }
                            continue;
                        }
                    }
                    self.stack.pop();
                    if self.stack.is_empty() {
                        self.finished = true;
                        return StopReason::Terminated;
                    }
                } else {
                    break;
                }
            }
            if self.stack.is_empty() {
                self.finished = true;
                return StopReason::Terminated;
            }

            let (stmt, file, depth) = {
                let top = self.stack.last().unwrap();
                (top.stmts[top.pc].clone(), top.file.clone(), self.stack.len())
            };
            let line = Self::stmt_line(&stmt);
            if line > 0 {
                if let Some(top) = self.stack.last_mut() {
                    top.line = line;
                }
            }

            let should_skip_decl = matches!(stmt, Stmt::FuncDecl { .. } | Stmt::TypeDecl { .. } | Stmt::EnumDecl { .. } | Stmt::Ext { .. } | Stmt::Use { .. });
            if !should_skip_decl && line > 0 {
                if stepped {
                    let hit_bp = self.hits_breakpoint(&file, line);
                    let hit_step = match mode {
                        StepMode::Continue => false,
                        StepMode::StepIn => true,
                        StepMode::StepOver(d) => depth <= d,
                        StepMode::StepOut(d) => depth < d,
                    };
                    if hit_bp || hit_step {
                        return if hit_bp { StopReason::Breakpoint } else { StopReason::Step };
                    }
                } else if self.hits_breakpoint(&file, line) && matches!(mode, StepMode::Continue) {
                    // Already stopped on this line last pause; execute once before checking again
                }
            }

            if let Some(top) = self.stack.last_mut() {
                top.pc += 1;
            }
            stepped = true;
            self.exec_stmt(&stmt);
        }
    }

    fn exec_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::FuncDecl { .. } | Stmt::TypeDecl { .. } | Stmt::EnumDecl { .. } | Stmt::Ext { .. } | Stmt::Use { .. } => {}
            Stmt::VarDecl { name, init, .. } => {
                let val = init.as_ref().map(|e| self.eval_expr(e)).unwrap_or(DbgVal::Null);
                self.set_local(name, val);
            }
            Stmt::ListDecl { name, init, .. } => {
                let vs: Vec<DbgVal> = init.iter().map(|e| self.eval_expr(e)).collect();
                self.set_local(name, DbgVal::List(vs));
            }
            Stmt::Assign { name, op, value, .. } => {
                let rhs = self.eval_expr(value);
                let cur = self.get_var(name).unwrap_or(DbgVal::Num(0.0));
                let next = match op {
                    AssignOp::Assign => rhs,
                    AssignOp::AddAssign => match (cur, rhs) {
                        (DbgVal::Text(a), b) => DbgVal::Text(format!("{a}{}", b.display())),
                        (a, b) => DbgVal::Num(a.as_f64() + b.as_f64()),
                    },
                    AssignOp::SubAssign => DbgVal::Num(cur.as_f64() - rhs.as_f64()),
                    AssignOp::MulAssign => DbgVal::Num(cur.as_f64() * rhs.as_f64()),
                    AssignOp::DivAssign => DbgVal::Num(cur.as_f64() / rhs.as_f64()),
                    AssignOp::ModAssign => DbgVal::Num(cur.as_f64() % rhs.as_f64()),
                };
                self.set_local(name, next);
            }
            Stmt::If { cond, then_body, else_body, .. } => {
                let branch = if self.eval_expr(cond).is_truthy() { then_body } else { else_body };
                if !branch.is_empty() {
                    let parent_locals = self.stack.last().map(|f| f.locals.clone()).unwrap_or_default();
                    let cur_file = self.file.clone();
                    let line = self.stack.last().map(|f| f.line).unwrap_or(1);
                    self.stack.push(ExecFrame {
                        name: "<if>".to_string(),
                        file: cur_file,
                        stmts: branch.clone(),
                        pc: 0,
                        locals: parent_locals,
                        line,
                        is_loop: false,
                        loop_cond: None,
                    });
                }
            }
            Stmt::While { cond, body, .. } => {
                if self.eval_expr(cond).is_truthy() {
                    let parent_locals = self.stack.last().map(|f| f.locals.clone()).unwrap_or_default();
                    let cur_file = self.file.clone();
                    let line = self.stack.last().map(|f| f.line).unwrap_or(1);
                    self.stack.push(ExecFrame {
                        name: "<while>".to_string(),
                        file: cur_file,
                        stmts: body.clone(),
                        pc: 0,
                        locals: parent_locals,
                        line,
                        is_loop: true,
                        loop_cond: Some(cond.clone()),
                    });
                }
            }
            Stmt::Return(expr_opt, _) => {
                let val = expr_opt.as_ref().map(|e| self.eval_expr(e)).unwrap_or(DbgVal::Null);
                self.last_return = Some(val);
                // Pop until a real function frame is popped (or main)
                while let Some(f) = self.stack.pop() {
                    if !f.name.starts_with('<') || self.stack.is_empty() {
                        break;
                    }
                }
            }
            Stmt::Expr(e, _) => {
                let _ = self.eval_expr(e);
            }
            _ => {}
        }
    }

    fn set_local(&mut self, name: &str, val: DbgVal) {
        for f in self.stack.iter_mut().rev() {
            if f.locals.contains_key(name) {
                f.locals.insert(name.to_string(), val);
                return;
            }
            if !f.name.starts_with('<') {
                f.locals.insert(name.to_string(), val);
                return;
            }
        }
        if let Some(f) = self.stack.last_mut() {
            f.locals.insert(name.to_string(), val);
        }
    }

    fn get_var(&self, name: &str) -> Option<DbgVal> {
        for f in self.stack.iter().rev() {
            if let Some(v) = f.locals.get(name) {
                return Some(v.clone());
            }
            if !f.name.starts_with('<') {
                break;
            }
        }
        None
    }

    pub fn eval_expr_str(&mut self, src: &str) -> String {
        let wrapped = format!("<!DOCTYPE app.windows>\nvar __dbg = {src}\n");
        if let Ok(toks) = crate::lexer::tokenize(&wrapped) {
            if let Ok(prog) = crate::parser::parse(&toks) {
                if let Some(Stmt::VarDecl { init: Some(e), .. }) = prog.stmts.first() {
                    return self.eval_expr(e).display();
                }
            }
        }
        "<error>".to_string()
    }

    fn eval_expr(&mut self, expr: &Expr) -> DbgVal {
        match expr {
            Expr::Number(n, _) => DbgVal::Num(*n),
            Expr::Bool(b) => DbgVal::Bool(*b),
            Expr::Null | Expr::Undefined => DbgVal::Null,
            Expr::Str(s) => DbgVal::Text(self.interp_str(s)),
            Expr::Ident(n) => self.get_var(n).unwrap_or(DbgVal::Null),
            Expr::ListLiteral(items) => DbgVal::List(items.iter().map(|e| self.eval_expr(e)).collect()),
            Expr::Unary { op, operand } => {
                let v = self.eval_expr(operand);
                match op {
                    UnaryOp::Neg => DbgVal::Num(-v.as_f64()),
                    UnaryOp::Not => DbgVal::Bool(!v.is_truthy()),
                    UnaryOp::Fact => {
                        let n = v.as_f64().round().max(0.0) as u64;
                        let mut acc = 1.0;
                        for i in 2..=n.min(170) { acc *= i as f64; }
                        DbgVal::Num(acc)
                    }
                }
            }
            Expr::Binary { left, op, right } => {
                let l = self.eval_expr(left);
                let r = self.eval_expr(right);
                match op {
                    BinOp::Add => match (l, r) {
                        (DbgVal::Text(a), b) => DbgVal::Text(format!("{a}{}", b.display())),
                        (a, DbgVal::Text(b)) => DbgVal::Text(format!("{}{b}", a.display())),
                        (a, b) => DbgVal::Num(a.as_f64() + b.as_f64()),
                    },
                    BinOp::Sub => DbgVal::Num(l.as_f64() - r.as_f64()),
                    BinOp::Mul => DbgVal::Num(l.as_f64() * r.as_f64()),
                    BinOp::Div => DbgVal::Num(l.as_f64() / r.as_f64()),
                    BinOp::Mod => DbgVal::Num(l.as_f64() % r.as_f64()),
                    BinOp::Pow => DbgVal::Num(l.as_f64().powf(r.as_f64())),
                    BinOp::Eq => DbgVal::Bool(l.display() == r.display()),
                    BinOp::NotEq => DbgVal::Bool(l.display() != r.display()),
                    BinOp::Lt => DbgVal::Bool(l.as_f64() < r.as_f64()),
                    BinOp::LtEq => DbgVal::Bool(l.as_f64() <= r.as_f64()),
                    BinOp::Gt => DbgVal::Bool(l.as_f64() > r.as_f64()),
                    BinOp::GtEq => DbgVal::Bool(l.as_f64() >= r.as_f64()),
                    BinOp::And => DbgVal::Bool(l.is_truthy() && r.is_truthy()),
                    BinOp::Or => DbgVal::Bool(l.is_truthy() || r.is_truthy()),
                    BinOp::Coalesce => if matches!(l, DbgVal::Null) { r } else { l },
                }
            }
            Expr::Call { callee, args, .. } => {
                if let Expr::Ident(name) = callee.as_ref() {
                    let eval_args: Vec<DbgVal> = args.iter().map(|a| self.eval_expr(&a.value)).collect();
                    if name == "print" {
                        let line = eval_args.iter().map(DbgVal::display).collect::<Vec<_>>().join(" ");
                        self.outputs.push(line);
                        return DbgVal::Null;
                    }
                    if let Some((pnames, body)) = self.funcs.get(name).cloned() {
                        let mut locals = HashMap::new();
                        for (i, pn) in pnames.iter().enumerate() {
                            locals.insert(pn.clone(), eval_args.get(i).cloned().unwrap_or(DbgVal::Null));
                        }
                        self.last_return = None;
                        let target_depth = self.stack.len();
                        self.stack.push(ExecFrame {
                            name: name.clone(),
                            file: self.file.clone(),
                            stmts: body,
                            pc: 0,
                            locals,
                            line: 1,
                            is_loop: false,
                            loop_cond: None,
                        });
                        // Execute synchronously for expression calls inside eval/print
                        while self.stack.len() > target_depth {
                            let top_pc = self.stack.last().unwrap().pc;
                            let top_len = self.stack.last().unwrap().stmts.len();
                            if top_pc >= top_len {
                                self.stack.pop();
                                continue;
                            }
                            let s = self.stack.last().unwrap().stmts[top_pc].clone();
                            self.stack.last_mut().unwrap().pc += 1;
                            self.exec_stmt(&s);
                        }
                        return self.last_return.take().unwrap_or(DbgVal::Null);
                    }
                }
                DbgVal::Null
            }
            _ => DbgVal::Null,
        }
    }

    fn interp_str(&mut self, s: &str) -> String {
        if !s.contains('{') {
            return s.to_string();
        }
        let mut out = String::new();
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if c == '{' {
                let mut expr_s = String::new();
                let mut depth = 1;
                for ic in chars.by_ref() {
                    if ic == '{' { depth += 1; }
                    else if ic == '}' {
                        depth -= 1;
                        if depth == 0 { break; }
                    }
                    expr_s.push(ic);
                }
                out.push_str(&self.eval_expr_str(expr_s.trim()));
            } else {
                out.push(c);
            }
        }
        out
    }
}
