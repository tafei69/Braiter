use crate::ast::{AssignOp, BinOp, EnumVariant, Expr, MatchPattern, Program, Stmt, TypeName, UnaryOp};
use crate::runtime;
use crate::token::DocType;
use cranelift_codegen::ir::condcodes::FloatCC;
use cranelift_codegen::ir::{types, AbiParam, FuncRef, InstBuilder, Signature, Type, Value};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{DataDescription, FuncId, Linkage, Module};
use std::collections::{HashMap, HashSet};
use std::mem;

#[derive(Clone)]
struct RuntimeFuncs {
    print_str: FuncId,
    print_num: FuncId,
    println: FuncId,
    random_range: FuncId,
    input_num: FuncId,
    list_new: FuncId,
    list_add: FuncId,
    list_len: FuncId,
    list_free: FuncId,
    list_get: FuncId,
    list_set: FuncId,
    str_from_utf8: FuncId,
    print_str_handle: FuncId,
    str_free: FuncId,
    str_concat: FuncId,
    str_eq: FuncId,
    str_len: FuncId,
    str_upper: FuncId,
    str_lower: FuncId,
    str_contains: FuncId,
    http_clear: FuncId,
    http_register: FuncId,
    http_serve: FuncId,
    fmod: FuncId,
    math_sqrt: FuncId,
    math_abs: FuncId,
    math_floor: FuncId,
    math_ceil: FuncId,
    math_pow: FuncId,
    math_max: FuncId,
    math_min: FuncId,
    fs_write_text: FuncId,
    fs_read_text: FuncId,
    time_now: FuncId,
    struct_new: FuncId,
    struct_get: FuncId,
    struct_set: FuncId,
    struct_free: FuncId,
    map_new: FuncId,
    map_set: FuncId,
    map_get: FuncId,
    map_has: FuncId,
    map_remove: FuncId,
    map_len: FuncId,
    map_free: FuncId,
    list_pop: FuncId,
    list_contains: FuncId,
    list_clear: FuncId,
    str_trim: FuncId,
    str_replace: FuncId,
    str_starts_with: FuncId,
    str_ends_with: FuncId,
    ext: HashMap<&'static str, FuncId>,
}

#[derive(Clone, Default)]
struct UserFnMeta {
    param_is_text: Vec<bool>,
    ret_is_text: bool,
    param_tys: Vec<TypeName>,
    ret_ty: Option<TypeName>,
    defaults: Vec<Option<Expr>>,
}

#[derive(Clone)]
struct ClosureMeta {
    captures: Vec<(String, TypeName)>,
}

fn is_ptr_type(ty: &TypeName) -> bool {
    match ty {
        TypeName::Text
        | TypeName::List(_)
        | TypeName::Map(_)
        | TypeName::Custom(_)
        | TypeName::Generic(_, _)
        | TypeName::Func(_, _)
        | TypeName::Weak(_) => true,
        TypeName::Optional(inner) => is_ptr_type(inner),
        TypeName::Num
        | TypeName::Int
        | TypeName::Bool
        | TypeName::Null
        | TypeName::Undefined
        | TypeName::NaN
        | TypeName::Any => false,
    }
}

fn is_f64_list_elem(ty: &TypeName) -> bool {
    match ty {
        TypeName::Num | TypeName::Int | TypeName::Bool | TypeName::Any => true,
        TypeName::Optional(inner) => !is_ptr_type(inner),
        _ => false,
    }
}

fn is_f64_map_val(ty: &TypeName) -> bool {
    match ty {
        TypeName::Num | TypeName::Int | TypeName::Bool | TypeName::Any => true,
        TypeName::Optional(inner) => !is_ptr_type(inner),
        _ => false,
    }
}

struct LocalRefs {
    print_str: FuncRef,
    print_num: FuncRef,
    println: FuncRef,
    random_range: FuncRef,
    input_num: FuncRef,
    list_new: FuncRef,
    list_add: FuncRef,
    list_len: FuncRef,
    list_free: FuncRef,
    list_get: FuncRef,
    list_set: FuncRef,
    str_from_utf8: FuncRef,
    print_str_handle: FuncRef,
    str_free: FuncRef,
    str_concat: FuncRef,
    str_eq: FuncRef,
    str_len: FuncRef,
    str_upper: FuncRef,
    str_lower: FuncRef,
    str_contains: FuncRef,
    http_clear: FuncRef,
    http_register: FuncRef,
    http_serve: FuncRef,
    fmod: FuncRef,
    math_sqrt: FuncRef,
    math_abs: FuncRef,
    math_floor: FuncRef,
    math_ceil: FuncRef,
    math_pow: FuncRef,
    math_max: FuncRef,
    math_min: FuncRef,
    fs_write_text: FuncRef,
    fs_read_text: FuncRef,
    time_now: FuncRef,
    struct_new: FuncRef,
    struct_get: FuncRef,
    struct_set: FuncRef,
    struct_free: FuncRef,
    map_new: FuncRef,
    map_set: FuncRef,
    map_get: FuncRef,
    map_has: FuncRef,
    map_remove: FuncRef,
    map_len: FuncRef,
    map_free: FuncRef,
    list_pop: FuncRef,
    list_contains: FuncRef,
    list_clear: FuncRef,
    str_trim: FuncRef,
    str_replace: FuncRef,
    str_starts_with: FuncRef,
    str_ends_with: FuncRef,
    ext: HashMap<&'static str, FuncRef>,
    shared_vars: HashSet<String>,
    shared_text_vars: HashSet<String>,
    shared_lists: HashSet<String>,
    shared_str_lists: HashSet<String>,
    user_funcs: HashMap<String, FuncRef>,
    user_fn_meta: HashMap<String, UserFnMeta>,
    struct_methods: HashMap<(String, String), FuncRef>,
    struct_method_meta: HashMap<(String, String), UserFnMeta>,
    closure_fns: HashMap<String, FuncRef>,
    closure_meta: HashMap<String, ClosureMeta>,
    tramp_fns: HashMap<String, FuncRef>,
    enum_defs: HashMap<String, Vec<EnumVariant>>,
    source_file: String,
}

struct FnCompiler<'a, 'b, M: Module> {
    module: &'a mut M,
    builder: FunctionBuilder<'b>,
    ptr_ty: Type,
    refs: LocalRefs,
    vars: HashMap<String, Variable>,
    text_vars: HashMap<String, Variable>,
    text_var_list: Vec<Variable>,
    lists: HashMap<String, Variable>,
    list_vars: Vec<Variable>,
    text_lists: HashMap<String, Variable>,
    plists: HashMap<String, Variable>,
    pmaps: HashMap<String, Variable>,
    ptr_vars: HashMap<String, Variable>,
    weak_vars: Vec<Variable>,
    var_types: HashMap<String, TypeName>,
    struct_defs: HashMap<String, Vec<(String, TypeName)>>,
    struct_vars: HashMap<String, (Variable, String)>,
    struct_var_list: Vec<Variable>,
    maps: HashMap<String, Variable>,
    map_vars: Vec<Variable>,
    loop_stack: Vec<(cranelift_codegen::ir::Block, cranelift_codegen::ir::Block)>,
    catch_target: Option<cranelift_codegen::ir::Block>,
    terminated: bool,
    is_main: bool,
    is_route: bool,
    ret_is_text: bool,
    ret_is_ptr: bool,
}

impl<'a, 'b, M: Module> FnCompiler<'a, 'b, M> {
    fn ensure_var(&mut self, name: &str) -> Variable {
        if let Some(&v) = self.vars.get(name) {
            return v;
        }
        let v = self.builder.declare_var(types::F64);
        let zero = self.builder.ins().f64const(0.0);
        self.builder.def_var(v, zero);
        self.vars.insert(name.to_string(), v);
        v
    }

    fn emit_string_ptr(&mut self, s: &str) -> Result<(Value, Value), String> {
        let len = s.len();
        let data_id = self
            .module
            .declare_anonymous_data(false, false)
            .map_err(|e| format!("Cranelift declare_anonymous_data failed: {e}"))?;
        let mut desc = DataDescription::new();
        desc.define(s.as_bytes().to_vec().into_boxed_slice());
        self.module
            .define_data(data_id, &desc)
            .map_err(|e| format!("Cranelift define_data failed: {e}"))?;
        let gv = self.module.declare_data_in_func(data_id, self.builder.func);
        let ptr_val = self.builder.ins().symbol_value(self.ptr_ty, gv);
        let len_val = self.builder.ins().iconst(self.ptr_ty, len as i64);
        Ok((ptr_val, len_val))
    }

    fn parse_interp_expr(raw: &str) -> Option<Expr> {
        let wrapped = format!("<!DOCTYPE app.windows>\nvar _z = {raw}\n");
        let tokens = crate::lexer::tokenize(&wrapped).ok()?;
        let prog = crate::parser::parse(&tokens).ok()?;
        if let Some(Stmt::VarDecl {
            init: Some(expr), ..
        }) = prog.stmts.first()
        {
            Some(expr.clone())
        } else {
            None
        }
    }

    fn split_interpolation(s: &str) -> Vec<(bool, String)> {
        let mut parts = Vec::new();
        let mut buf = String::new();
        let mut chars = s.chars();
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

    fn emit_print_str(&mut self, text: &str) -> Result<(), String> {
        if text.is_empty() {
            return Ok(());
        }
        let (ptr_val, len_val) = self.emit_string_ptr(text)?;
        self.builder
            .ins()
            .call(self.refs.print_str, &[ptr_val, len_val]);
        Ok(())
    }

    fn is_text_expr(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Str(_) | Expr::ObjectLiteral(_) => true,
            Expr::Await(inner) => match self.expr_type(inner) {
                TypeName::Generic(b, args) if b == "Task" && !args.is_empty() => {
                    matches!(args[0], TypeName::Text)
                }
                _ => false,
            },
            Expr::Ident(n) => {
                self.text_vars.contains_key(n)
                    || matches!(self.var_types.get(n), Some(TypeName::Text))
                    || matches!(self.var_types.get(n), Some(TypeName::Optional(inner)) if matches!(inner.as_ref(), TypeName::Text))
            }
            Expr::Member { object, name } => {
                if let TypeName::Custom(sname) = self.expr_type(object) {
                    if let Some(fields) = self.struct_defs.get(&sname) {
                        if let Some((_, fty)) = fields.iter().find(|(fn_, _)| fn_ == name) {
                            return matches!(fty, TypeName::Text)
                                || matches!(fty, TypeName::Optional(inner) if matches!(inner.as_ref(), TypeName::Text));
                        }
                    }
                }
                false
            }
            Expr::Index { object, .. } => {
                if matches!(object.as_ref(), Expr::Ident(n) if self.text_lists.contains_key(n)) {
                    return true;
                }
                let ty = self.expr_type(expr);
                matches!(ty, TypeName::Text)
                    || matches!(ty, TypeName::Optional(inner) if matches!(inner.as_ref(), TypeName::Text))
            }
            Expr::Binary {
                left,
                op: BinOp::Coalesce,
                right,
            } => self.is_text_expr(left) || self.is_text_expr(right),
            Expr::Binary {
                left,
                op: BinOp::Add,
                right,
            } => self.is_text_expr(left) || self.is_text_expr(right),
            Expr::Call { callee, type_args, .. } => {
                if let Expr::Ident(n) = callee.as_ref() {
                    if n == "toText" || n == "typeof" {
                        return true;
                    }
                    let lookup = if type_args.is_empty() { n.clone() } else { crate::mono::mangle_name(n, type_args) };
                    if let Some(meta) = self.refs.user_fn_meta.get(&lookup) {
                        if meta.ret_is_text {
                            return true;
                        }
                    }
                    if let Some(TypeName::Func(_, r)) = self.var_types.get(n) {
                        return matches!(r.as_ref(), TypeName::Text)
                            || matches!(r.as_ref(), TypeName::Optional(inner) if matches!(inner.as_ref(), TypeName::Text));
                    }
                }
                if matches!(self.expr_type(callee), TypeName::Func(_, r) if matches!(r.as_ref(), TypeName::Text)) {
                    return true;
                }
                if let Expr::Member { object, name } = callee.as_ref() {
                    matches!(
                        name.as_str(),
                        "upper"
                            | "lower"
                            | "trim"
                            | "replace"
                            | "replaceAll"
                            | "slice"
                            | "repeat"
                            | "padStart"
                            | "padEnd"
                            | "charAt"
                            | "join"
                    ) || (name == "pop"
                        && matches!(object.as_ref(), Expr::Ident(n) if self.text_lists.contains_key(n)))
                        || (matches!(object.as_ref(), Expr::Ident(n) if n == "fs")
                            && name == "readText")
                        || (matches!(object.as_ref(), Expr::Ident(n) if n == "sys")
                            && matches!(name.as_str(), "env" | "os" | "cwd" | "exec" | "arg"))
                        || (matches!(object.as_ref(), Expr::Ident(n) if n == "ffi")
                            && matches!(name.as_str(), "callText" | "readText"))
                        || matches!(object.as_ref(), Expr::Ident(var) if self.struct_vars.get(var).and_then(|(_, tn)| self.refs.struct_method_meta.get(&(tn.clone(), name.clone()))).map(|m| m.ret_is_text).unwrap_or(false))
                        || (matches!(object.as_ref(), Expr::Ident(n) if n == "db")
                            && matches!(name.as_str(), "query" | "queryParams" | "scalar" | "queryScalar"))
                        || (matches!(object.as_ref(), Expr::Ident(n) if n == "dialog")
                            && matches!(name.as_str(), "openFile" | "saveFile"))
                        || (matches!(object.as_ref(), Expr::Ident(n) if n == "clipboard")
                            && name == "get")
                        || (matches!(object.as_ref(), Expr::Ident(n) if n == "bytes")
                            && matches!(name.as_str(), "toText" | "toHex"))
                        || (matches!(object.as_ref(), Expr::Ident(n) if n == "csv")
                            && matches!(name.as_str(), "parse" | "readFile"))
                        || (matches!(object.as_ref(), Expr::Ident(n) if n == "toml")
                            && matches!(name.as_str(), "get" | "toJson"))
                        || (matches!(object.as_ref(), Expr::Ident(n) if n == "zip")
                            && name == "readText")
                        || (matches!(object.as_ref(), Expr::Ident(n) if n == "process")
                            && name == "run")
                        || (matches!(object.as_ref(), Expr::Ident(n) if n == "ws")
                            && name == "recv")
                        || (matches!(name.as_str(), "recv" | "tryRecv" | "get")
                            && matches!(self.expr_type(object), TypeName::Generic(ref b, ref args) if (b == "Channel" || b == "Mutex") && args.first().is_some_and(|t| matches!(t, TypeName::Text))))
                        || matches!(object.as_ref(), Expr::Ident(n) if n == "req")
                        || matches!(object.as_ref(), Expr::Ident(n) if n == "crypto" || n == "url" || n == "path")
                        || (matches!(object.as_ref(), Expr::Ident(n) if n == "http") && name != "status")
                        || (matches!(object.as_ref(), Expr::Ident(n) if n == "regex")
                            && matches!(name.as_str(), "find" | "replace"))
                        || (matches!(object.as_ref(), Expr::Ident(n) if n == "auth")
                            && matches!(name.as_str(), "sign" | "verify" | "hashPassword"))
                        || (matches!(object.as_ref(), Expr::Ident(n) if n == "json")
                            && matches!(name.as_str(), "get" | "pretty"))
                        || (matches!(object.as_ref(), Expr::Ident(n) if n == "time")
                            && matches!(name.as_str(), "iso" | "format"))
                        || (matches!(object.as_ref(), Expr::Ident(n) if n == "res")
                            && matches!(
                                name.as_str(),
                                "ok" | "html" | "json" | "file" | "redirect" | "error"
                            ))
                        || (matches!(object.as_ref(), Expr::Ident(n) if n == "store")
                            && matches!(name.as_str(), "get" | "getOr" | "allJson"))
                } else {
                    false
                }
            }
            Expr::Ternary {
                then_expr,
                else_expr,
                ..
            } => self.is_text_expr(then_expr) || self.is_text_expr(else_expr),
            _ => false,
        }
    }

    fn expr_type(&self, expr: &Expr) -> TypeName {
        match expr {
            Expr::Number(_, _) => TypeName::Num,
            Expr::Str(_) | Expr::ObjectLiteral(_) => TypeName::Text,
            Expr::Bool(_) => TypeName::Bool,
            Expr::Null => TypeName::Null,
            Expr::Undefined => TypeName::Undefined,
            Expr::Weak(inner) => TypeName::Weak(Box::new(self.expr_type(inner))),
            Expr::Await(inner) => match self.expr_type(inner) {
                TypeName::Generic(b, args) if b == "Task" && !args.is_empty() => args[0].clone(),
                _ => TypeName::Num,
            },
            Expr::Spawn(inner) => match self.expr_type(inner) {
                TypeName::Func(_, r) => TypeName::Generic("Task".to_string(), vec![*r]),
                other => TypeName::Generic("Task".to_string(), vec![other]),
            },
            Expr::Ident(n) => {
                if let Some(t) = self.var_types.get(n) {
                    return t.clone();
                }
                if let Some((_, sname)) = self.struct_vars.get(n) {
                    return TypeName::Custom(sname.clone());
                }
                if self.text_vars.contains_key(n) {
                    return TypeName::Text;
                }
                if self.text_lists.contains_key(n) {
                    return TypeName::List(Box::new(TypeName::Text));
                }
                if self.lists.contains_key(n) {
                    return TypeName::List(Box::new(TypeName::Num));
                }
                if self.maps.contains_key(n) {
                    return TypeName::Map(Box::new(TypeName::Num));
                }
                if let Some(meta) = self.refs.user_fn_meta.get(n) {
                    let ret = meta.ret_ty.clone().unwrap_or(if meta.ret_is_text { TypeName::Text } else { TypeName::Num });
                    return TypeName::Func(meta.param_tys.clone(), Box::new(ret));
                }
                TypeName::Num
            }
            Expr::ListLiteral(items) => {
                let inner = items.first().map(|e| self.expr_type(e)).unwrap_or(TypeName::Num);
                TypeName::List(Box::new(inner))
            }
            Expr::Member { object, name } => {
                if let Expr::Ident(en) = object.as_ref() {
                    if self.refs.enum_defs.contains_key(en) {
                        return TypeName::Custom(en.clone());
                    }
                }
                if let TypeName::Custom(sname) = self.expr_type(object) {
                    if let Some(fields) = self.struct_defs.get(&sname) {
                        if let Some((_, fty)) = fields.iter().find(|(fn_, _)| fn_ == name) {
                            return fty.clone();
                        }
                    }
                }
                TypeName::Num
            }
            Expr::Index { object, .. } => {
                match self.expr_type(object) {
                    TypeName::List(inner) | TypeName::Map(inner) => *inner,
                    _ => {
                        if matches!(object.as_ref(), Expr::Ident(n) if self.text_lists.contains_key(n)) {
                            TypeName::Text
                        } else {
                            TypeName::Num
                        }
                    }
                }
            }
            Expr::Binary { left, op: BinOp::Coalesce, right } => {
                match self.expr_type(left) {
                    TypeName::Optional(inner) => *inner,
                    TypeName::Null => self.expr_type(right),
                    other => other,
                }
            }
            Expr::Binary { left, op: BinOp::Add, right } => {
                if self.is_text_expr(left) || self.is_text_expr(right) {
                    TypeName::Text
                } else {
                    TypeName::Num
                }
            }
            Expr::Ternary { then_expr, else_expr, .. } => {
                let t = self.expr_type(then_expr);
                if matches!(t, TypeName::Null) { self.expr_type(else_expr) } else { t }
            }
            Expr::ArrowFn { params, body, .. } => {
                TypeName::Func(vec![TypeName::Num; params.len()], Box::new(self.expr_type(body)))
            }
            Expr::Closure { params, ret_ty, .. } => {
                let ptys = params.iter().map(|(_, t)| t.clone().unwrap_or(TypeName::Num)).collect();
                let rt = ret_ty.clone().unwrap_or(TypeName::Num);
                TypeName::Func(ptys, Box::new(rt))
            }
            Expr::Call { callee, type_args, .. } => {
                if let Expr::Ident(n) = callee.as_ref() {
                    if n == "toText" || n == "typeof" {
                        return TypeName::Text;
                    }
                    if n == "toNum" || n == "random" {
                        return TypeName::Num;
                    }
                    let lookup = if type_args.is_empty() { n.clone() } else { crate::mono::mangle_name(n, type_args) };
                    if self.struct_defs.contains_key(&lookup) {
                        return TypeName::Custom(lookup);
                    }
                    if let Some(meta) = self.refs.user_fn_meta.get(&lookup) {
                        return meta.ret_ty.clone().unwrap_or(if meta.ret_is_text { TypeName::Text } else { TypeName::Num });
                    }
                    if let Some(TypeName::Func(_, r)) = self.var_types.get(n) {
                        return *r.clone();
                    }
                }
                if let Expr::Member { object, name } = callee.as_ref() {
                    if let Expr::Ident(en) = object.as_ref() {
                        if self.refs.enum_defs.contains_key(en) {
                            return TypeName::Custom(en.clone());
                        }
                    }
                    if name == "upgrade" {
                        if let TypeName::Weak(inner) = self.expr_type(object) {
                            return *inner;
                        }
                        return TypeName::Any;
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "arc") {
                        return TypeName::Num;
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "db") {
                        return match name.as_str() {
                            "open" => TypeName::Custom("Db".to_string()),
                            "query" | "queryParams" | "scalar" | "queryScalar" => TypeName::Text,
                            _ => TypeName::Num,
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "bytes") {
                        return match name.as_str() {
                            "toText" | "toHex" => TypeName::Text,
                            "len" | "get" | "writeFile" | "set" | "push" => TypeName::Num,
                            _ => TypeName::Custom("Bytes".to_string()),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "dialog") {
                        return match name.as_str() {
                            "openFile" | "saveFile" => TypeName::Text,
                            _ => TypeName::Num,
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "clipboard") {
                        return match name.as_str() {
                            "get" => TypeName::Text,
                            _ => TypeName::Num,
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "csv") {
                        return match name.as_str() {
                            "rowCount" => TypeName::Num,
                            _ => TypeName::Text,
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "toml") {
                        return TypeName::Text;
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "zip") {
                        return match name.as_str() {
                            "readText" => TypeName::Text,
                            "list" => TypeName::List(Box::new(TypeName::Text)),
                            _ => TypeName::Num,
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "process") {
                        return match name.as_str() {
                            "run" => TypeName::Text,
                            _ => TypeName::Num,
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "ws") {
                        return match name.as_str() {
                            "connect" => TypeName::Custom("Ws".to_string()),
                            "recv" => TypeName::Text,
                            _ => TypeName::Num,
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "http") {
                        return match name.as_str() {
                            "status" => TypeName::Num,
                            _ => TypeName::Text,
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "fs") && matches!(name.as_str(), "openRead" | "openWrite") {
                        return TypeName::Custom("File".to_string());
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "fs") && name == "readChunk" {
                        return TypeName::Custom("Bytes".to_string());
                    }
                    if matches!(name.as_str(), "recv" | "tryRecv" | "get") {
                        if let TypeName::Generic(b, args) = self.expr_type(object) {
                            if (b == "Channel" || b == "Mutex") && !args.is_empty() {
                                return args[0].clone();
                            }
                        }
                    }
                    if name == "keys" {
                        return TypeName::List(Box::new(TypeName::Text));
                    }
                    if name == "split" || (matches!(object.as_ref(), Expr::Ident(n) if n == "fs") && name == "listDir") {
                        return TypeName::List(Box::new(TypeName::Text));
                    }
                    if matches!(name.as_str(), "map" | "filter" | "slice") && self.is_num_list_expr(object) {
                        return TypeName::List(Box::new(TypeName::Num));
                    }
                    if let TypeName::Custom(sname) = self.expr_type(object) {
                        if let Some(meta) = self.refs.struct_method_meta.get(&(sname, name.clone())) {
                            return meta.ret_ty.clone().unwrap_or(if meta.ret_is_text { TypeName::Text } else { TypeName::Num });
                        }
                    }
                }
                if let TypeName::Func(_, r) = self.expr_type(callee) {
                    return *r;
                }
                if self.is_text_expr(expr) {
                    TypeName::Text
                } else {
                    TypeName::Num
                }
            }
            _ => TypeName::Num,
        }
    }

    fn is_ptr_expr(&self, expr: &Expr) -> bool {
        if matches!(expr, Expr::Null) {
            return false;
        }
        is_ptr_type(&self.expr_type(expr))
            || self.is_text_expr(expr)
            || self.is_text_list_expr(expr)
            || self.is_num_list_expr(expr)
            || matches!(expr, Expr::Ident(n) if self.ptr_vars.contains_key(n) || self.struct_vars.contains_key(n) || self.plists.contains_key(n) || self.pmaps.contains_key(n) || self.maps.contains_key(n) || self.refs.tramp_fns.contains_key(n))
            || matches!(expr, Expr::Closure { .. } | Expr::ArrowFn { .. })
    }

    fn emit_closure_handle(&mut self, expr: &Expr) -> Result<Value, String> {
        match expr {
            Expr::ArrowFn { span, .. } | Expr::Closure { span, .. } => {
                let key = format!("{}:{}", span.line, span.col);
                if let (Some(&fref), Some(meta)) = (
                    self.refs.closure_fns.get(&key),
                    self.refs.closure_meta.get(&key).cloned(),
                ) {
                    let fp = self.builder.ins().func_addr(self.ptr_ty, fref);
                    let n_caps = self.builder.ins().iconst(types::I64, meta.captures.len() as i64);
                    let nc = self.builder.ins().call(self.refs.ext["zeng_rt_closure_new"], &[fp, n_caps]);
                    let cl_h = self.builder.inst_results(nc)[0];
                    for (ci, (cname, cty)) in meta.captures.iter().enumerate() {
                        let ci_v = self.builder.ins().iconst(types::I64, ci as i64);
                        if is_ptr_type(cty) {
                            let val = self.emit_expr_ptr(&Expr::Ident(cname.clone()))?;
                            self.builder.ins().call(self.refs.ext["zeng_rt_closure_env_set_ptr"], &[cl_h, ci_v, val]);
                        } else {
                            let val = self.emit_expr_f64(&Expr::Ident(cname.clone()))?;
                            self.builder.ins().call(self.refs.ext["zeng_rt_closure_env_set_f64"], &[cl_h, ci_v, val]);
                        }
                    }
                    return Ok(cl_h);
                }
                let zero = self.builder.ins().iconst(self.ptr_ty, 0);
                let n_caps = self.builder.ins().iconst(types::I64, 0);
                let nc = self.builder.ins().call(self.refs.ext["zeng_rt_closure_new"], &[zero, n_caps]);
                Ok(self.builder.inst_results(nc)[0])
            }
            Expr::Ident(n) => {
                if let Some(&pv) = self.ptr_vars.get(n) {
                    return Ok(self.builder.use_var(pv));
                }
                if let Some(&tfref) = self.refs.tramp_fns.get(n) {
                    let fp = self.builder.ins().func_addr(self.ptr_ty, tfref);
                    let n_caps = self.builder.ins().iconst(types::I64, 0);
                    let nc = self.builder.ins().call(self.refs.ext["zeng_rt_closure_new"], &[fp, n_caps]);
                    return Ok(self.builder.inst_results(nc)[0]);
                }
                Ok(self.builder.ins().iconst(self.ptr_ty, 0))
            }
            _ => self.emit_expr_ptr(expr),
        }
    }

    fn emit_closure_call_raw(
        &mut self,
        cl_h: Value,
        args: &[crate::ast::CallArg],
        param_tys: &[TypeName],
        ret_ty: &TypeName,
    ) -> Result<Value, String> {
        let fc = self.builder.ins().call(self.refs.ext["zeng_rt_closure_fn"], &[cl_h]);
        let fp = self.builder.inst_results(fc)[0];
        let mut sig = self.module.make_signature();
        sig.params.push(AbiParam::new(self.ptr_ty));
        let mut call_vals = Vec::with_capacity(1 + args.len());
        call_vals.push(cl_h);
        for (i, a) in args.iter().enumerate() {
            let pty = param_tys.get(i).cloned().unwrap_or_else(|| self.expr_type(&a.value));
            if is_ptr_type(&pty) {
                sig.params.push(AbiParam::new(self.ptr_ty));
                call_vals.push(self.emit_expr_ptr(&a.value)?);
            } else {
                sig.params.push(AbiParam::new(types::F64));
                call_vals.push(self.emit_expr_f64(&a.value)?);
            }
        }
        let rty = if is_ptr_type(ret_ty) { self.ptr_ty } else { types::F64 };
        sig.returns.push(AbiParam::new(rty));
        let sig_ref = self.builder.import_signature(sig);
        let c = self.builder.ins().call_indirect(sig_ref, fp, &call_vals);
        Ok(self.builder.inst_results(c)[0])
    }

    fn emit_struct_ctor(&mut self, sname: &str, args: &[crate::ast::CallArg]) -> Result<Value, String> {
        let fields = self.struct_defs.get(sname).cloned().unwrap_or_default();
        let n = self.builder.ins().iconst(types::I64, fields.len() as i64);
        let nc = self.builder.ins().call(self.refs.struct_new, &[n]);
        let handle = self.builder.inst_results(nc)[0];
        for (pos_idx, arg) in args.iter().enumerate() {
            let target_idx = if let Some(aname) = &arg.name {
                fields.iter().position(|(f, _)| f == aname)
            } else {
                Some(pos_idx)
            };
            if let Some(idx) = target_idx {
                let fty = &fields[idx].1;
                let idx_v = self.builder.ins().iconst(types::I64, idx as i64);
                if is_ptr_type(fty) {
                    let val = self.emit_expr_ptr(&arg.value)?;
                    self.builder.ins().call(self.refs.ext["zeng_rt_struct_set_ptr"], &[handle, idx_v, val]);
                } else {
                    let val = self.emit_expr_f64(&arg.value)?;
                    self.builder.ins().call(self.refs.struct_set, &[handle, idx_v, val]);
                }
            }
        }
        Ok(handle)
    }

    fn emit_enum_ctor(&mut self, ename: &str, vname: &str, args: &[crate::ast::CallArg]) -> Result<Value, String> {
        let Some(variants) = self.refs.enum_defs.get(ename).cloned() else {
            return Ok(self.builder.ins().iconst(self.ptr_ty, 0));
        };
        let Some((tag_idx, variant)) = variants.iter().enumerate().find(|(_, v)| v.name == vname) else {
            return Ok(self.builder.ins().iconst(self.ptr_ty, 0));
        };
        let tag_v = self.builder.ins().iconst(types::I64, tag_idx as i64);
        let nf_v = self.builder.ins().iconst(types::I64, variant.fields.len() as i64);
        let nc = self.builder.ins().call(self.refs.ext["zeng_rt_enum_new"], &[tag_v, nf_v]);
        let handle = self.builder.inst_results(nc)[0];
        for (pos_idx, arg) in args.iter().enumerate() {
            let target_idx = if let Some(aname) = &arg.name {
                variant.fields.iter().position(|(f, _)| f == aname)
            } else {
                Some(pos_idx)
            };
            if let Some(idx) = target_idx {
                let fty = &variant.fields[idx].1;
                let idx_v = self.builder.ins().iconst(types::I64, idx as i64);
                if is_ptr_type(fty) {
                    let val = self.emit_expr_ptr(&arg.value)?;
                    self.builder.ins().call(self.refs.ext["zeng_rt_enum_set_ptr"], &[handle, idx_v, val]);
                } else {
                    let val = self.emit_expr_f64(&arg.value)?;
                    self.builder.ins().call(self.refs.ext["zeng_rt_enum_set_f64"], &[handle, idx_v, val]);
                }
            }
        }
        Ok(handle)
    }

    fn emit_expr_ptr(&mut self, expr: &Expr) -> Result<Value, String> {
        match expr {
            Expr::Null | Expr::Undefined => Ok(self.builder.ins().iconst(self.ptr_ty, 0)),
            Expr::Weak(inner) => {
                let target_h = self.emit_expr_ptr(inner)?;
                let c = self.builder.ins().call(self.refs.ext["zeng_rt_weak_new"], &[target_h]);
                Ok(self.builder.inst_results(c)[0])
            }
            Expr::Spawn(inner) => {
                let cl_h = self.emit_closure_handle(inner)?;
                let ret_is_ptr = match self.expr_type(inner) {
                    TypeName::Func(_, r) => is_ptr_type(&r),
                    other => is_ptr_type(&other),
                };
                let sym = if ret_is_ptr { "zeng_rt_task_spawn_ptr" } else { "zeng_rt_task_spawn_f64" };
                let c = self.builder.ins().call(self.refs.ext[sym], &[cl_h]);
                Ok(self.builder.inst_results(c)[0])
            }
            Expr::Await(inner) => {
                let th = self.emit_expr_ptr(inner)?;
                let c = self.builder.ins().call(self.refs.ext["zeng_rt_task_await_ptr"], &[th]);
                Ok(self.builder.inst_results(c)[0])
            }
            Expr::Str(_) | Expr::ObjectLiteral(_) => self.emit_expr_text(expr),
            Expr::Closure { .. } | Expr::ArrowFn { .. } => self.emit_closure_handle(expr),
            Expr::Ident(n) => {
                if let Some(&pv) = self.ptr_vars.get(n) {
                    return Ok(self.builder.use_var(pv));
                }
                if let Some(&(sv, _)) = self.struct_vars.get(n) {
                    return Ok(self.builder.use_var(sv));
                }
                if let Some(&tv) = self.text_vars.get(n) {
                    return Ok(self.builder.use_var(tv));
                }
                if let Some(&lv) = self.plists.get(n) {
                    return Ok(self.builder.use_var(lv));
                }
                if let Some(&mv) = self.pmaps.get(n) {
                    return Ok(self.builder.use_var(mv));
                }
                if let Some(&lv) = self.text_lists.get(n) {
                    return Ok(self.builder.use_var(lv));
                }
                if let Some(&lv) = self.lists.get(n) {
                    return Ok(self.builder.use_var(lv));
                }
                if let Some(&mv) = self.maps.get(n) {
                    return Ok(self.builder.use_var(mv));
                }
                if self.refs.tramp_fns.contains_key(n) {
                    return self.emit_closure_handle(expr);
                }
                Ok(self.builder.ins().iconst(self.ptr_ty, 0))
            }
            Expr::ListLiteral(items) => {
                let first_ty = items.first().map(|e| self.expr_type(e)).unwrap_or(TypeName::Num);
                if matches!(first_ty, TypeName::Text) {
                    let c = self.builder.ins().call(self.refs.ext["zeng_rt_slist_new"], &[]);
                    let h = self.builder.inst_results(c)[0];
                    for it in items {
                        let vh = self.emit_expr_text(it)?;
                        self.builder.ins().call(self.refs.ext["zeng_rt_slist_add"], &[h, vh]);
                    }
                    Ok(h)
                } else if is_f64_list_elem(&first_ty) {
                    self.emit_list_handle(expr)
                } else {
                    let c = self.builder.ins().call(self.refs.ext["zeng_rt_plist_new"], &[]);
                    let h = self.builder.inst_results(c)[0];
                    for it in items {
                        let vh = self.emit_expr_ptr(it)?;
                        self.builder.ins().call(self.refs.ext["zeng_rt_plist_add"], &[h, vh]);
                    }
                    Ok(h)
                }
            }
            Expr::Member { object, name } => {
                if let Expr::Ident(en) = object.as_ref() {
                    if self.refs.enum_defs.contains_key(en) {
                        return self.emit_enum_ctor(en, name, &[]);
                    }
                }
                if let TypeName::Custom(sname) = self.expr_type(object) {
                    if let Some(fields) = self.struct_defs.get(&sname) {
                        if let Some(idx) = fields.iter().position(|(f, _)| f == name) {
                            let oh = self.emit_expr_ptr(object)?;
                            let idx_v = self.builder.ins().iconst(types::I64, idx as i64);
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_struct_get_ptr"], &[oh, idx_v]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                    }
                }
                Ok(self.builder.ins().iconst(self.ptr_ty, 0))
            }
            Expr::Index { object, index } => {
                let obj_ty = self.expr_type(object);
                let oh = self.emit_expr_ptr(object)?;
                match obj_ty {
                    TypeName::List(inner) if matches!(inner.as_ref(), TypeName::Text) => {
                        let idx = self.emit_expr_f64(index)?;
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_slist_get"], &[oh, idx]);
                        Ok(self.builder.inst_results(c)[0])
                    }
                    TypeName::List(_) => {
                        let idx = self.emit_expr_f64(index)?;
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_plist_get"], &[oh, idx]);
                        Ok(self.builder.inst_results(c)[0])
                    }
                    TypeName::Map(_) => {
                        let kh = self.emit_expr_text(index)?;
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_pmap_get"], &[oh, kh]);
                        Ok(self.builder.inst_results(c)[0])
                    }
                    _ => {
                        if let Expr::Ident(n) = object.as_ref() {
                            if self.text_lists.contains_key(n) {
                                let idx = self.emit_expr_f64(index)?;
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_slist_get"], &[oh, idx]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            if self.pmaps.contains_key(n) {
                                let kh = self.emit_expr_text(index)?;
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_pmap_get"], &[oh, kh]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            if self.plists.contains_key(n) {
                                let idx = self.emit_expr_f64(index)?;
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_plist_get"], &[oh, idx]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                        }
                        Ok(self.builder.ins().iconst(self.ptr_ty, 0))
                    }
                }
            }
            Expr::Binary { left, op: BinOp::Coalesce, right } => {
                let lh = self.emit_expr_ptr(left)?;
                let zero = self.builder.ins().iconst(self.ptr_ty, 0);
                let is_null = self.builder.ins().icmp(cranelift_codegen::ir::condcodes::IntCC::Equal, lh, zero);
                let null_blk = self.builder.create_block();
                let ok_blk = self.builder.create_block();
                let merge_blk = self.builder.create_block();
                self.builder.append_block_param(merge_blk, self.ptr_ty);
                self.builder.ins().brif(is_null, null_blk, &[], ok_blk, &[]);
                self.builder.switch_to_block(null_blk);
                self.builder.seal_block(null_blk);
                let rh = self.emit_expr_ptr(right)?;
                self.builder.ins().jump(merge_blk, &[rh.into()]);
                self.builder.switch_to_block(ok_blk);
                self.builder.seal_block(ok_blk);
                self.builder.ins().jump(merge_blk, &[lh.into()]);
                self.builder.switch_to_block(merge_blk);
                self.builder.seal_block(merge_blk);
                Ok(self.builder.block_params(merge_blk)[0])
            }
            Expr::Ternary { cond, then_expr, else_expr } => {
                let c = self.emit_expr_bool(cond)?;
                let tb = self.builder.create_block();
                let eb = self.builder.create_block();
                let mb = self.builder.create_block();
                self.builder.append_block_param(mb, self.ptr_ty);
                self.builder.ins().brif(c, tb, &[], eb, &[]);
                self.builder.switch_to_block(tb);
                self.builder.seal_block(tb);
                let tv = self.emit_expr_ptr(then_expr)?;
                self.builder.ins().jump(mb, &[tv.into()]);
                self.builder.switch_to_block(eb);
                self.builder.seal_block(eb);
                let ev = self.emit_expr_ptr(else_expr)?;
                self.builder.ins().jump(mb, &[ev.into()]);
                self.builder.switch_to_block(mb);
                self.builder.seal_block(mb);
                Ok(self.builder.block_params(mb)[0])
            }
            Expr::Call { callee, type_args, args, .. } => {
                if let Expr::Ident(fn_name) = callee.as_ref() {
                    if fn_name == "channel" {
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_chan_new"], &[]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if fn_name == "mutex" {
                        let inner_ty = type_args
                            .first()
                            .cloned()
                            .or_else(|| args.first().map(|a| self.expr_type(&a.value)))
                            .unwrap_or(TypeName::Num);
                        if is_ptr_type(&inner_ty) {
                            let iv = if let Some(a) = args.first() { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_mutex_new_ptr"], &[iv]);
                            return Ok(self.builder.inst_results(c)[0]);
                        } else {
                            let iv = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_mutex_new_f64"], &[iv]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                    }
                    let lookup = if type_args.is_empty() { fn_name.clone() } else { crate::mono::mangle_name(fn_name, type_args) };
                    if self.struct_defs.contains_key(&lookup) {
                        return self.emit_struct_ctor(&lookup, args);
                    }
                    if let (Some(&fref), Some(meta)) = (
                        self.refs.user_funcs.get(&lookup),
                        self.refs.user_fn_meta.get(&lookup).cloned(),
                    ) {
                        if meta.ret_ty.as_ref().is_some_and(is_ptr_type) || meta.ret_is_text {
                            let mut vals = Vec::with_capacity(meta.param_tys.len());
                            for (i, pty) in meta.param_tys.iter().enumerate() {
                                let expr_opt = args.get(i).map(|a| &a.value).or_else(|| meta.defaults.get(i).and_then(|d| d.as_ref()));
                                if is_ptr_type(pty) {
                                    vals.push(if let Some(e) = expr_opt { self.emit_expr_ptr(e)? } else { self.builder.ins().iconst(self.ptr_ty, 0) });
                                } else {
                                    vals.push(if let Some(e) = expr_opt { self.emit_expr_f64(e)? } else { self.builder.ins().f64const(0.0) });
                                }
                            }
                            let c = self.builder.ins().call(fref, &vals);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                    }
                    if let Some(TypeName::Func(ptys, rty)) = self.var_types.get(fn_name).cloned() {
                        if let Some(&pv) = self.ptr_vars.get(fn_name) {
                            let cl_h = self.builder.use_var(pv);
                            return self.emit_closure_call_raw(cl_h, args, &ptys, &rty);
                        }
                    }
                }
                if let Expr::Member { object, name } = callee.as_ref() {
                    if let Expr::Ident(en) = object.as_ref() {
                        if self.refs.enum_defs.contains_key(en) {
                            return self.emit_enum_ctor(en, name, args);
                        }
                    }
                    if name == "upgrade" {
                        let wh = self.emit_expr_ptr(object)?;
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_weak_upgrade"], &[wh]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "bytes") {
                        return match name.as_str() {
                            "new" => {
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_bytes_new"], &[]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "fromText" => {
                                let s = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_bytes_from_text"], &[s]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "fromHex" => {
                                let s = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_bytes_from_hex"], &[s]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "readFile" => {
                                let p = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_bytes_read_file"], &[p]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "concat" => {
                                let a0 = if let Some(a) = args.first() { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                                let a1 = if let Some(a) = args.get(1) { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_bytes_concat"], &[a0, a1]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "slice" => {
                                let a0 = if let Some(a) = args.first() { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                                let s = if let Some(a) = args.get(1) { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                let e = if let Some(a) = args.get(2) { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_bytes_slice"], &[a0, s, e]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            _ => Ok(self.builder.ins().iconst(self.ptr_ty, 0)),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "db") && name == "open" {
                        let p = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle(":memory:")? };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_db_open"], &[p]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "ws") && name == "connect" {
                        let u = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_ws_connect"], &[u]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "fs") && matches!(name.as_str(), "openRead" | "openWrite") {
                        let p = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let sym = if name == "openRead" { "zeng_rt_fs_open_read" } else { "zeng_rt_fs_open_write" };
                        let c = self.builder.ins().call(self.refs.ext[sym], &[p]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "fs") && name == "readChunk" {
                        let fh = if let Some(a) = args.first() { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                        let sz = if let Some(a) = args.get(1) { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(4096.0) };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_fs_read_chunk"], &[fh, sz]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "zip") && name == "list" {
                        let zp = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_zip_list"], &[zp]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(self.expr_type(object), TypeName::Generic(ref b, _) if b == "Channel") {
                        let ch = self.emit_expr_ptr(object)?;
                        if name == "recv" {
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_chan_recv_ptr"], &[ch]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                        if name == "tryRecv" {
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_chan_try_recv_ptr"], &[ch]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                    }
                    if matches!(self.expr_type(object), TypeName::Generic(ref b, _) if b == "Mutex") && name == "get" {
                        let mh = self.emit_expr_ptr(object)?;
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_mutex_get_ptr"], &[mh]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if name == "keys" {
                        if let Expr::Ident(mn) = object.as_ref() {
                            if let Some(&mv) = self.pmaps.get(mn) {
                                let mh = self.builder.use_var(mv);
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_pmap_keys"], &[mh]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            if let Some(&mv) = self.maps.get(mn) {
                                let mh = self.builder.use_var(mv);
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_map_keys"], &[mh]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                        }
                    }
                    if let TypeName::Custom(sname) = self.expr_type(object) {
                        let mkey = (sname, name.clone());
                        if let (Some(&fref), Some(meta)) = (
                            self.refs.struct_methods.get(&mkey),
                            self.refs.struct_method_meta.get(&mkey).cloned(),
                        ) {
                            if meta.ret_ty.as_ref().is_some_and(is_ptr_type) || meta.ret_is_text {
                                let this_v = self.emit_expr_ptr(object)?;
                                let mut vals = Vec::with_capacity(1 + meta.param_tys.len());
                                vals.push(this_v);
                                for (i, pty) in meta.param_tys.iter().enumerate() {
                                    let expr_opt = args.get(i).map(|a| &a.value).or_else(|| meta.defaults.get(i).and_then(|d| d.as_ref()));
                                    if is_ptr_type(pty) {
                                        vals.push(if let Some(e) = expr_opt { self.emit_expr_ptr(e)? } else { self.builder.ins().iconst(self.ptr_ty, 0) });
                                    } else {
                                        vals.push(if let Some(e) = expr_opt { self.emit_expr_f64(e)? } else { self.builder.ins().f64const(0.0) });
                                    }
                                }
                                let c = self.builder.ins().call(fref, &vals);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                        }
                    }
                }
                if let TypeName::Func(ptys, rty) = self.expr_type(callee) {
                    let cl_h = self.emit_closure_handle(callee)?;
                    return self.emit_closure_call_raw(cl_h, args, &ptys, &rty);
                }
                if self.is_text_expr(expr) {
                    return self.emit_expr_text(expr);
                }
                if self.is_text_list_expr(expr) {
                    return self.emit_text_list_handle(expr);
                }
                if self.is_num_list_expr(expr) {
                    return self.emit_list_handle(expr);
                }
                Ok(self.builder.ins().iconst(self.ptr_ty, 0))
            }
            _ => {
                if self.is_text_expr(expr) {
                    self.emit_expr_text(expr)
                } else {
                    Ok(self.builder.ins().iconst(self.ptr_ty, 0))
                }
            }
        }
    }

    fn is_text_list_expr(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Ident(n) => self.text_lists.contains_key(n),
            Expr::Call { callee, .. } => matches!(
                callee.as_ref(),
                Expr::Member { object, name }
                    if name == "split"
                        || name == "keys"
                        || (matches!(object.as_ref(), Expr::Ident(n) if n == "fs") && name == "listDir")
                        || (matches!(object.as_ref(), Expr::Ident(n) if n == "zip") && name == "list")
            ),
            _ => false,
        }
    }

    fn is_num_list_expr(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Ident(n) => self.lists.contains_key(n),
            Expr::ListLiteral(items) => items.first().map(|e| is_f64_list_elem(&self.expr_type(e))).unwrap_or(true),
            Expr::Call { callee, .. } => matches!(
                callee.as_ref(),
                Expr::Member { name, .. } if matches!(name.as_str(), "map" | "filter" | "slice")
            ),
            _ => false,
        }
    }

    fn emit_list_handle(&mut self, expr: &Expr) -> Result<Value, String> {
        match expr {
            Expr::Ident(n) => {
                if let Some(&lv) = self.lists.get(n) {
                    return Ok(self.builder.use_var(lv));
                }
                let c = self.builder.ins().call(self.refs.list_new, &[]);
                Ok(self.builder.inst_results(c)[0])
            }
            Expr::ListLiteral(items) => {
                let c = self.builder.ins().call(self.refs.list_new, &[]);
                let h = self.builder.inst_results(c)[0];
                for item in items {
                    let v = self.emit_expr_f64(item)?;
                    self.builder.ins().call(self.refs.list_add, &[h, v]);
                }
                Ok(h)
            }
            Expr::Call { callee, args, .. } => {
                if let Expr::Member { object, name } = callee.as_ref() {
                    let oh = self.emit_list_handle(object)?;
                    match name.as_str() {
                        "map" => {
                            let cl = if let Some(a) = args.first() { self.emit_closure_handle(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_list_map_cl"], &[oh, cl]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                        "filter" => {
                            let cl = if let Some(a) = args.first() { self.emit_closure_handle(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_list_filter_cl"], &[oh, cl]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                        "slice" => {
                            let a0 = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                            let a1 = if let Some(a) = args.get(1) { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(1_000_000.0) };
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_list_slice"], &[oh, a0, a1]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                        _ => {}
                    }
                }
                let c = self.builder.ins().call(self.refs.list_new, &[]);
                Ok(self.builder.inst_results(c)[0])
            }
            _ => {
                let c = self.builder.ins().call(self.refs.list_new, &[]);
                Ok(self.builder.inst_results(c)[0])
            }
        }
    }

    fn emit_text_list_handle(&mut self, expr: &Expr) -> Result<Value, String> {
        match expr {
            Expr::Ident(n) => {
                if let Some(&lv) = self.text_lists.get(n) {
                    return Ok(self.builder.use_var(lv));
                }
                let c = self.builder.ins().call(self.refs.ext["zeng_rt_slist_new"], &[]);
                Ok(self.builder.inst_results(c)[0])
            }
            Expr::Call { callee, args, .. } => {
                if let Expr::Member { object, name } = callee.as_ref() {
                    if name == "upgrade" {
                        let wh = self.emit_expr_ptr(object)?;
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_weak_upgrade"], &[wh]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "bytes") {
                        return match name.as_str() {
                            "new" => {
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_bytes_new"], &[]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "fromText" => {
                                let s = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_bytes_from_text"], &[s]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "fromHex" => {
                                let s = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_bytes_from_hex"], &[s]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "readFile" => {
                                let p = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_bytes_read_file"], &[p]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "concat" => {
                                let a0 = if let Some(a) = args.first() { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                                let a1 = if let Some(a) = args.get(1) { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_bytes_concat"], &[a0, a1]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "slice" => {
                                let a0 = if let Some(a) = args.first() { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                                let s = if let Some(a) = args.get(1) { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                let e = if let Some(a) = args.get(2) { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_bytes_slice"], &[a0, s, e]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            _ => Ok(self.builder.ins().iconst(self.ptr_ty, 0)),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "db") && name == "open" {
                        let p = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle(":memory:")? };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_db_open"], &[p]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "ws") && name == "connect" {
                        let u = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_ws_connect"], &[u]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "fs") && matches!(name.as_str(), "openRead" | "openWrite") {
                        let p = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let sym = if name == "openRead" { "zeng_rt_fs_open_read" } else { "zeng_rt_fs_open_write" };
                        let c = self.builder.ins().call(self.refs.ext[sym], &[p]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "fs") && name == "readChunk" {
                        let fh = if let Some(a) = args.first() { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                        let sz = if let Some(a) = args.get(1) { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(4096.0) };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_fs_read_chunk"], &[fh, sz]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "zip") && name == "list" {
                        let zp = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_zip_list"], &[zp]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(self.expr_type(object), TypeName::Generic(ref b, _) if b == "Channel") {
                        let ch = self.emit_expr_ptr(object)?;
                        if name == "recv" {
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_chan_recv_ptr"], &[ch]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                        if name == "tryRecv" {
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_chan_try_recv_ptr"], &[ch]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                    }
                    if matches!(self.expr_type(object), TypeName::Generic(ref b, _) if b == "Mutex") && name == "get" {
                        let mh = self.emit_expr_ptr(object)?;
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_mutex_get_ptr"], &[mh]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if name == "keys" {
                        if let Expr::Ident(mn) = object.as_ref() {
                            if let Some(&mv) = self.pmaps.get(mn) {
                                let mh = self.builder.use_var(mv);
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_pmap_keys"], &[mh]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            if let Some(&mv) = self.maps.get(mn) {
                                let mh = self.builder.use_var(mv);
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_map_keys"], &[mh]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                        }
                    }
                    if name == "split" {
                        let sh = self.emit_expr_text(object)?;
                        let sep = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle(",")? };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_str_split"], &[sh, sep]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "fs") && name == "listDir" {
                        let dh = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle(".")? };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_fs_list_dir"], &[dh]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "zip") && name == "list" {
                        let zp = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_zip_list"], &[zp]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                }
                let c = self.builder.ins().call(self.refs.ext["zeng_rt_slist_new"], &[]);
                Ok(self.builder.inst_results(c)[0])
            }
            Expr::ListLiteral(items) => {
                let c = self.builder.ins().call(self.refs.ext["zeng_rt_slist_new"], &[]);
                let lh = self.builder.inst_results(c)[0];
                for item in items {
                    let sh = self.emit_expr_text(item)?;
                    self.builder.ins().call(self.refs.ext["zeng_rt_slist_add"], &[lh, sh]);
                }
                Ok(lh)
            }
            _ => {
                let c = self.builder.ins().call(self.refs.ext["zeng_rt_slist_new"], &[]);
                Ok(self.builder.inst_results(c)[0])
            }
        }
    }

    fn emit_str_lit_handle(&mut self, s: &str) -> Result<Value, String> {
        let (p, l) = self.emit_string_ptr(s)?;
        let c = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
        Ok(self.builder.inst_results(c)[0])
    }

    fn emit_interp_text(&mut self, s: &str) -> Result<Value, String> {
        if !s.contains('{') {
            return self.emit_str_lit_handle(s);
        }
        let segs = Self::split_interpolation(s);
        let mut acc: Option<Value> = None;
        for (is_expr, seg) in segs {
            let part = if is_expr {
                if let Some(&tvar) = self.text_vars.get(seg.trim()) {
                    self.builder.use_var(tvar)
                } else if let Some(expr) = Self::parse_interp_expr(&seg) {
                    if self.is_text_expr(&expr) {
                        self.emit_expr_text(&expr)?
                    } else {
                        let v = self.emit_expr_f64(&expr)?;
                        let fref = self.refs.ext["zeng_rt_num_to_str"];
                        let c = self.builder.ins().call(fref, &[v]);
                        self.builder.inst_results(c)[0]
                    }
                } else {
                    self.emit_str_lit_handle(&format!("{{{seg}}}"))?
                }
            } else if seg.is_empty() {
                continue;
            } else {
                self.emit_str_lit_handle(&seg)?
            };
            acc = Some(if let Some(prev) = acc {
                let c = self.builder.ins().call(self.refs.str_concat, &[prev, part]);
                self.builder.inst_results(c)[0]
            } else {
                part
            });
        }
        if let Some(v) = acc {
            Ok(v)
        } else {
            self.emit_str_lit_handle("")
        }
    }

    fn emit_json_value(&mut self, expr: &Expr) -> Result<Value, String> {
        match expr {
            Expr::ObjectLiteral(pairs) => self.emit_json_literal(pairs),
            Expr::ListLiteral(items) => {
                let mut acc = self.emit_str_lit_handle("[")?;
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        let comma = self.emit_str_lit_handle(",")?;
                        let c = self.builder.ins().call(self.refs.str_concat, &[acc, comma]);
                        acc = self.builder.inst_results(c)[0];
                    }
                    let v = self.emit_json_value(item)?;
                    let c = self.builder.ins().call(self.refs.str_concat, &[acc, v]);
                    acc = self.builder.inst_results(c)[0];
                }
                let close = self.emit_str_lit_handle("]")?;
                let c = self.builder.ins().call(self.refs.str_concat, &[acc, close]);
                Ok(self.builder.inst_results(c)[0])
            }
            Expr::Bool(b) => self.emit_str_lit_handle(if *b { "true" } else { "false" }),
            Expr::Null | Expr::Undefined => self.emit_str_lit_handle("null"),
            other if self.is_text_expr(other) => {
                let th = self.emit_expr_text(other)?;
                let fref = self.refs.ext["zeng_rt_json_quote"];
                let c = self.builder.ins().call(fref, &[th]);
                Ok(self.builder.inst_results(c)[0])
            }
            other => {
                let v = self.emit_expr_f64(other)?;
                let fref = self.refs.ext["zeng_rt_num_to_str"];
                let c = self.builder.ins().call(fref, &[v]);
                Ok(self.builder.inst_results(c)[0])
            }
        }
    }

    fn emit_json_literal(&mut self, pairs: &[(String, Expr)]) -> Result<Value, String> {
        let mut acc = self.emit_str_lit_handle("{")?;
        for (i, (k, v)) in pairs.iter().enumerate() {
            let prefix = if i > 0 {
                format!(",\"{}\":", k.replace('\\', "\\\\").replace('"', "\\\""))
            } else {
                format!("\"{}\":", k.replace('\\', "\\\\").replace('"', "\\\""))
            };
            let kh = self.emit_str_lit_handle(&prefix)?;
            let c1 = self.builder.ins().call(self.refs.str_concat, &[acc, kh]);
            acc = self.builder.inst_results(c1)[0];
            let vh = self.emit_json_value(v)?;
            let c2 = self.builder.ins().call(self.refs.str_concat, &[acc, vh]);
            acc = self.builder.inst_results(c2)[0];
        }
        let close = self.emit_str_lit_handle("}")?;
        let c = self.builder.ins().call(self.refs.str_concat, &[acc, close]);
        Ok(self.builder.inst_results(c)[0])
    }

    fn emit_expr_text(&mut self, expr: &Expr) -> Result<Value, String> {
        match expr {
            Expr::Str(s) => self.emit_interp_text(s),
            Expr::Null | Expr::Undefined => Ok(self.builder.ins().iconst(self.ptr_ty, 0)),
            Expr::Weak(inner) => {
                let target_h = self.emit_expr_ptr(inner)?;
                let c = self.builder.ins().call(self.refs.ext["zeng_rt_weak_new"], &[target_h]);
                Ok(self.builder.inst_results(c)[0])
            }
            Expr::Spawn(inner) => {
                let cl_h = self.emit_closure_handle(inner)?;
                let ret_is_ptr = match self.expr_type(inner) {
                    TypeName::Func(_, r) => is_ptr_type(&r),
                    other => is_ptr_type(&other),
                };
                let sym = if ret_is_ptr { "zeng_rt_task_spawn_ptr" } else { "zeng_rt_task_spawn_f64" };
                let c = self.builder.ins().call(self.refs.ext[sym], &[cl_h]);
                Ok(self.builder.inst_results(c)[0])
            }
            Expr::Await(inner) => {
                let th = self.emit_expr_ptr(inner)?;
                let c = self.builder.ins().call(self.refs.ext["zeng_rt_task_await_ptr"], &[th]);
                Ok(self.builder.inst_results(c)[0])
            }
            Expr::ObjectLiteral(pairs) => self.emit_json_literal(pairs),
            Expr::Member { object, name } => {
                if let TypeName::Custom(sname) = self.expr_type(object) {
                    if let Some(fields) = self.struct_defs.get(&sname) {
                        if let Some(idx) = fields.iter().position(|(f, _)| f == name) {
                            let oh = self.emit_expr_ptr(object)?;
                            let idx_v = self.builder.ins().iconst(types::I64, idx as i64);
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_struct_get_ptr"], &[oh, idx_v]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                    }
                }
                self.emit_str_lit_handle("")
            }
            Expr::Index { object, index } => {
                if let Expr::Ident(n) = object.as_ref() {
                    if let Some(&lv) = self.text_lists.get(n) {
                        let lh = self.builder.use_var(lv);
                        let iv = self.emit_expr_f64(index)?;
                        let fref = self.refs.ext["zeng_rt_slist_get"];
                        let c = self.builder.ins().call(fref, &[lh, iv]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if let Some(&mv) = self.pmaps.get(n) {
                        let mh = self.builder.use_var(mv);
                        let kh = self.emit_expr_text(index)?;
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_pmap_get"], &[mh, kh]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                }
                let ty = self.expr_type(object);
                if matches!(ty, TypeName::Map(_)) || matches!(ty, TypeName::List(_)) {
                    return self.emit_expr_ptr(expr);
                }
                self.emit_str_lit_handle("")
            }
            Expr::Ident(n) => {
                if self.refs.shared_text_vars.contains(n) {
                    let (p, l) = self.emit_string_ptr(n)?;
                    let kh = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                    let kh_v = self.builder.inst_results(kh)[0];
                    let fref = self.refs.ext["zeng_rt_win_get_text"];
                    let c = self.builder.ins().call(fref, &[kh_v]);
                    Ok(self.builder.inst_results(c)[0])
                } else if let Some(&tv) = self.text_vars.get(n) {
                    Ok(self.builder.use_var(tv))
                } else if let Some(&pv) = self.ptr_vars.get(n) {
                    Ok(self.builder.use_var(pv))
                } else {
                    let (p, l) = self.emit_string_ptr("")?;
                    let c = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                    Ok(self.builder.inst_results(c)[0])
                }
            }
            Expr::Binary {
                left,
                op: BinOp::Coalesce,
                right,
            } => {
                let lh = self.emit_expr_text(left)?;
                let zero = self.builder.ins().iconst(self.ptr_ty, 0);
                let is_null = self.builder.ins().icmp(cranelift_codegen::ir::condcodes::IntCC::Equal, lh, zero);
                let null_blk = self.builder.create_block();
                let ok_blk = self.builder.create_block();
                let merge_blk = self.builder.create_block();
                self.builder.append_block_param(merge_blk, self.ptr_ty);
                self.builder.ins().brif(is_null, null_blk, &[], ok_blk, &[]);
                self.builder.switch_to_block(null_blk);
                self.builder.seal_block(null_blk);
                let rh = self.emit_expr_text(right)?;
                self.builder.ins().jump(merge_blk, &[rh.into()]);
                self.builder.switch_to_block(ok_blk);
                self.builder.seal_block(ok_blk);
                self.builder.ins().jump(merge_blk, &[lh.into()]);
                self.builder.switch_to_block(merge_blk);
                self.builder.seal_block(merge_blk);
                Ok(self.builder.block_params(merge_blk)[0])
            }
            Expr::Binary {
                left,
                op: BinOp::Add,
                right,
            } => {
                let lh = self.emit_expr_text(left)?;
                let rh = self.emit_expr_text(right)?;
                let c = self.builder.ins().call(self.refs.str_concat, &[lh, rh]);
                Ok(self.builder.inst_results(c)[0])
            }
            Expr::Call { callee, type_args, args, .. } => {
                if let Expr::Ident(n) = callee.as_ref() {
                    if n == "typeof" {
                        let kind = match args.first().map(|a| &a.value) {
                            Some(Expr::Str(_)) => "text",
                            Some(Expr::Number(_, _)) => "num",
                            Some(Expr::Bool(_)) => "bool",
                            Some(Expr::Null) => "null",
                            Some(Expr::Undefined) => "undefined",
                            Some(Expr::ListLiteral(_)) => "list",
                            Some(Expr::ObjectLiteral(_)) => "object",
                            Some(Expr::ArrowFn { .. } | Expr::Closure { .. }) => "func",
                            Some(Expr::Ident(v)) if self.text_vars.contains_key(v) => "text",
                            Some(Expr::Ident(v)) if self.lists.contains_key(v) || self.text_lists.contains_key(v) || self.plists.contains_key(v) => "list",
                            Some(Expr::Ident(v)) if self.maps.contains_key(v) || self.pmaps.contains_key(v) => "map",
                            Some(Expr::Ident(v)) if self.struct_vars.contains_key(v) => "struct",
                            Some(Expr::Ident(v)) if matches!(self.var_types.get(v), Some(TypeName::Func(_, _))) => "func",
                            Some(e) if self.is_text_expr(e) => "text",
                            Some(_) => "num",
                            None => "undefined",
                        };
                        return self.emit_str_lit_handle(kind);
                    }
                    let lookup = if type_args.is_empty() { n.clone() } else { crate::mono::mangle_name(n, type_args) };
                    if let Some(&fref) = self.refs.user_funcs.get(&lookup) {
                        if let Some(meta) = self.refs.user_fn_meta.get(&lookup).cloned() {
                            if meta.ret_is_text {
                                let mut vals = Vec::with_capacity(meta.param_tys.len());
                                for (i, pty) in meta.param_tys.iter().enumerate() {
                                    let expr_opt = args.get(i).map(|a| &a.value).or_else(|| meta.defaults.get(i).and_then(|d| d.as_ref()));
                                    if is_ptr_type(pty) {
                                        vals.push(if let Some(e) = expr_opt { self.emit_expr_ptr(e)? } else { self.emit_str_lit_handle("")? });
                                    } else {
                                        vals.push(if let Some(e) = expr_opt { self.emit_expr_f64(e)? } else { self.builder.ins().f64const(0.0) });
                                    }
                                }
                                let c = self.builder.ins().call(fref, &vals);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                        }
                    }
                    if let Some(TypeName::Func(ptys, rty)) = self.var_types.get(n).cloned() {
                        if let Some(&pv) = self.ptr_vars.get(n) {
                            let cl_h = self.builder.use_var(pv);
                            return self.emit_closure_call_raw(cl_h, args, &ptys, &rty);
                        }
                    }
                }
                if matches!(self.expr_type(callee), TypeName::Func(_, _)) && !matches!(callee.as_ref(), Expr::Ident(n) if self.refs.user_funcs.contains_key(n)) {
                    if let TypeName::Func(ptys, rty) = self.expr_type(callee) {
                        let cl_h = self.emit_closure_handle(callee)?;
                        return self.emit_closure_call_raw(cl_h, args, &ptys, &rty);
                    }
                }
                if matches!(callee.as_ref(), Expr::Ident(n) if n == "toText") {
                    if let Some(a) = args.first() {
                        if self.is_text_expr(&a.value) {
                            return self.emit_expr_text(&a.value);
                        }
                        let v = self.emit_expr_f64(&a.value)?;
                        let fref = self.refs.ext["zeng_rt_num_to_str"];
                        let c = self.builder.ins().call(fref, &[v]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    return self.emit_str_lit_handle("");
                }
                if let Expr::Member { object, name } = callee.as_ref() {
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "req") {
                        let a0 = if let Some(a) = args.first() {
                            Some(self.emit_expr_text(&a.value)?)
                        } else {
                            None
                        };
                        let a1 = if let Some(a) = args.get(1) {
                            Some(self.emit_expr_text(&a.value)?)
                        } else {
                            None
                        };
                        let (sym, call_args): (&str, Vec<Value>) = match name.as_str() {
                            "method" => ("zeng_rt_req_method", vec![]),
                            "path" => ("zeng_rt_req_path", vec![]),
                            "body" => ("zeng_rt_req_body", vec![]),
                            "param" => ("zeng_rt_req_param", vec![a0.unwrap_or(self.emit_str_lit_handle("")?)]),
                            "query" => ("zeng_rt_req_query", vec![a0.unwrap_or(self.emit_str_lit_handle("")?)]),
                            "queryOr" => (
                                "zeng_rt_req_query_or",
                                vec![
                                    a0.unwrap_or(self.emit_str_lit_handle("")?),
                                    a1.unwrap_or(self.emit_str_lit_handle("")?),
                                ],
                            ),
                            "header" => ("zeng_rt_req_header", vec![a0.unwrap_or(self.emit_str_lit_handle("")?)]),
                            "cookie" => ("zeng_rt_req_cookie", vec![a0.unwrap_or(self.emit_str_lit_handle("")?)]),
                            "form" => ("zeng_rt_req_form", vec![a0.unwrap_or(self.emit_str_lit_handle("")?)]),
                            "json" => ("zeng_rt_req_json", vec![a0.unwrap_or(self.emit_str_lit_handle("")?)]),
                            "jsonOr" => (
                                "zeng_rt_req_json_or",
                                vec![
                                    a0.unwrap_or(self.emit_str_lit_handle("")?),
                                    a1.unwrap_or(self.emit_str_lit_handle("")?),
                                ],
                            ),
                            _ => return self.emit_str_lit_handle(""),
                        };
                        let fref = self.refs.ext[sym];
                        let c = self.builder.ins().call(fref, &call_args);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "res") {
                        match name.as_str() {
                            "ok" | "html" | "json" | "file" | "redirect" => {
                                let bh = if let Some(a) = args.first() {
                                    self.emit_expr_text(&a.value)?
                                } else {
                                    self.emit_str_lit_handle("")?
                                };
                                let sym = match name.as_str() {
                                    "ok" => "zeng_rt_res_ok",
                                    "html" => "zeng_rt_res_html",
                                    "json" => "zeng_rt_res_json",
                                    "file" => "zeng_rt_res_file",
                                    _ => "zeng_rt_res_redirect",
                                };
                                let fref = self.refs.ext[sym];
                                let c = self.builder.ins().call(fref, &[bh]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            "error" => {
                                let code = if let Some(a) = args.first() {
                                    self.emit_expr_f64(&a.value)?
                                } else {
                                    self.builder.ins().f64const(400.0)
                                };
                                let msg = if let Some(a) = args.get(1) {
                                    self.emit_expr_text(&a.value)?
                                } else {
                                    self.emit_str_lit_handle("error")?
                                };
                                let fref = self.refs.ext["zeng_rt_res_error"];
                                let c = self.builder.ins().call(fref, &[code, msg]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            _ => {}
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "store") {
                        match name.as_str() {
                            "get" | "allJson" => {
                                let kh = if let Some(a) = args.first() {
                                    self.emit_expr_text(&a.value)?
                                } else {
                                    self.emit_str_lit_handle("")?
                                };
                                let sym = if name == "get" {
                                    "zeng_rt_store_get"
                                } else {
                                    "zeng_rt_store_all_json"
                                };
                                let fref = self.refs.ext[sym];
                                let c = self.builder.ins().call(fref, &[kh]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            "getOr" => {
                                let kh = if let Some(a) = args.first() {
                                    self.emit_expr_text(&a.value)?
                                } else {
                                    self.emit_str_lit_handle("")?
                                };
                                let dh = if let Some(a) = args.get(1) {
                                    self.emit_expr_text(&a.value)?
                                } else {
                                    self.emit_str_lit_handle("")?
                                };
                                let fref = self.refs.ext["zeng_rt_store_get_or"];
                                let c = self.builder.ins().call(fref, &[kh, dh]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            _ => {}
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "regex") {
                        let a0 = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let a1 = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        match name.as_str() {
                            "find" => {
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_regex_find"], &[a0, a1]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            "replace" => {
                                let a2 = if let Some(a) = args.get(2) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_regex_replace"], &[a0, a1, a2]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            _ => {}
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "db") {
                        let dh = if let Some(a) = args.first() { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                        let sh = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        return match name.as_str() {
                            "query" => {
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_db_query_json"], &[dh, sh]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "queryParams" => {
                                let ph = if let Some(a) = args.get(2) { self.emit_text_list_handle(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_db_query_params_json"], &[dh, sh, ph]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "scalar" | "queryScalar" => {
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_db_query_scalar"], &[dh, sh]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            _ => self.emit_str_lit_handle(""),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "bytes") {
                        let bh = if let Some(a) = args.first() { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                        return match name.as_str() {
                            "toText" => {
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_bytes_to_text"], &[bh]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "toHex" => {
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_bytes_to_hex"], &[bh]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            _ => self.emit_str_lit_handle(""),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "dialog") {
                        return match name.as_str() {
                            "openFile" | "saveFile" => {
                                let t = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let f = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let sym = if name == "openFile" { "zeng_rt_dialog_open_file" } else { "zeng_rt_dialog_save_file" };
                                let c = self.builder.ins().call(self.refs.ext[sym], &[t, f]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            _ => self.emit_str_lit_handle(""),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "clipboard") && name == "get" {
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_clipboard_get"], &[]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "csv") {
                        let a0 = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        return match name.as_str() {
                            "parse" => {
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_csv_parse_json"], &[a0]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "readFile" => {
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_csv_read_file_json"], &[a0]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            _ => self.emit_str_lit_handle("[]"),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "toml") {
                        let a0 = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        return match name.as_str() {
                            "get" => {
                                let a1 = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_toml_get"], &[a0, a1]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "toJson" => {
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_toml_to_json"], &[a0]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            _ => self.emit_str_lit_handle(""),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "zip") && name == "readText" {
                        let zp = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let en = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_zip_read_text"], &[zp, en]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "process") && name == "run" {
                        let cmd = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_process_run"], &[cmd]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "ws") && name == "recv" {
                        let wh = if let Some(a) = args.first() { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_ws_recv"], &[wh]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "http") && name == "request" {
                        let m = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("GET")? };
                        let u = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let b = if let Some(a) = args.get(2) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let h = if let Some(a) = args.get(3) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("{}")? };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_http_request"], &[m, u, b, h]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(self.expr_type(object), TypeName::Generic(ref b, _) if b == "Channel") && matches!(name.as_str(), "recv" | "tryRecv") {
                        let ch = self.emit_expr_ptr(object)?;
                        let sym = if name == "recv" { "zeng_rt_chan_recv_ptr" } else { "zeng_rt_chan_try_recv_ptr" };
                        let c = self.builder.ins().call(self.refs.ext[sym], &[ch]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(self.expr_type(object), TypeName::Generic(ref b, _) if b == "Mutex") && name == "get" {
                        let mh = self.emit_expr_ptr(object)?;
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_mutex_get_ptr"], &[mh]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "crypto") {
                        return match name.as_str() {
                            "uuid" => { let c = self.builder.ins().call(self.refs.ext["zeng_rt_crypto_uuid"], &[]); Ok(self.builder.inst_results(c)[0]) }
                            "sha256" => { let a0 = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? }; let c = self.builder.ins().call(self.refs.ext["zeng_rt_crypto_sha256"], &[a0]); Ok(self.builder.inst_results(c)[0]) }
                            "hmac" => { let a0 = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? }; let a1 = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? }; let c = self.builder.ins().call(self.refs.ext["zeng_rt_crypto_hmac"], &[a0, a1]); Ok(self.builder.inst_results(c)[0]) }
                            "token" => { let n = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(16.0) }; let c = self.builder.ins().call(self.refs.ext["zeng_rt_crypto_token"], &[n]); Ok(self.builder.inst_results(c)[0]) }
                            "base64Encode" => { let a0 = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? }; let c = self.builder.ins().call(self.refs.ext["zeng_rt_crypto_b64_enc"], &[a0]); Ok(self.builder.inst_results(c)[0]) }
                            "base64Decode" => { let a0 = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? }; let c = self.builder.ins().call(self.refs.ext["zeng_rt_crypto_b64_dec"], &[a0]); Ok(self.builder.inst_results(c)[0]) }
                            _ => self.emit_str_lit_handle(""),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "auth") {
                        let a0 = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        return match name.as_str() {
                            "hashPassword" => { let c = self.builder.ins().call(self.refs.ext["zeng_rt_auth_hash_pw"], &[a0]); Ok(self.builder.inst_results(c)[0]) }
                            "sign" => { let a1 = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? }; let c = self.builder.ins().call(self.refs.ext["zeng_rt_auth_sign"], &[a0, a1]); Ok(self.builder.inst_results(c)[0]) }
                            "verify" => { let a1 = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? }; let c = self.builder.ins().call(self.refs.ext["zeng_rt_auth_verify"], &[a0, a1]); Ok(self.builder.inst_results(c)[0]) }
                            _ => self.emit_str_lit_handle(""),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "http") {
                        let m = self.emit_str_lit_handle(&name.to_uppercase())?;
                        let u = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let b = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_http_client_req"], &[m, u, b]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "json") {
                        let a0 = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        return match name.as_str() {
                            "get" => { let a1 = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? }; let c = self.builder.ins().call(self.refs.ext["zeng_rt_json_get"], &[a0, a1]); Ok(self.builder.inst_results(c)[0]) }
                            "pretty" => { let c = self.builder.ins().call(self.refs.ext["zeng_rt_json_pretty"], &[a0]); Ok(self.builder.inst_results(c)[0]) }
                            _ => self.emit_str_lit_handle(""),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "time") {
                        return match name.as_str() {
                            "iso" => { let c = self.builder.ins().call(self.refs.ext["zeng_rt_time_iso"], &[]); Ok(self.builder.inst_results(c)[0]) }
                            "format" => { let a0 = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("YYYY-MM-DD HH:mm:ss")? }; let c = self.builder.ins().call(self.refs.ext["zeng_rt_time_format"], &[a0]); Ok(self.builder.inst_results(c)[0]) }
                            _ => self.emit_str_lit_handle(""),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "url") {
                        let a0 = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let sym = if name == "encode" { "zeng_rt_url_encode" } else { "zeng_rt_url_decode" };
                        let c = self.builder.ins().call(self.refs.ext[sym], &[a0]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "path") {
                        let a0 = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        return match name.as_str() {
                            "join" => { let a1 = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? }; let c = self.builder.ins().call(self.refs.ext["zeng_rt_path_join"], &[a0, a1]); Ok(self.builder.inst_results(c)[0]) }
                            "ext" => { let c = self.builder.ins().call(self.refs.ext["zeng_rt_path_ext"], &[a0]); Ok(self.builder.inst_results(c)[0]) }
                            "name" => { let c = self.builder.ins().call(self.refs.ext["zeng_rt_path_name"], &[a0]); Ok(self.builder.inst_results(c)[0]) }
                            "dir" => { let c = self.builder.ins().call(self.refs.ext["zeng_rt_path_dir"], &[a0]); Ok(self.builder.inst_results(c)[0]) }
                            _ => self.emit_str_lit_handle(""),
                        };
                    }
                    if name == "join" {
                        let sep = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle(",")? };
                        if let Expr::Ident(ln) = object.as_ref() {
                            if let Some(&lv) = self.lists.get(ln) {
                                let lh = self.builder.use_var(lv);
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_list_join"], &[lh, sep]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            if let Some(&lv) = self.text_lists.get(ln) {
                                let lh = self.builder.use_var(lv);
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_slist_join"], &[lh, sep]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                        }
                    }
                    if name == "pop" {
                        if let Expr::Ident(ln) = object.as_ref() {
                            if let Some(&lv) = self.text_lists.get(ln) {
                                let lh = self.builder.use_var(lv);
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_slist_pop"], &[lh]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                        }
                    }
                    if matches!(name.as_str(), "slice" | "repeat" | "padStart" | "padEnd" | "charAt" | "replaceAll") {
                        let oh = self.emit_expr_text(object)?;
                        return match name.as_str() {
                            "slice" => {
                                let a0 = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                let a1 = if let Some(a) = args.get(1) { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(1_000_000.0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_str_slice"], &[oh, a0, a1]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "repeat" => {
                                let n = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(1.0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_str_repeat"], &[oh, n]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "padStart" | "padEnd" => {
                                let n = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                let f = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle(" ")? };
                                let sym = if name == "padStart" { "zeng_rt_str_pad_start" } else { "zeng_rt_str_pad_end" };
                                let c = self.builder.ins().call(self.refs.ext[sym], &[oh, n, f]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "charAt" => {
                                let i = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_str_char_at"], &[oh, i]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            _ => {
                                let old_h = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let new_h = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_str_replace_all"], &[oh, old_h, new_h]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                        };
                    }
                    if name == "upper" || name == "lower" || name == "trim" {
                        let oh = self.emit_expr_text(object)?;
                        let fref = match name.as_str() {
                            "upper" => self.refs.str_upper,
                            "lower" => self.refs.str_lower,
                            _ => self.refs.str_trim,
                        };
                        let c = self.builder.ins().call(fref, &[oh]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if name == "replace" {
                        let oh = self.emit_expr_text(object)?;
                        let old_h = if let Some(a) = args.first() {
                            self.emit_expr_text(&a.value)?
                        } else {
                            let (p, l) = self.emit_string_ptr("")?;
                            let c = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                            self.builder.inst_results(c)[0]
                        };
                        let new_h = if let Some(a) = args.get(1) {
                            self.emit_expr_text(&a.value)?
                        } else {
                            let (p, l) = self.emit_string_ptr("")?;
                            let c = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                            self.builder.inst_results(c)[0]
                        };
                        let c = self
                            .builder
                            .ins()
                            .call(self.refs.str_replace, &[oh, old_h, new_h]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "sys") {
                        return match name.as_str() {
                            "env" => {
                                let kh = if let Some(a) = args.first() {
                                    self.emit_expr_text(&a.value)?
                                } else {
                                    let (p, l) = self.emit_string_ptr("")?;
                                    let c = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                                    self.builder.inst_results(c)[0]
                                };
                                let fref = self.refs.ext["zeng_rt_sys_env"];
                                let c = self.builder.ins().call(fref, &[kh]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "os" => {
                                let fref = self.refs.ext["zeng_rt_sys_os"];
                                let c = self.builder.ins().call(fref, &[]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "cwd" => {
                                let fref = self.refs.ext["zeng_rt_sys_cwd"];
                                let c = self.builder.ins().call(fref, &[]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "exec" => {
                                let ch = if let Some(a) = args.first() {
                                    self.emit_expr_text(&a.value)?
                                } else {
                                    self.emit_str_lit_handle("")?
                                };
                                let fref = self.refs.ext["zeng_rt_sys_exec"];
                                let c = self.builder.ins().call(fref, &[ch]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "arg" => {
                                let idx = if let Some(a) = args.first() {
                                    self.emit_expr_f64(&a.value)?
                                } else {
                                    self.builder.ins().f64const(0.0)
                                };
                                let fref = self.refs.ext["zeng_rt_sys_arg"];
                                let c = self.builder.ins().call(fref, &[idx]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            _ => {
                                let (p, l) = self.emit_string_ptr("")?;
                                let c = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "ffi") {
                        return match name.as_str() {
                            "readText" => {
                                let p = if let Some(a) = args.first() {
                                    self.emit_expr_f64(&a.value)?
                                } else {
                                    self.builder.ins().f64const(0.0)
                                };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_ffi_read_text"], &[p]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "callText" => {
                                let fid = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                let sig = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let mut nums = Vec::new();
                                let mut strs = Vec::new();
                                for a in args.iter().skip(2) {
                                    if self.is_text_expr(&a.value) {
                                        strs.push(self.emit_expr_text(&a.value)?);
                                    } else {
                                        nums.push(self.emit_expr_f64(&a.value)?);
                                    }
                                }
                                while nums.len() < 2 { nums.push(self.builder.ins().f64const(0.0)); }
                                while strs.len() < 2 { strs.push(self.emit_str_lit_handle("")?); }
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_ffi_call_text"], &[fid, sig, nums[0], nums[1], strs[0], strs[1]]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            _ => self.emit_str_lit_handle(""),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "key") && name == "down" {
                        let kh = if let Some(a) = args.first() {
                            self.emit_expr_text(&a.value)?
                        } else {
                            let (p, l) = self.emit_string_ptr("")?;
                            let c = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                            self.builder.inst_results(c)[0]
                        };
                        let fref = self.refs.ext["zeng_rt_key_down"];
                        let c = self.builder.ins().call(fref, &[kh]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    // Struct method returning text: p.method(...)
                    if let TypeName::Custom(tname) = self.expr_type(object) {
                        let mkey = (tname, name.clone());
                        if let (Some(&fref), Some(meta)) = (
                            self.refs.struct_methods.get(&mkey),
                            self.refs.struct_method_meta.get(&mkey).cloned(),
                        ) {
                            if meta.ret_is_text {
                                let this_v = self.emit_expr_ptr(object)?;
                                let mut vals = Vec::with_capacity(1 + meta.param_tys.len());
                                vals.push(this_v);
                                for (i, pty) in meta.param_tys.iter().enumerate() {
                                    let expr_opt = args.get(i).map(|a| &a.value).or_else(|| meta.defaults.get(i).and_then(|d| d.as_ref()));
                                    if is_ptr_type(pty) {
                                        vals.push(if let Some(e) = expr_opt { self.emit_expr_ptr(e)? } else { self.emit_str_lit_handle("")? });
                                    } else {
                                        vals.push(if let Some(e) = expr_opt { self.emit_expr_f64(e)? } else { self.builder.ins().f64const(0.0) });
                                    }
                                }
                                let c = self.builder.ins().call(fref, &vals);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "hit") {
                        if name == "rect" && args.len() >= 8 {
                            let mut vals = Vec::with_capacity(8);
                            for a in &args[..8] {
                                vals.push(self.emit_expr_f64(&a.value)?);
                            }
                            let fref = self.refs.ext["zeng_rt_hit_rect"];
                            let c = self.builder.ins().call(fref, &vals);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                        if name == "circle" && args.len() >= 6 {
                            let mut vals = Vec::with_capacity(6);
                            for a in &args[..6] {
                                vals.push(self.emit_expr_f64(&a.value)?);
                            }
                            let fref = self.refs.ext["zeng_rt_hit_circle"];
                            let c = self.builder.ins().call(fref, &vals);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "fs")
                        && name == "readText"
                    {
                        let ph = if let Some(a) = args.first() {
                            self.emit_expr_text(&a.value)?
                        } else {
                            let (p, l) = self.emit_string_ptr("")?;
                            let c = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                            self.builder.inst_results(c)[0]
                        };
                        let c = self.builder.ins().call(self.refs.fs_read_text, &[ph]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                }
                let (p, l) = self.emit_string_ptr("")?;
                let c = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                Ok(self.builder.inst_results(c)[0])
            }
            Expr::Ternary {
                cond,
                then_expr,
                else_expr,
            } => {
                let c = self.emit_expr_bool(cond)?;
                let then_blk = self.builder.create_block();
                let else_blk = self.builder.create_block();
                let merge_blk = self.builder.create_block();
                self.builder.append_block_param(merge_blk, self.ptr_ty);
                self.builder
                    .ins()
                    .brif(c, then_blk, &[], else_blk, &[]);
                self.builder.switch_to_block(then_blk);
                self.builder.seal_block(then_blk);
                let tv = self.emit_expr_text(then_expr)?;
                self.builder.ins().jump(merge_blk, &[tv.into()]);
                self.builder.switch_to_block(else_blk);
                self.builder.seal_block(else_blk);
                let ev = self.emit_expr_text(else_expr)?;
                self.builder.ins().jump(merge_blk, &[ev.into()]);
                self.builder.switch_to_block(merge_blk);
                self.builder.seal_block(merge_blk);
                Ok(self.builder.block_params(merge_blk)[0])
            }
            _ => {
                let (p, l) = self.emit_string_ptr("")?;
                let c = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                Ok(self.builder.inst_results(c)[0])
            }
        }
    }

    fn emit_expr_bool(&mut self, expr: &Expr) -> Result<Value, String> {
        match expr {
            Expr::Bool(b) => Ok(self.builder.ins().iconst(types::I8, if *b { 1 } else { 0 })),
            Expr::Member { object, name } if name == "NaN" => {
                let v = self.emit_expr_f64(object)?;
                Ok(self.builder.ins().fcmp(FloatCC::Unordered, v, v))
            }
            Expr::Unary {
                op: UnaryOp::Not,
                operand,
            } => {
                let b = self.emit_expr_bool(operand)?;
                let one = self.builder.ins().iconst(types::I8, 1);
                Ok(self.builder.ins().bxor(b, one))
            }
            Expr::Binary { left, op, right } => match op {
                BinOp::And => {
                    let lb = self.emit_expr_bool(left)?;
                    let rb = self.emit_expr_bool(right)?;
                    Ok(self.builder.ins().band(lb, rb))
                }
                BinOp::Or => {
                    let lb = self.emit_expr_bool(left)?;
                    let rb = self.emit_expr_bool(right)?;
                    Ok(self.builder.ins().bor(lb, rb))
                }
                BinOp::Eq | BinOp::NotEq | BinOp::Lt | BinOp::LtEq | BinOp::Gt | BinOp::GtEq => {
                    if matches!(op, BinOp::Eq | BinOp::NotEq)
                        && (matches!(left.as_ref(), Expr::Null) || matches!(right.as_ref(), Expr::Null))
                    {
                        let other = if matches!(left.as_ref(), Expr::Null) { right } else { left };
                        let is_null = if self.is_ptr_expr(other) {
                            let h = self.emit_expr_ptr(other)?;
                            let zero = self.builder.ins().iconst(self.ptr_ty, 0);
                            self.builder.ins().icmp(cranelift_codegen::ir::condcodes::IntCC::Equal, h, zero)
                        } else {
                            let v = self.emit_expr_f64(other)?;
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_is_null_f64"], &[v]);
                            self.builder.inst_results(c)[0]
                        };
                        return if *op == BinOp::Eq {
                            Ok(is_null)
                        } else {
                            let one = self.builder.ins().iconst(types::I8, 1);
                            Ok(self.builder.ins().bxor(is_null, one))
                        };
                    }
                    if matches!(op, BinOp::Eq | BinOp::NotEq)
                        && (self.is_text_expr(left) || self.is_text_expr(right))
                    {
                        let lh = self.emit_expr_text(left)?;
                        let rh = self.emit_expr_text(right)?;
                        let c = self.builder.ins().call(self.refs.str_eq, &[lh, rh]);
                        let eq = self.builder.inst_results(c)[0];
                        return if *op == BinOp::Eq {
                            Ok(eq)
                        } else {
                            let one = self.builder.ins().iconst(types::I8, 1);
                            Ok(self.builder.ins().bxor(eq, one))
                        };
                    }
                    let lv = self.emit_expr_f64(left)?;
                    let rv = self.emit_expr_f64(right)?;
                    let cc = match op {
                        BinOp::Eq => FloatCC::Equal,
                        BinOp::NotEq => FloatCC::NotEqual,
                        BinOp::Lt => FloatCC::LessThan,
                        BinOp::LtEq => FloatCC::LessThanOrEqual,
                        BinOp::Gt => FloatCC::GreaterThan,
                        BinOp::GtEq => FloatCC::GreaterThanOrEqual,
                        _ => unreachable!(),
                    };
                    Ok(self.builder.ins().fcmp(cc, lv, rv))
                }
                _ => {
                    let v = self.emit_expr_f64(expr)?;
                    let zero = self.builder.ins().f64const(0.0);
                    Ok(self.builder.ins().fcmp(FloatCC::NotEqual, v, zero))
                }
            },
            _ => {
                let v = self.emit_expr_f64(expr)?;
                let zero = self.builder.ins().f64const(0.0);
                Ok(self.builder.ins().fcmp(FloatCC::NotEqual, v, zero))
            }
        }
    }

    fn emit_expr_f64(&mut self, expr: &Expr) -> Result<Value, String> {
        match expr {
            Expr::Number(v, _) => Ok(self.builder.ins().f64const(*v)),
            Expr::Bool(b) => Ok(self.builder.ins().f64const(if *b { 1.0 } else { 0.0 })),
            Expr::Null | Expr::Undefined => {
                let c = self.builder.ins().call(self.refs.ext["zeng_rt_null_f64"], &[]);
                Ok(self.builder.inst_results(c)[0])
            }
            Expr::Await(inner) => {
                let th = self.emit_expr_ptr(inner)?;
                let c = self.builder.ins().call(self.refs.ext["zeng_rt_task_await_f64"], &[th]);
                Ok(self.builder.inst_results(c)[0])
            }
            Expr::Ident(name) => {
                if self.refs.shared_vars.contains(name) {
                    let (p, l) = self.emit_string_ptr(name)?;
                    let kh = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                    let kh_v = self.builder.inst_results(kh)[0];
                    let fref = self.refs.ext["zeng_rt_win_get_num"];
                    let c = self.builder.ins().call(fref, &[kh_v]);
                    return Ok(self.builder.inst_results(c)[0]);
                }
                let var = self.ensure_var(name);
                Ok(self.builder.use_var(var))
            }
            Expr::Unary { op, operand } => match op {
                UnaryOp::Neg => {
                    let v = self.emit_expr_f64(operand)?;
                    Ok(self.builder.ins().fneg(v))
                }
                UnaryOp::Not => {
                    let v = self.emit_expr_f64(operand)?;
                    let zero = self.builder.ins().f64const(0.0);
                    let cmp = self.builder.ins().fcmp(FloatCC::Equal, v, zero);
                    let i = self.builder.ins().uextend(types::I64, cmp);
                    Ok(self.builder.ins().fcvt_from_uint(types::F64, i))
                }
                UnaryOp::Fact => {
                    let v = self.emit_expr_f64(operand)?;
                    let fref = self.refs.ext["zeng_rt_math_fact"];
                    let call = self.builder.ins().call(fref, &[v]);
                    Ok(self.builder.inst_results(call)[0])
                }
            },
            Expr::Binary { left, op, right } => match op {
                BinOp::Coalesce => {
                    let lv = self.emit_expr_f64(left)?;
                    let c = self.builder.ins().call(self.refs.ext["zeng_rt_is_null_f64"], &[lv]);
                    let is_null = self.builder.inst_results(c)[0];
                    let null_blk = self.builder.create_block();
                    let ok_blk = self.builder.create_block();
                    let merge_blk = self.builder.create_block();
                    self.builder.append_block_param(merge_blk, types::F64);
                    self.builder.ins().brif(is_null, null_blk, &[], ok_blk, &[]);
                    self.builder.switch_to_block(null_blk);
                    self.builder.seal_block(null_blk);
                    let rv = self.emit_expr_f64(right)?;
                    self.builder.ins().jump(merge_blk, &[rv.into()]);
                    self.builder.switch_to_block(ok_blk);
                    self.builder.seal_block(ok_blk);
                    self.builder.ins().jump(merge_blk, &[lv.into()]);
                    self.builder.switch_to_block(merge_blk);
                    self.builder.seal_block(merge_blk);
                    Ok(self.builder.block_params(merge_blk)[0])
                }
                BinOp::Add => {
                    let l = self.emit_expr_f64(left)?;
                    let r = self.emit_expr_f64(right)?;
                    Ok(self.builder.ins().fadd(l, r))
                }
                BinOp::Sub => {
                    let l = self.emit_expr_f64(left)?;
                    let r = self.emit_expr_f64(right)?;
                    Ok(self.builder.ins().fsub(l, r))
                }
                BinOp::Mul => {
                    let l = self.emit_expr_f64(left)?;
                    let r = self.emit_expr_f64(right)?;
                    Ok(self.builder.ins().fmul(l, r))
                }
                BinOp::Div => {
                    let l = self.emit_expr_f64(left)?;
                    let r = self.emit_expr_f64(right)?;
                    let call = self.builder.ins().call(self.refs.ext["zeng_rt_checked_div"], &[l, r]);
                    Ok(self.builder.inst_results(call)[0])
                }
                BinOp::Mod => {
                    let l = self.emit_expr_f64(left)?;
                    let r = self.emit_expr_f64(right)?;
                    let call = self.builder.ins().call(self.refs.ext["zeng_rt_checked_mod"], &[l, r]);
                    Ok(self.builder.inst_results(call)[0])
                }
                BinOp::Pow => {
                    let l = self.emit_expr_f64(left)?;
                    let r = self.emit_expr_f64(right)?;
                    let call = self.builder.ins().call(self.refs.math_pow, &[l, r]);
                    Ok(self.builder.inst_results(call)[0])
                }
                _ => {
                    let b = self.emit_expr_bool(expr)?;
                    let i = self.builder.ins().uextend(types::I64, b);
                    Ok(self.builder.ins().fcvt_from_uint(types::F64, i))
                }
            },
            Expr::Member { object, name } if name == "NaN" => {
                let v = self.emit_expr_f64(object)?;
                let cmp = self.builder.ins().fcmp(FloatCC::Unordered, v, v);
                let i = self.builder.ins().uextend(types::I64, cmp);
                Ok(self.builder.ins().fcvt_from_uint(types::F64, i))
            }
            Expr::Member { object, name } => {
                if matches!(object.as_ref(), Expr::Ident(n) if n == "mouse") {
                    match name.as_str() {
                        "x" => {
                            let fref = self.refs.ext["zeng_rt_mouse_x"];
                            let c = self.builder.ins().call(fref, &[]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                        "y" => {
                            let fref = self.refs.ext["zeng_rt_mouse_y"];
                            let c = self.builder.ins().call(fref, &[]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                        "down" => {
                            let fref = self.refs.ext["zeng_rt_mouse_down"];
                            let c = self.builder.ins().call(fref, &[]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                        _ => {}
                    }
                }
                if matches!(object.as_ref(), Expr::Ident(n) if n == "math") {
                    match name.as_str() {
                        "PI" => return Ok(self.builder.ins().f64const(std::f64::consts::PI)),
                        "E" => return Ok(self.builder.ins().f64const(std::f64::consts::E)),
                        "TAU" => return Ok(self.builder.ins().f64const(std::f64::consts::TAU)),
                        _ => {}
                    }
                }
                if let TypeName::Custom(sname) = self.expr_type(object) {
                    if let Some(fields) = self.struct_defs.get(&sname) {
                        if let Some(idx) = fields.iter().position(|(f, _)| f == name) {
                            let handle = self.emit_expr_ptr(object)?;
                            let idx_v = self.builder.ins().iconst(types::I64, idx as i64);
                            let call = self
                                .builder
                                .ins()
                                .call(self.refs.struct_get, &[handle, idx_v]);
                            return Ok(self.builder.inst_results(call)[0]);
                        }
                    }
                }
                Ok(self.builder.ins().f64const(0.0))
            }
            Expr::Call { callee, type_args, args, .. } => {
                if let Expr::Ident(fn_name) = callee.as_ref() {
                    if fn_name == "random" {
                        let lo = if let Some(a) = args.first() {
                            self.emit_expr_f64(&a.value)?
                        } else {
                            self.builder.ins().f64const(0.0)
                        };
                        let hi = if let Some(a) = args.get(1) {
                            self.emit_expr_f64(&a.value)?
                        } else {
                            self.builder.ins().f64const(1.0)
                        };
                        let call = self.builder.ins().call(self.refs.random_range, &[lo, hi]);
                        return Ok(self.builder.inst_results(call)[0]);
                    }
                    let lookup = if type_args.is_empty() { fn_name.clone() } else { crate::mono::mangle_name(fn_name, type_args) };
                    if let Some(&fref) = self.refs.user_funcs.get(&lookup) {
                        if let Some(meta) = self.refs.user_fn_meta.get(&lookup).cloned() {
                            let mut vals = Vec::with_capacity(meta.param_tys.len());
                            for (i, pty) in meta.param_tys.iter().enumerate() {
                                let expr_opt = args.get(i).map(|a| &a.value).or_else(|| meta.defaults.get(i).and_then(|d| d.as_ref()));
                                if is_ptr_type(pty) {
                                    vals.push(if let Some(e) = expr_opt { self.emit_expr_ptr(e)? } else { self.builder.ins().iconst(self.ptr_ty, 0) });
                                } else {
                                    vals.push(if let Some(e) = expr_opt { self.emit_expr_f64(e)? } else { self.builder.ins().f64const(0.0) });
                                }
                            }
                            let call = self.builder.ins().call(fref, &vals);
                            return Ok(self.builder.inst_results(call)[0]);
                        }
                        let mut vals = Vec::with_capacity(args.len());
                        for a in args {
                            vals.push(self.emit_expr_f64(&a.value)?);
                        }
                        let call = self.builder.ins().call(fref, &vals);
                        return Ok(self.builder.inst_results(call)[0]);
                    }
                    if let Some(TypeName::Func(ptys, rty)) = self.var_types.get(fn_name).cloned() {
                        if let Some(&pv) = self.ptr_vars.get(fn_name) {
                            let cl_h = self.builder.use_var(pv);
                            return self.emit_closure_call_raw(cl_h, args, &ptys, &rty);
                        }
                    }
                }
                if matches!(self.expr_type(callee), TypeName::Func(_, _)) && !matches!(callee.as_ref(), Expr::Ident(n) if self.refs.user_funcs.contains_key(n)) {
                    if let TypeName::Func(ptys, rty) = self.expr_type(callee) {
                        let cl_h = self.emit_closure_handle(callee)?;
                        return self.emit_closure_call_raw(cl_h, args, &ptys, &rty);
                    }
                }
                if let Expr::Member { object, name } = callee.as_ref() {
                    // Struct method returning f64: p.method(...)
                    if let TypeName::Custom(tname) = self.expr_type(object) {
                        let mkey = (tname, name.clone());
                        if let (Some(&fref), Some(meta)) = (
                            self.refs.struct_methods.get(&mkey),
                            self.refs.struct_method_meta.get(&mkey).cloned(),
                        ) {
                            if !meta.ret_ty.as_ref().is_some_and(is_ptr_type) && !meta.ret_is_text {
                                let this_v = self.emit_expr_ptr(object)?;
                                let mut vals = Vec::with_capacity(1 + meta.param_tys.len());
                                vals.push(this_v);
                                for (i, pty) in meta.param_tys.iter().enumerate() {
                                    let expr_opt = args.get(i).map(|a| &a.value).or_else(|| meta.defaults.get(i).and_then(|d| d.as_ref()));
                                    if is_ptr_type(pty) {
                                        vals.push(if let Some(e) = expr_opt { self.emit_expr_ptr(e)? } else { self.builder.ins().iconst(self.ptr_ty, 0) });
                                    } else {
                                        vals.push(if let Some(e) = expr_opt { self.emit_expr_f64(e)? } else { self.builder.ins().f64const(0.0) });
                                    }
                                }
                                let c = self.builder.ins().call(fref, &vals);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "db") {
                        let dh = if let Some(a) = args.first() { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                        return match name.as_str() {
                            "exec" => {
                                let sh = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_db_exec"], &[dh, sh]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "execParams" => {
                                let sh = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let ph = if let Some(a) = args.get(2) { self.emit_text_list_handle(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_db_exec_params"], &[dh, sh, ph]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "queryNum" => {
                                let sh = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_db_query_num"], &[dh, sh]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "begin" => { let c = self.builder.ins().call(self.refs.ext["zeng_rt_db_begin"], &[dh]); Ok(self.builder.inst_results(c)[0]) }
                            "commit" => { let c = self.builder.ins().call(self.refs.ext["zeng_rt_db_commit"], &[dh]); Ok(self.builder.inst_results(c)[0]) }
                            "rollback" => { let c = self.builder.ins().call(self.refs.ext["zeng_rt_db_rollback"], &[dh]); Ok(self.builder.inst_results(c)[0]) }
                            "close" => { self.builder.ins().call(self.refs.ext["zeng_rt_db_close"], &[dh]); Ok(self.builder.ins().f64const(0.0)) }
                            _ => Ok(self.builder.ins().f64const(0.0)),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "bytes") {
                        return match name.as_str() {
                            "len" => {
                                let bh = if let Some(a) = args.first() { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_bytes_len"], &[bh]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "get" => {
                                let bh = if let Some(a) = args.first() { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                                let idx = if let Some(a) = args.get(1) { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_bytes_get"], &[bh, idx]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "set" => {
                                let bh = if let Some(a) = args.first() { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                                let idx = if let Some(a) = args.get(1) { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                let val = if let Some(a) = args.get(2) { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                self.builder.ins().call(self.refs.ext["zeng_rt_bytes_set"], &[bh, idx, val]);
                                Ok(self.builder.ins().f64const(0.0))
                            }
                            "push" => {
                                let bh = if let Some(a) = args.first() { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                                let val = if let Some(a) = args.get(1) { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                self.builder.ins().call(self.refs.ext["zeng_rt_bytes_push"], &[bh, val]);
                                Ok(self.builder.ins().f64const(0.0))
                            }
                            "writeFile" => {
                                let p = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let bh = if let Some(a) = args.get(1) { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_bytes_write_file"], &[p, bh]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            _ => Ok(self.builder.ins().f64const(0.0)),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "csv") && name == "rowCount" {
                        let s = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_csv_row_count"], &[s]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "zip") {
                        return match name.as_str() {
                            "create" => {
                                let p = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_zip_create"], &[p]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "addText" => {
                                let p = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let en = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let ct = if let Some(a) = args.get(2) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_zip_add_text"], &[p, en, ct]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            _ => Ok(self.builder.ins().f64const(0.0)),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "process") {
                        return match name.as_str() {
                            "pid" => {
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_process_pid"], &[]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "exit" => {
                                let code = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                self.builder.ins().call(self.refs.ext["zeng_rt_process_exit"], &[code]);
                                Ok(self.builder.ins().f64const(0.0))
                            }
                            _ => Ok(self.builder.ins().f64const(0.0)),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "ws") {
                        return match name.as_str() {
                            "send" => {
                                let wh = if let Some(a) = args.first() { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                                let mh = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_ws_send"], &[wh, mh]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "close" => {
                                let wh = if let Some(a) = args.first() { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                                self.builder.ins().call(self.refs.ext["zeng_rt_ws_close"], &[wh]);
                                Ok(self.builder.ins().f64const(0.0))
                            }
                            "startEchoServer" => {
                                let p = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_ws_start_echo_server"], &[p]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            _ => Ok(self.builder.ins().f64const(0.0)),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "http") && name == "status" {
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_http_last_status"], &[]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "fs") && matches!(name.as_str(), "writeChunk" | "close") {
                        let fh = if let Some(a) = args.first() { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                        return if name == "writeChunk" {
                            let bh = if let Some(a) = args.get(1) { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_fs_write_chunk"], &[fh, bh]);
                            Ok(self.builder.inst_results(c)[0])
                        } else {
                            self.builder.ins().call(self.refs.ext["zeng_rt_fs_close"], &[fh]);
                            Ok(self.builder.ins().f64const(0.0))
                        };
                    }
                    if let TypeName::Generic(ref b, ref targs) = self.expr_type(object) {
                        if b == "Channel" {
                            let ch = self.emit_expr_ptr(object)?;
                            let elem_is_ptr = targs.first().is_some_and(is_ptr_type);
                            return match name.as_str() {
                                "send" => {
                                    if elem_is_ptr {
                                        let vh = if let Some(a) = args.first() { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                                        self.builder.ins().call(self.refs.ext["zeng_rt_chan_send_ptr"], &[ch, vh]);
                                    } else {
                                        let v = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                        self.builder.ins().call(self.refs.ext["zeng_rt_chan_send_f64"], &[ch, v]);
                                    }
                                    Ok(self.builder.ins().f64const(0.0))
                                }
                                "recv" => {
                                    let c = self.builder.ins().call(self.refs.ext["zeng_rt_chan_recv_f64"], &[ch]);
                                    Ok(self.builder.inst_results(c)[0])
                                }
                                "tryRecv" => {
                                    let c = self.builder.ins().call(self.refs.ext["zeng_rt_chan_try_recv_f64"], &[ch]);
                                    Ok(self.builder.inst_results(c)[0])
                                }
                                "close" => {
                                    self.builder.ins().call(self.refs.ext["zeng_rt_chan_close"], &[ch]);
                                    Ok(self.builder.ins().f64const(0.0))
                                }
                                _ => Ok(self.builder.ins().f64const(0.0)),
                            };
                        }
                        if b == "Mutex" {
                            let mh = self.emit_expr_ptr(object)?;
                            let elem_is_ptr = targs.first().is_some_and(is_ptr_type);
                            return match name.as_str() {
                                "get" => {
                                    let c = self.builder.ins().call(self.refs.ext["zeng_rt_mutex_get_f64"], &[mh]);
                                    Ok(self.builder.inst_results(c)[0])
                                }
                                "set" => {
                                    if elem_is_ptr {
                                        let vh = if let Some(a) = args.first() { self.emit_expr_ptr(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                                        self.builder.ins().call(self.refs.ext["zeng_rt_mutex_set_ptr"], &[mh, vh]);
                                    } else {
                                        let v = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                        self.builder.ins().call(self.refs.ext["zeng_rt_mutex_set_f64"], &[mh, v]);
                                    }
                                    Ok(self.builder.ins().f64const(0.0))
                                }
                                "update" => {
                                    let cl = if let Some(a) = args.first() { self.emit_closure_handle(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                                    let c = self.builder.ins().call(self.refs.ext["zeng_rt_mutex_update_f64"], &[mh, cl]);
                                    Ok(self.builder.inst_results(c)[0])
                                }
                                _ => Ok(self.builder.ins().f64const(0.0)),
                            };
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "arc") {
                        match name.as_str() {
                            "strongCount" => {
                                let h = if let Some(a) = args.first() {
                                    self.emit_expr_ptr(&a.value)?
                                } else {
                                    self.builder.ins().iconst(self.ptr_ty, 0)
                                };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_arc_strong_count"], &[h]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            "weakCount" => {
                                let h = if let Some(a) = args.first() {
                                    self.emit_expr_ptr(&a.value)?
                                } else {
                                    self.builder.ins().iconst(self.ptr_ty, 0)
                                };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_arc_weak_count"], &[h]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            "liveCount" => {
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_arc_live_count"], &[]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            "release" => {
                                if let Some(a) = args.first() {
                                    let h = self.emit_expr_ptr(&a.value)?;
                                    self.builder.ins().call(self.refs.ext["zeng_rt_arc_release"], &[h]);
                                    if let Expr::Ident(vname) = &a.value {
                                        let zero = self.builder.ins().iconst(self.ptr_ty, 0);
                                        if let Some(&pv) = self.ptr_vars.get(vname) {
                                            self.builder.def_var(pv, zero);
                                        }
                                        if let Some(&(sv, _)) = self.struct_vars.get(vname) {
                                            self.builder.def_var(sv, zero);
                                        }
                                        if let Some(&tv) = self.text_vars.get(vname) {
                                            self.builder.def_var(tv, zero);
                                        }
                                    }
                                }
                                return Ok(self.builder.ins().f64const(0.0));
                            }
                            _ => {}
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "vec") {
                        let a = |i: usize| args.get(i).map(|x| &x.value);
                        let (sym, nargs) = match name.as_str() {
                            "len2" => ("zeng_rt_vec_len2", 2),
                            "len3" => ("zeng_rt_vec_len3", 3),
                            "dot2" => ("zeng_rt_vec_dot2", 4),
                            "dot3" => ("zeng_rt_vec_dot3", 6),
                            "dist2" => ("zeng_rt_vec_dist2", 4),
                            "dist3" => ("zeng_rt_vec_dist3", 6),
                            "angle2" => ("zeng_rt_vec_angle2", 2),
                            _ => ("", 0),
                        };
                        if !sym.is_empty() {
                            let mut vals = Vec::with_capacity(nargs);
                            for i in 0..nargs {
                                vals.push(if let Some(e) = a(i) { self.emit_expr_f64(e)? } else { self.builder.ins().f64const(0.0) });
                            }
                            let c = self.builder.ins().call(self.refs.ext[sym], &vals);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "sys") {
                        if name == "argc" {
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_sys_argc"], &[]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                        if name == "execCode" {
                            let ch = if let Some(a) = args.first() {
                                self.emit_expr_text(&a.value)?
                            } else {
                                self.emit_str_lit_handle("")?
                            };
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_sys_exec_code"], &[ch]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "ffi") {
                        return match name.as_str() {
                            "open" => {
                                let p = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_ffi_open"], &[p]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "close" => {
                                let id = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_ffi_close"], &[id]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "sym" => {
                                let id = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                let nm = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_ffi_sym"], &[id, nm]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "alloc" => {
                                let b = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(1.0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_ffi_alloc"], &[b]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "free" => {
                                let p = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_ffi_free"], &[p]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "writeText" => {
                                let p = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                let s = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_ffi_write_text"], &[p, s]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "callNum" | "callVoid" => {
                                let fid = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                let sig = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let mut nums = Vec::new();
                                let mut strs = Vec::new();
                                for a in args.iter().skip(2) {
                                    if self.is_text_expr(&a.value) {
                                        strs.push(self.emit_expr_text(&a.value)?);
                                    } else {
                                        nums.push(self.emit_expr_f64(&a.value)?);
                                    }
                                }
                                while nums.len() < 4 { nums.push(self.builder.ins().f64const(0.0)); }
                                while strs.len() < 2 { strs.push(self.emit_str_lit_handle("")?); }
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_ffi_call_num"], &[fid, sig, nums[0], nums[1], nums[2], nums[3], strs[0], strs[1]]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            _ => Ok(self.builder.ins().f64const(0.0)),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "server") {
                        return match name.as_str() {
                            "tls" => {
                                let p = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let pw = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_server_tls"], &[p, pw]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "listenTls" => {
                                let port = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(8443.0) };
                                let p = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let pw = if let Some(a) = args.get(2) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_http_serve_tls"], &[port, p, pw]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            _ => Ok(self.builder.ins().f64const(0.0)),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "stage") {
                        if name == "renderer" {
                            let m = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("software")? };
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_stage_renderer"], &[m]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                        if name == "gpuActive" {
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_stage_gpu_active"], &[]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                        if name == "gpuCmdCount" {
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_stage_gpu_cmd_count"], &[]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "dialog") && name == "message" {
                        let t = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let b = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_dialog_message"], &[t, b]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "clipboard") && name == "set" {
                        let t = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_clipboard_set"], &[t]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "texture") {
                        return match name.as_str() {
                            "load" => {
                                let p = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_texture_load"], &[p]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "createChecker" if args.len() >= 4 => {
                                let w = self.emit_expr_f64(&args[0].value)?;
                                let h = self.emit_expr_f64(&args[1].value)?;
                                let a = self.emit_expr_text(&args[2].value)?;
                                let b = self.emit_expr_text(&args[3].value)?;
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_texture_create_checker"], &[w, h, a, b]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "width" => {
                                let id = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_texture_width"], &[id]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "height" => {
                                let id = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_texture_height"], &[id]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            _ => Ok(self.builder.ins().f64const(0.0)),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "model") {
                        return match name.as_str() {
                            "load" => {
                                let p = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_model_load"], &[p]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "vertexCount" => {
                                let id = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_model_vertex_count"], &[id]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "triangleCount" => {
                                let id = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_model_triangle_count"], &[id]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            _ => Ok(self.builder.ins().f64const(0.0)),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "audio") {
                        return match name.as_str() {
                            "play" => {
                                let p = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_audio_play"], &[p]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "playBgm" => {
                                let p = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_audio_play_bgm"], &[p]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "stop" => {
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_audio_stop"], &[]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            "tone" => {
                                let f = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(440.0) };
                                let ms = if let Some(a) = args.get(1) { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(200.0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_audio_tone"], &[f, ms]);
                                Ok(self.builder.inst_results(c)[0])
                            }
                            _ => Ok(self.builder.ins().f64const(0.0)),
                        };
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "stage") {
                        let sym = match name.as_str() {
                            "width" => Some("zeng_rt_stage_width"),
                            "height" => Some("zeng_rt_stage_height"),
                            "fps" => Some("zeng_rt_stage_fps"),
                            "time" => Some("zeng_rt_stage_time"),
                            "culledCount" => Some("zeng_rt_stage_culled_count"),
                            "drawnTriangles" => Some("zeng_rt_stage_drawn_triangles"),
                            _ => None,
                        };
                        if let Some(s) = sym {
                            let c = self.builder.ins().call(self.refs.ext[s], &[]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "key") && matches!(name.as_str(), "pressed" | "released") {
                        let kh = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let sym = if name == "pressed" { "zeng_rt_key_pressed" } else { "zeng_rt_key_released" };
                        let c = self.builder.ins().call(self.refs.ext[sym], &[kh]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "mouse") && matches!(name.as_str(), "clicked" | "rightDown") {
                        let sym = if name == "clicked" { "zeng_rt_mouse_clicked" } else { "zeng_rt_mouse_right_down" };
                        let c = self.builder.ins().call(self.refs.ext[sym], &[]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "hit") && matches!(name.as_str(), "pointRect" | "pointCircle") {
                        let need = if name == "pointRect" { 6 } else { 5 };
                        if args.len() >= need {
                            let mut vals = Vec::with_capacity(need);
                            for a in &args[..need] { vals.push(self.emit_expr_f64(&a.value)?); }
                            let sym = if name == "pointRect" { "zeng_rt_hit_point_rect" } else { "zeng_rt_hit_point_circle" };
                            let c = self.builder.ins().call(self.refs.ext[sym], &vals);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "hit" || n == "hit3d") && matches!(name.as_str(), "box" | "sphere") {
                        let need = if name == "box" { 12 } else { 8 };
                        if args.len() >= need {
                            let mut vals = Vec::with_capacity(need);
                            for a in &args[..need] { vals.push(self.emit_expr_f64(&a.value)?); }
                            let sym = if name == "box" { "zeng_rt_hit3d_box" } else { "zeng_rt_hit3d_sphere" };
                            let c = self.builder.ins().call(self.refs.ext[sym], &vals);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "camera") && matches!(name.as_str(), "projectX" | "projectY" | "projectVisible") && args.len() >= 3 {
                        let x = self.emit_expr_f64(&args[0].value)?;
                        let y = self.emit_expr_f64(&args[1].value)?;
                        let z = self.emit_expr_f64(&args[2].value)?;
                        let sym = match name.as_str() {
                            "projectX" => "zeng_rt_camera_project_x",
                            "projectY" => "zeng_rt_camera_project_y",
                            _ => "zeng_rt_camera_project_visible",
                        };
                        let c = self.builder.ins().call(self.refs.ext[sym], &[x, y, z]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "time")
                        && name == "now"
                    {
                        let call = self.builder.ins().call(self.refs.time_now, &[]);
                        return Ok(self.builder.inst_results(call)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "key") && name == "down" {
                        let kh = if let Some(a) = args.first() {
                            self.emit_expr_text(&a.value)?
                        } else {
                            let (p, l) = self.emit_string_ptr("")?;
                            let c = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                            self.builder.inst_results(c)[0]
                        };
                        let fref = self.refs.ext["zeng_rt_key_down"];
                        let c = self.builder.ins().call(fref, &[kh]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "hit") {
                        if name == "rect" && args.len() >= 8 {
                            let mut vals = Vec::with_capacity(8);
                            for a in &args[..8] {
                                vals.push(self.emit_expr_f64(&a.value)?);
                            }
                            let fref = self.refs.ext["zeng_rt_hit_rect"];
                            let c = self.builder.ins().call(fref, &vals);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                        if name == "circle" && args.len() >= 6 {
                            let mut vals = Vec::with_capacity(6);
                            for a in &args[..6] {
                                vals.push(self.emit_expr_f64(&a.value)?);
                            }
                            let fref = self.refs.ext["zeng_rt_hit_circle"];
                            let c = self.builder.ins().call(fref, &vals);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "fs")
                        && name == "writeText"
                    {
                        let ph = if let Some(a) = args.first() {
                            self.emit_expr_text(&a.value)?
                        } else {
                            let (p, l) = self.emit_string_ptr("")?;
                            let c = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                            self.builder.inst_results(c)[0]
                        };
                        let ch = if let Some(a) = args.get(1) {
                            self.emit_expr_text(&a.value)?
                        } else {
                            let (p, l) = self.emit_string_ptr("")?;
                            let c = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                            self.builder.inst_results(c)[0]
                        };
                        let call = self.builder.ins().call(self.refs.fs_write_text, &[ph, ch]);
                        return Ok(self.builder.inst_results(call)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "key") && name == "down" {
                        let kh = if let Some(a) = args.first() {
                            self.emit_expr_text(&a.value)?
                        } else {
                            let (p, l) = self.emit_string_ptr("")?;
                            let c = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                            self.builder.inst_results(c)[0]
                        };
                        let fref = self.refs.ext["zeng_rt_key_down"];
                        let c = self.builder.ins().call(fref, &[kh]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "hit") {
                        if name == "rect" && args.len() >= 8 {
                            let mut vals = Vec::with_capacity(8);
                            for a in &args[..8] {
                                vals.push(self.emit_expr_f64(&a.value)?);
                            }
                            let fref = self.refs.ext["zeng_rt_hit_rect"];
                            let c = self.builder.ins().call(fref, &vals);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                        if name == "circle" && args.len() >= 6 {
                            let mut vals = Vec::with_capacity(6);
                            for a in &args[..6] {
                                vals.push(self.emit_expr_f64(&a.value)?);
                            }
                            let fref = self.refs.ext["zeng_rt_hit_circle"];
                            let c = self.builder.ins().call(fref, &vals);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "fs")
                        && matches!(name.as_str(), "exists" | "delete" | "appendText" | "mkdir")
                    {
                        let ph = if let Some(a) = args.first() {
                            self.emit_expr_text(&a.value)?
                        } else {
                            let (p, l) = self.emit_string_ptr("")?;
                            let c = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                            self.builder.inst_results(c)[0]
                        };
                        let call = if name == "appendText" {
                            let ch = if let Some(a) = args.get(1) {
                                self.emit_expr_text(&a.value)?
                            } else {
                                let (p, l) = self.emit_string_ptr("")?;
                                let c = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                                self.builder.inst_results(c)[0]
                            };
                            let fref = self.refs.ext["zeng_rt_fs_append_text"];
                            self.builder.ins().call(fref, &[ph, ch])
                        } else {
                            let sym = match name.as_str() {
                                "exists" => "zeng_rt_fs_exists",
                                "delete" => "zeng_rt_fs_delete",
                                _ => "zeng_rt_fs_mkdir",
                            };
                            let fref = self.refs.ext[sym];
                            self.builder.ins().call(fref, &[ph])
                        };
                        return Ok(self.builder.inst_results(call)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "stat") {
                        let lh = match args.first().map(|a| &a.value) {
                            Some(Expr::Ident(list_name)) => self
                                .lists
                                .get(list_name)
                                .map(|&lv| self.builder.use_var(lv))
                                .unwrap_or_else(|| self.builder.ins().iconst(self.ptr_ty, 0)),
                            _ => self.builder.ins().iconst(self.ptr_ty, 0),
                        };
                        let call = if name == "percentile" {
                            let p = if let Some(a) = args.get(1) {
                                self.emit_expr_f64(&a.value)?
                            } else {
                                self.builder.ins().f64const(50.0)
                            };
                            let fref = self.refs.ext["zeng_rt_stat_percentile"];
                            self.builder.ins().call(fref, &[lh, p])
                        } else if name == "zscore" {
                            let v = if let Some(a) = args.get(1) {
                                self.emit_expr_f64(&a.value)?
                            } else {
                                self.builder.ins().f64const(0.0)
                            };
                            let fref = self.refs.ext["zeng_rt_stat_zscore"];
                            self.builder.ins().call(fref, &[lh, v])
                        } else if matches!(name.as_str(), "cov" | "corr" | "linregSlope" | "linregIntercept") {
                            let yh = if let Some(a) = args.get(1) {
                                self.emit_list_handle(&a.value)?
                            } else {
                                lh
                            };
                            let sym = match name.as_str() {
                                "cov" => "zeng_rt_stat_cov",
                                "corr" => "zeng_rt_stat_corr",
                                "linregSlope" => "zeng_rt_stat_linreg_slope",
                                _ => "zeng_rt_stat_linreg_intercept",
                            };
                            let fref = self.refs.ext[sym];
                            self.builder.ins().call(fref, &[lh, yh])
                        } else {
                            let sym = match name.as_str() {
                                "sum" => "zeng_rt_stat_sum",
                                "mean" => "zeng_rt_stat_mean",
                                "median" => "zeng_rt_stat_median",
                                "mode" => "zeng_rt_stat_mode",
                                "variance" => "zeng_rt_stat_variance",
                                "stdev" => "zeng_rt_stat_stdev",
                                "min" => "zeng_rt_stat_min",
                                "max" => "zeng_rt_stat_max",
                                "range" => "zeng_rt_stat_range",
                                "rms" => "zeng_rt_stat_rms",
                                _ => return Ok(self.builder.ins().f64const(0.0)),
                            };
                            let fref = self.refs.ext[sym];
                            self.builder.ins().call(fref, &[lh])
                        };
                        return Ok(self.builder.inst_results(call)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "calc") {
                        let fn_addr = match args.first().map(|a| &a.value) {
                            Some(Expr::Ident(fn_name)) => {
                                if let Some(&fref) = self.refs.user_funcs.get(fn_name) {
                                    self.builder.ins().func_addr(self.ptr_ty, fref)
                                } else {
                                    self.builder.ins().iconst(self.ptr_ty, 0)
                                }
                            }
                            _ => self.builder.ins().iconst(self.ptr_ty, 0),
                        };
                        let a1 = if let Some(a) = args.get(1) {
                            self.emit_expr_f64(&a.value)?
                        } else {
                            self.builder.ins().f64const(0.0)
                        };
                        let call = if name == "integrate" || name == "bisect" {
                            let a2 = if let Some(a) = args.get(2) {
                                self.emit_expr_f64(&a.value)?
                            } else {
                                self.builder.ins().f64const(0.0)
                            };
                            let sym = if name == "integrate" { "zeng_rt_calc_integrate" } else { "zeng_rt_calc_bisect" };
                            let fref = self.refs.ext[sym];
                            self.builder.ins().call(fref, &[fn_addr, a1, a2])
                        } else if name == "simpson" {
                            let a2 = if let Some(a) = args.get(2) {
                                self.emit_expr_f64(&a.value)?
                            } else {
                                self.builder.ins().f64const(0.0)
                            };
                            let n = if let Some(a) = args.get(3) {
                                self.emit_expr_f64(&a.value)?
                            } else {
                                self.builder.ins().f64const(100.0)
                            };
                            let fref = self.refs.ext["zeng_rt_calc_simpson"];
                            self.builder.ins().call(fref, &[fn_addr, a1, a2, n])
                        } else {
                            let sym = match name.as_str() {
                                "diff" => "zeng_rt_calc_diff",
                                "diff2" => "zeng_rt_calc_diff2",
                                "root" => "zeng_rt_calc_root",
                                "limit" => "zeng_rt_calc_limit",
                                _ => return Ok(self.builder.ins().f64const(0.0)),
                            };
                            let fref = self.refs.ext[sym];
                            self.builder.ins().call(fref, &[fn_addr, a1])
                        };
                        return Ok(self.builder.inst_results(call)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "math") {
                        let a0 = if let Some(a) = args.first() {
                            self.emit_expr_f64(&a.value)?
                        } else {
                            self.builder.ins().f64const(0.0)
                        };
                        let call = match name.as_str() {
                            "sqrt" => self.builder.ins().call(self.refs.math_sqrt, &[a0]),
                            "abs" => self.builder.ins().call(self.refs.math_abs, &[a0]),
                            "floor" => self.builder.ins().call(self.refs.math_floor, &[a0]),
                            "ceil" => self.builder.ins().call(self.refs.math_ceil, &[a0]),
                            "pow" | "max" | "min" => {
                                let a1 = if let Some(a) = args.get(1) {
                                    self.emit_expr_f64(&a.value)?
                                } else {
                                    self.builder.ins().f64const(0.0)
                                };
                                let fref = match name.as_str() {
                                    "pow" => self.refs.math_pow,
                                    "max" => self.refs.math_max,
                                    _ => self.refs.math_min,
                                };
                                self.builder.ins().call(fref, &[a0, a1])
                            }
                            "fact" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan"
                            | "log" | "ln" | "log2" | "exp" | "round" | "sign" | "deg" | "rad"
                            | "cbrt" | "sinh" | "cosh" | "tanh" | "trunc" => {
                                let sym = match name.as_str() {
                                    "fact" => "zeng_rt_math_fact",
                                    "sin" => "zeng_rt_math_sin",
                                    "cos" => "zeng_rt_math_cos",
                                    "tan" => "zeng_rt_math_tan",
                                    "asin" => "zeng_rt_math_asin",
                                    "acos" => "zeng_rt_math_acos",
                                    "atan" => "zeng_rt_math_atan",
                                    "log" => "zeng_rt_math_log",
                                    "ln" => "zeng_rt_math_ln",
                                    "log2" => "zeng_rt_math_log2",
                                    "exp" => "zeng_rt_math_exp",
                                    "round" => "zeng_rt_math_round",
                                    "sign" => "zeng_rt_math_sign",
                                    "deg" => "zeng_rt_math_deg",
                                    "cbrt" => "zeng_rt_math_cbrt",
                                    "sinh" => "zeng_rt_math_sinh",
                                    "cosh" => "zeng_rt_math_cosh",
                                    "tanh" => "zeng_rt_math_tanh",
                                    "trunc" => "zeng_rt_math_trunc",
                                    _ => "zeng_rt_math_rad",
                                };
                                let fref = self.refs.ext[sym];
                                self.builder.ins().call(fref, &[a0])
                            }
                            "comb" | "perm" | "gcd" | "lcm" | "atan2" | "hypot" => {
                                let a1 = if let Some(a) = args.get(1) {
                                    self.emit_expr_f64(&a.value)?
                                } else {
                                    self.builder.ins().f64const(0.0)
                                };
                                let sym = match name.as_str() {
                                    "comb" => "zeng_rt_math_comb",
                                    "perm" => "zeng_rt_math_perm",
                                    "gcd" => "zeng_rt_math_gcd",
                                    "lcm" => "zeng_rt_math_lcm",
                                    "hypot" => "zeng_rt_math_hypot",
                                    _ => "zeng_rt_math_atan2",
                                };
                                let fref = self.refs.ext[sym];
                                self.builder.ins().call(fref, &[a0, a1])
                            }
                            "clamp" | "lerp" | "normPdf" | "normCdf" => {
                                let a1 = if let Some(a) = args.get(1) {
                                    self.emit_expr_f64(&a.value)?
                                } else {
                                    self.builder.ins().f64const(0.0)
                                };
                                let a2 = if let Some(a) = args.get(2) {
                                    self.emit_expr_f64(&a.value)?
                                } else {
                                    self.builder.ins().f64const(if name == "normPdf" || name == "normCdf" { 1.0 } else { 0.0 })
                                };
                                let sym = match name.as_str() {
                                    "clamp" => "zeng_rt_math_clamp",
                                    "normPdf" => "zeng_rt_math_norm_pdf",
                                    "normCdf" => "zeng_rt_math_norm_cdf",
                                    _ => "zeng_rt_math_lerp",
                                };
                                let fref = self.refs.ext[sym];
                                self.builder.ins().call(fref, &[a0, a1, a2])
                            }
                            _ => return Ok(self.builder.ins().f64const(0.0)),
                        };
                        return Ok(self.builder.inst_results(call)[0]);
                    }
                    if name == "length" {
                        if let Expr::Ident(ln) = object.as_ref() {
                            if self.refs.shared_str_lists.contains(ln) {
                                let kh = self.emit_str_lit_handle(ln)?;
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_win_slist_len"], &[kh]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            if self.refs.shared_lists.contains(ln) {
                                let kh = self.emit_str_lit_handle(ln)?;
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_win_list_len"], &[kh]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            if let Some(&lv) = self.plists.get(ln) {
                                let lh = self.builder.use_var(lv);
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_plist_len"], &[lh]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            if let Some(&mv) = self.pmaps.get(ln) {
                                let mh = self.builder.use_var(mv);
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_pmap_len"], &[mh]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            if let Some(&lv) = self.text_lists.get(ln) {
                                let lh = self.builder.use_var(lv);
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_slist_len"], &[lh]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                        }
                        if self.is_num_list_expr(object) {
                            let lh = self.emit_list_handle(object)?;
                            let c = self.builder.ins().call(self.refs.list_len, &[lh]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                        if self.is_text_expr(object) {
                            let h = self.emit_expr_text(object)?;
                            let call = self.builder.ins().call(self.refs.str_len, &[h]);
                            return Ok(self.builder.inst_results(call)[0]);
                        }
                        if let Expr::Ident(name_id) = object.as_ref() {
                            if let Some(&map_var) = self.maps.get(name_id) {
                                let handle = self.builder.use_var(map_var);
                                let call = self.builder.ins().call(self.refs.map_len, &[handle]);
                                return Ok(self.builder.inst_results(call)[0]);
                            }
                            if let Some(&list_var) = self.lists.get(name_id) {
                                let handle = self.builder.use_var(list_var);
                                let call = self.builder.ins().call(self.refs.list_len, &[handle]);
                                return Ok(self.builder.inst_results(call)[0]);
                            }
                        }
                    }
                    if name == "has" {
                        if let Expr::Ident(map_name) = object.as_ref() {
                            if let Some(&mv) = self.pmaps.get(map_name) {
                                let handle = self.builder.use_var(mv);
                                let kh = if let Some(a) = args.first() {
                                    self.emit_expr_text(&a.value)?
                                } else {
                                    self.emit_str_lit_handle("")?
                                };
                                let call = self.builder.ins().call(self.refs.ext["zeng_rt_pmap_has"], &[handle, kh]);
                                return Ok(self.builder.inst_results(call)[0]);
                            }
                            if let Some(&map_var) = self.maps.get(map_name) {
                                let handle = self.builder.use_var(map_var);
                                let kh = if let Some(a) = args.first() {
                                    self.emit_expr_text(&a.value)?
                                } else {
                                    let (p, l) = self.emit_string_ptr("")?;
                                    let c = self
                                        .builder
                                        .ins()
                                        .call(self.refs.str_from_utf8, &[p, l]);
                                    self.builder.inst_results(c)[0]
                                };
                                let call =
                                    self.builder.ins().call(self.refs.map_has, &[handle, kh]);
                                return Ok(self.builder.inst_results(call)[0]);
                            }
                        }
                    }
                    if name == "contains" {
                        if let Expr::Ident(list_name) = object.as_ref() {
                            if let Some(&lv) = self.text_lists.get(list_name) {
                                let lh = self.builder.use_var(lv);
                                let s = if let Some(a) = args.first() {
                                    self.emit_expr_text(&a.value)?
                                } else {
                                    self.emit_str_lit_handle("")?
                                };
                                let c = self
                                    .builder
                                    .ins()
                                    .call(self.refs.ext["zeng_rt_slist_contains"], &[lh, s]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            if let Some(&list_var) = self.lists.get(list_name) {
                                let handle = self.builder.use_var(list_var);
                                let v = if let Some(a) = args.first() {
                                    self.emit_expr_f64(&a.value)?
                                } else {
                                    self.builder.ins().f64const(0.0)
                                };
                                let call = self
                                    .builder
                                    .ins()
                                    .call(self.refs.list_contains, &[handle, v]);
                                return Ok(self.builder.inst_results(call)[0]);
                            }
                        }
                        let hh = self.emit_expr_text(object)?;
                        let nh = if let Some(a) = args.first() {
                            self.emit_expr_text(&a.value)?
                        } else {
                            let (p, l) = self.emit_string_ptr("")?;
                            let c = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                            self.builder.inst_results(c)[0]
                        };
                        let call = self.builder.ins().call(self.refs.str_contains, &[hh, nh]);
                        return Ok(self.builder.inst_results(call)[0]);
                    }
                    if name == "pop" {
                        if let Expr::Ident(list_name) = object.as_ref() {
                            if let Some(&list_var) = self.lists.get(list_name) {
                                let handle = self.builder.use_var(list_var);
                                let call = self.builder.ins().call(self.refs.list_pop, &[handle]);
                                return Ok(self.builder.inst_results(call)[0]);
                            }
                        }
                    }
                    if name == "startsWith" || name == "endsWith" {
                        let hh = self.emit_expr_text(object)?;
                        let ph = if let Some(a) = args.first() {
                            self.emit_expr_text(&a.value)?
                        } else {
                            let (p, l) = self.emit_string_ptr("")?;
                            let c = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                            self.builder.inst_results(c)[0]
                        };
                        let fref = if name == "startsWith" {
                            self.refs.str_starts_with
                        } else {
                            self.refs.str_ends_with
                        };
                        let call = self.builder.ins().call(fref, &[hh, ph]);
                        return Ok(self.builder.inst_results(call)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "regex") {
                        let a0 = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let a1 = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let sym = if name == "count" { "zeng_rt_regex_count" } else { "zeng_rt_regex_test" };
                        let c = self.builder.ins().call(self.refs.ext[sym], &[a0, a1]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "auth") && name == "verifyPassword" {
                        let a0 = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let a1 = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_auth_verify_pw"], &[a0, a1]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "json") {
                        let a0 = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        if name == "valid" {
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_json_valid"], &[a0]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                        if name == "has" {
                            let a1 = if let Some(a) = args.get(1) { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_json_has"], &[a0, a1]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "time") {
                        let sym = match name.as_str() {
                            "ms" => Some("zeng_rt_time_ms"),
                            "year" => Some("zeng_rt_time_year"),
                            "month" => Some("zeng_rt_time_month"),
                            "day" => Some("zeng_rt_time_day"),
                            "hour" => Some("zeng_rt_time_hour"),
                            "minute" => Some("zeng_rt_time_minute"),
                            "second" => Some("zeng_rt_time_second"),
                            _ => None,
                        };
                        if let Some(s) = sym {
                            let c = self.builder.ins().call(self.refs.ext[s], &[]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "log") {
                        let mh = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let sym = match name.as_str() {
                            "warn" => "zeng_rt_log_warn",
                            "error" => "zeng_rt_log_error",
                            _ => "zeng_rt_log_info",
                        };
                        let c = self.builder.ins().call(self.refs.ext[sym], &[mh]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "math") {
                        let sym = match name.as_str() {
                            "cbrt" => Some("zeng_rt_math_cbrt"),
                            "sinh" => Some("zeng_rt_math_sinh"),
                            "cosh" => Some("zeng_rt_math_cosh"),
                            "tanh" => Some("zeng_rt_math_tanh"),
                            "trunc" => Some("zeng_rt_math_trunc"),
                            _ => None,
                        };
                        if let Some(s) = sym {
                            let v = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                            let c = self.builder.ins().call(self.refs.ext[s], &[v]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                        if name == "hypot" && args.len() >= 2 {
                            let a0 = self.emit_expr_f64(&args[0].value)?;
                            let a1 = self.emit_expr_f64(&args[1].value)?;
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_math_hypot"], &[a0, a1]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                    }
                    if name == "toNum" {
                        let sh = self.emit_expr_text(object)?;
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_str_to_num"], &[sh]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(name.as_str(), "indexOf" | "lastIndexOf") {
                        if let Expr::Ident(ln) = object.as_ref() {
                            if let Some(&lv) = self.lists.get(ln) {
                                let lh = self.builder.use_var(lv);
                                let v = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_list_index_of"], &[lh, v]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            if let Some(&lv) = self.text_lists.get(ln) {
                                let lh = self.builder.use_var(lv);
                                let s = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_slist_index_of"], &[lh, s]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                        }
                        let oh = self.emit_expr_text(object)?;
                        let sh = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                        let sym = if name == "lastIndexOf" { "zeng_rt_str_last_index_of" } else { "zeng_rt_str_index_of" };
                        let c = self.builder.ins().call(self.refs.ext[sym], &[oh, sh]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(name.as_str(), "sort" | "reverse" | "shift" | "first" | "last") {
                        if let Expr::Ident(ln) = object.as_ref() {
                            if let Some(&lv) = self.text_lists.get(ln) {
                                let lh = self.builder.use_var(lv);
                                if name == "sort" || name == "reverse" {
                                    let sym = if name == "sort" { "zeng_rt_slist_sort" } else { "zeng_rt_slist_reverse" };
                                    let c = self.builder.ins().call(self.refs.ext[sym], &[lh]);
                                    return Ok(self.builder.inst_results(c)[0]);
                                }
                            }
                        }
                        if self.is_num_list_expr(object) {
                            let lh = self.emit_list_handle(object)?;
                            let sym = match name.as_str() {
                                "sort" => "zeng_rt_list_sort",
                                "reverse" => "zeng_rt_list_reverse",
                                "shift" => "zeng_rt_list_shift",
                                "first" => "zeng_rt_list_first",
                                _ => "zeng_rt_list_last",
                            };
                            let c = self.builder.ins().call(self.refs.ext[sym], &[lh]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                    }
                    if name == "unshift" && self.is_num_list_expr(object) {
                        let lh = self.emit_list_handle(object)?;
                        let v = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_list_unshift"], &[lh, v]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if name == "reserve" && self.is_num_list_expr(object) {
                        let lh = self.emit_list_handle(object)?;
                        let v = if let Some(a) = args.first() { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                        let c = self.builder.ins().call(self.refs.ext["zeng_rt_list_reserve"], &[lh, v]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if matches!(name.as_str(), "reduce" | "find" | "some" | "every") && self.is_num_list_expr(object) {
                        let lh = self.emit_list_handle(object)?;
                        let cl = if let Some(a) = args.first() { self.emit_closure_handle(&a.value)? } else { self.builder.ins().iconst(self.ptr_ty, 0) };
                        if name == "reduce" {
                            let init = if let Some(a) = args.get(1) { self.emit_expr_f64(&a.value)? } else { self.builder.ins().f64const(0.0) };
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_list_reduce_cl"], &[lh, cl, init]);
                            return Ok(self.builder.inst_results(c)[0]);
                        }
                        let sym = match name.as_str() {
                            "find" => "zeng_rt_list_find_cl",
                            "some" => "zeng_rt_list_some_cl",
                            _ => "zeng_rt_list_every_cl",
                        };
                        let c = self.builder.ins().call(self.refs.ext[sym], &[lh, cl]);
                        return Ok(self.builder.inst_results(c)[0]);
                    }
                    if name == "contains" {
                        if let Expr::Ident(ln) = object.as_ref() {
                            if let Some(&lv) = self.text_lists.get(ln) {
                                let lh = self.builder.use_var(lv);
                                let s = if let Some(a) = args.first() { self.emit_expr_text(&a.value)? } else { self.emit_str_lit_handle("")? };
                                let c = self.builder.ins().call(self.refs.ext["zeng_rt_slist_contains"], &[lh, s]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "res") {
                        match name.as_str() {
                            "status" => {
                                let v = if let Some(a) = args.first() {
                                    self.emit_expr_f64(&a.value)?
                                } else {
                                    self.builder.ins().f64const(200.0)
                                };
                                let fref = self.refs.ext["zeng_rt_res_status"];
                                let c = self.builder.ins().call(fref, &[v]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            "header" | "cookie" => {
                                let kh = if let Some(a) = args.first() {
                                    self.emit_expr_text(&a.value)?
                                } else {
                                    self.emit_str_lit_handle("")?
                                };
                                let vh = if let Some(a) = args.get(1) {
                                    self.emit_expr_text(&a.value)?
                                } else {
                                    self.emit_str_lit_handle("")?
                                };
                                let sym = if name == "header" {
                                    "zeng_rt_res_header"
                                } else {
                                    "zeng_rt_res_cookie"
                                };
                                let fref = self.refs.ext[sym];
                                let c = self.builder.ins().call(fref, &[kh, vh]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            _ => {}
                        }
                    }
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "store") {
                        let kh = if let Some(a) = args.first() {
                            self.emit_expr_text(&a.value)?
                        } else {
                            self.emit_str_lit_handle("")?
                        };
                        match name.as_str() {
                            "set" | "push" => {
                                let vh = if let Some(a) = args.get(1) {
                                    if self.is_text_expr(&a.value) {
                                        self.emit_expr_text(&a.value)?
                                    } else {
                                        let num = self.emit_expr_f64(&a.value)?;
                                        let nf = self.refs.ext["zeng_rt_num_to_str"];
                                        let nc = self.builder.ins().call(nf, &[num]);
                                        self.builder.inst_results(nc)[0]
                                    }
                                } else {
                                    self.emit_str_lit_handle("")?
                                };
                                let sym = if name == "set" {
                                    "zeng_rt_store_set"
                                } else {
                                    "zeng_rt_store_push"
                                };
                                let fref = self.refs.ext[sym];
                                let c = self.builder.ins().call(fref, &[kh, vh]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            "removeAt" => {
                                let idx = if let Some(a) = args.get(1) {
                                    self.emit_expr_f64(&a.value)?
                                } else {
                                    self.builder.ins().f64const(0.0)
                                };
                                let fref = self.refs.ext["zeng_rt_store_remove_at"];
                                let c = self.builder.ins().call(fref, &[kh, idx]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            "has" | "del" | "inc" | "dec" | "count" | "clear" | "save" | "load" => {
                                let sym = match name.as_str() {
                                    "has" => "zeng_rt_store_has",
                                    "del" => "zeng_rt_store_del",
                                    "inc" => "zeng_rt_store_inc",
                                    "dec" => "zeng_rt_store_dec",
                                    "count" => "zeng_rt_store_count",
                                    "clear" => "zeng_rt_store_clear",
                                    "save" => "zeng_rt_store_save",
                                    _ => "zeng_rt_store_load",
                                };
                                let fref = self.refs.ext[sym];
                                let c = self.builder.ins().call(fref, &[kh]);
                                return Ok(self.builder.inst_results(c)[0]);
                            }
                            _ => {}
                        }
                    }
                }
                if matches!(callee.as_ref(), Expr::Ident(n) if n == "toNum") {
                    let th = if let Some(a) = args.first() {
                        self.emit_expr_text(&a.value)?
                    } else {
                        self.emit_str_lit_handle("")?
                    };
                    let fref = self.refs.ext["zeng_rt_str_to_num"];
                    let c = self.builder.ins().call(fref, &[th]);
                    return Ok(self.builder.inst_results(c)[0]);
                }
                Ok(self.builder.ins().f64const(0.0))
            }
            Expr::Ternary {
                cond,
                then_expr,
                else_expr,
            } => {
                let c = self.emit_expr_bool(cond)?;
                let then_blk = self.builder.create_block();
                let else_blk = self.builder.create_block();
                let merge_blk = self.builder.create_block();
                self.builder.append_block_param(merge_blk, types::F64);
                self.builder
                    .ins()
                    .brif(c, then_blk, &[], else_blk, &[]);
                self.builder.switch_to_block(then_blk);
                self.builder.seal_block(then_blk);
                let tv = self.emit_expr_f64(then_expr)?;
                self.builder.ins().jump(merge_blk, &[tv.into()]);
                self.builder.switch_to_block(else_blk);
                self.builder.seal_block(else_blk);
                let ev = self.emit_expr_f64(else_expr)?;
                self.builder.ins().jump(merge_blk, &[ev.into()]);
                self.builder.switch_to_block(merge_blk);
                self.builder.seal_block(merge_blk);
                Ok(self.builder.block_params(merge_blk)[0])
            }
            Expr::Index { object, index } => {
                if let Expr::Ident(obj_name) = object.as_ref() {
                    if let Some(&map_var) = self.maps.get(obj_name) {
                        let handle = self.builder.use_var(map_var);
                        let kh = self.emit_expr_text(index)?;
                        let call = self.builder.ins().call(self.refs.map_get, &[handle, kh]);
                        return Ok(self.builder.inst_results(call)[0]);
                    }
                    if let Some(&list_var) = self.lists.get(obj_name) {
                        let handle = self.builder.use_var(list_var);
                        let idx = self.emit_expr_f64(index)?;
                        let call = self.builder.ins().call(self.refs.list_get, &[handle, idx]);
                        return Ok(self.builder.inst_results(call)[0]);
                    }
                }
                if matches!(self.expr_type(object), TypeName::List(_)) {
                    let oh = self.emit_expr_ptr(object)?;
                    let idx = self.emit_expr_f64(index)?;
                    let call = self.builder.ins().call(self.refs.list_get, &[oh, idx]);
                    return Ok(self.builder.inst_results(call)[0]);
                }
                if matches!(self.expr_type(object), TypeName::Map(_)) {
                    let oh = self.emit_expr_ptr(object)?;
                    let kh = self.emit_expr_text(index)?;
                    let call = self.builder.ins().call(self.refs.map_get, &[oh, kh]);
                    return Ok(self.builder.inst_results(call)[0]);
                }
                Ok(self.builder.ins().f64const(0.0))
            }
            _ => Ok(self.builder.ins().f64const(0.0)),
        }
    }

    fn emit_trace_push(&mut self, fn_name: &str, line: usize, col: usize) -> Result<(), String> {
        let (fp, fl) = self.emit_string_ptr(fn_name)?;
        let src_file = self.refs.source_file.clone();
        let (sp, sl) = self.emit_string_ptr(&src_file)?;
        let lv = self.builder.ins().iconst(types::I64, line as i64);
        let cv = self.builder.ins().iconst(types::I64, col as i64);
        self.builder.ins().call(self.refs.ext["zeng_rt_trace_push"], &[fp, fl, sp, sl, lv, cv]);
        Ok(())
    }

    fn emit_trace_loc(&mut self, line: usize, col: usize) {
        if line > 0 {
            let lv = self.builder.ins().iconst(types::I64, line as i64);
            let cv = self.builder.ins().iconst(types::I64, col as i64);
            self.builder.ins().call(self.refs.ext["zeng_rt_trace_set_loc"], &[lv, cv]);
        }
    }

    fn emit_trace_pop(&mut self) {
        self.builder.ins().call(self.refs.ext["zeng_rt_trace_pop"], &[]);
    }

    fn emit_free_weak_vars(&mut self) {
        for wv in self.weak_vars.clone() {
            let h = self.builder.use_var(wv);
            self.builder.ins().call(self.refs.ext["zeng_rt_weak_free"], &[h]);
        }
    }

    fn emit_stmt(&mut self, stmt: &Stmt) -> Result<(), String> {
        if self.terminated {
            return Ok(());
        }
        match stmt {
            Stmt::VarDecl { span, .. }
            | Stmt::Assign { span, .. }
            | Stmt::FieldAssign { span, .. }
            | Stmt::ChainFieldAssign { span, .. }
            | Stmt::IndexAssign { span, .. }
            | Stmt::ChainIndexAssign { span, .. }
            | Stmt::Expr(_, span)
            | Stmt::Return(_, span)
            | Stmt::Throw { span, .. } => self.emit_trace_loc(span.line, span.col),
            _ => {}
        }
        match stmt {
            Stmt::Ext { .. }
            | Stmt::FuncDecl { .. }
            | Stmt::TypeDecl { .. }
            | Stmt::EnumDecl { .. }
            | Stmt::Use { .. }
            | Stmt::Pub(_)
            | Stmt::ExtendDecl { .. }
            | Stmt::WindowDecl { .. }
            | Stmt::StageDecl { .. } => Ok(()),
            Stmt::FieldAssign {
                object,
                field,
                op,
                value,
                ..
            } => {
                if let Some(&(svar, ref sname)) = self.struct_vars.get(object) {
                    if let Some(fields) = self.struct_defs.get(sname).cloned() {
                        if let Some((idx, (_, fty))) = fields.iter().enumerate().find(|(_, (f, _))| f == field) {
                            let handle = self.builder.use_var(svar);
                            let idx_v = self.builder.ins().iconst(types::I64, idx as i64);
                            if is_ptr_type(fty) {
                                let rhs = self.emit_expr_ptr(value)?;
                                self.builder.ins().call(self.refs.ext["zeng_rt_struct_set_ptr"], &[handle, idx_v, rhs]);
                            } else {
                                let rhs = self.emit_expr_f64(value)?;
                                let final_val = match op {
                                    AssignOp::Assign => rhs,
                                    _ => {
                                        let gc = self
                                            .builder
                                            .ins()
                                            .call(self.refs.struct_get, &[handle, idx_v]);
                                        let cur = self.builder.inst_results(gc)[0];
                                        match op {
                                            AssignOp::AddAssign => self.builder.ins().fadd(cur, rhs),
                                            AssignOp::SubAssign => self.builder.ins().fsub(cur, rhs),
                                            AssignOp::MulAssign => self.builder.ins().fmul(cur, rhs),
                                            AssignOp::DivAssign => self.builder.ins().fdiv(cur, rhs),
                                            AssignOp::ModAssign => {
                                                let c = self
                                                    .builder
                                                    .ins()
                                                    .call(self.refs.fmod, &[cur, rhs]);
                                                self.builder.inst_results(c)[0]
                                            }
                                            AssignOp::Assign => unreachable!(),
                                        }
                                    }
                                };
                                self.builder
                                    .ins()
                                    .call(self.refs.struct_set, &[handle, idx_v, final_val]);
                            }
                        }
                    }
                }
                Ok(())
            }
            Stmt::ChainFieldAssign {
                target,
                field,
                op,
                value,
                ..
            } => {
                if let TypeName::Custom(sname) = self.expr_type(target) {
                    if let Some(fields) = self.struct_defs.get(&sname).cloned() {
                        if let Some((idx, (_, fty))) = fields.iter().enumerate().find(|(_, (f, _))| f == field) {
                            let handle = self.emit_expr_ptr(target)?;
                            let idx_v = self.builder.ins().iconst(types::I64, idx as i64);
                            if is_ptr_type(fty) {
                                let rhs = self.emit_expr_ptr(value)?;
                                self.builder.ins().call(self.refs.ext["zeng_rt_struct_set_ptr"], &[handle, idx_v, rhs]);
                            } else {
                                let rhs = self.emit_expr_f64(value)?;
                                let final_val = match op {
                                    AssignOp::Assign => rhs,
                                    _ => {
                                        let gc = self.builder.ins().call(self.refs.struct_get, &[handle, idx_v]);
                                        let cur = self.builder.inst_results(gc)[0];
                                        match op {
                                            AssignOp::AddAssign => self.builder.ins().fadd(cur, rhs),
                                            AssignOp::SubAssign => self.builder.ins().fsub(cur, rhs),
                                            AssignOp::MulAssign => self.builder.ins().fmul(cur, rhs),
                                            AssignOp::DivAssign => self.builder.ins().fdiv(cur, rhs),
                                            AssignOp::ModAssign => {
                                                let c = self.builder.ins().call(self.refs.fmod, &[cur, rhs]);
                                                self.builder.inst_results(c)[0]
                                            }
                                            AssignOp::Assign => unreachable!(),
                                        }
                                    }
                                };
                                self.builder.ins().call(self.refs.struct_set, &[handle, idx_v, final_val]);
                            }
                        }
                    }
                }
                Ok(())
            }
            Stmt::VarDecl { name, ty, init, .. } => {
                // Explicit container / struct / enum / func / optional ptr annotations
                if let Some(decl_ty) = ty {
                    let effective_inner = match decl_ty {
                        TypeName::Optional(inner) => inner.as_ref(),
                        other => other,
                    };
                    if let TypeName::List(elem_ty) = effective_inner {
                        self.var_types.insert(name.clone(), decl_ty.clone());
                        let var = self.builder.declare_var(self.ptr_ty);
                        let lh = if let Some(ie) = init {
                            if matches!(elem_ty.as_ref(), TypeName::Text) {
                                self.emit_text_list_handle(ie)?
                            } else if is_f64_list_elem(elem_ty) {
                                self.emit_list_handle(ie)?
                            } else {
                                self.emit_expr_ptr(ie)?
                            }
                        } else if matches!(elem_ty.as_ref(), TypeName::Text) {
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_slist_new"], &[]);
                            self.builder.inst_results(c)[0]
                        } else if is_f64_list_elem(elem_ty) {
                            let c = self.builder.ins().call(self.refs.list_new, &[]);
                            self.builder.inst_results(c)[0]
                        } else {
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_plist_new"], &[]);
                            self.builder.inst_results(c)[0]
                        };
                        self.builder.def_var(var, lh);
                        self.ptr_vars.insert(name.clone(), var);
                        if matches!(elem_ty.as_ref(), TypeName::Text) {
                            self.text_lists.insert(name.clone(), var);
                        } else if is_f64_list_elem(elem_ty) {
                            self.lists.insert(name.clone(), var);
                        } else {
                            self.plists.insert(name.clone(), var);
                        }
                        return Ok(());
                    }
                    if let TypeName::Map(val_ty) = effective_inner {
                        self.var_types.insert(name.clone(), decl_ty.clone());
                        let var = self.builder.declare_var(self.ptr_ty);
                        let mh = if let Some(ie) = init {
                            self.emit_expr_ptr(ie)?
                        } else if is_f64_map_val(val_ty) {
                            let c = self.builder.ins().call(self.refs.map_new, &[]);
                            self.builder.inst_results(c)[0]
                        } else {
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_pmap_new"], &[]);
                            self.builder.inst_results(c)[0]
                        };
                        self.builder.def_var(var, mh);
                        self.ptr_vars.insert(name.clone(), var);
                        if is_f64_map_val(val_ty) {
                            self.maps.insert(name.clone(), var);
                        } else {
                            self.pmaps.insert(name.clone(), var);
                        }
                        return Ok(());
                    }
                    if let TypeName::Custom(sname) = effective_inner {
                        if self.struct_defs.contains_key(sname) || self.refs.enum_defs.contains_key(sname) {
                            self.var_types.insert(name.clone(), decl_ty.clone());
                            let var = self.builder.declare_var(self.ptr_ty);
                            let h = if let Some(ie) = init {
                                self.emit_expr_ptr(ie)?
                            } else {
                                self.builder.ins().iconst(self.ptr_ty, 0)
                            };
                            self.builder.def_var(var, h);
                            self.ptr_vars.insert(name.clone(), var);
                            if self.struct_defs.contains_key(sname) {
                                self.struct_vars.insert(name.clone(), (var, sname.clone()));
                            }
                            return Ok(());
                        }
                    }
                    if matches!(effective_inner, TypeName::Weak(_)) {
                        self.var_types.insert(name.clone(), decl_ty.clone());
                        let var = self.builder.declare_var(self.ptr_ty);
                        let h = if let Some(ie) = init {
                            self.emit_expr_ptr(ie)?
                        } else {
                            self.builder.ins().iconst(self.ptr_ty, 0)
                        };
                        self.builder.def_var(var, h);
                        self.ptr_vars.insert(name.clone(), var);
                        self.weak_vars.push(var);
                        return Ok(());
                    }
                    if matches!(effective_inner, TypeName::Generic(b, _) if matches!(b.as_str(), "Task" | "Channel" | "Mutex"))
                        || matches!(effective_inner, TypeName::Custom(s) if matches!(s.as_str(), "Db" | "Ws" | "File" | "Bytes"))
                    {
                        self.var_types.insert(name.clone(), decl_ty.clone());
                        let var = self.builder.declare_var(self.ptr_ty);
                        let h = if let Some(ie) = init {
                            self.emit_expr_ptr(ie)?
                        } else {
                            self.builder.ins().iconst(self.ptr_ty, 0)
                        };
                        self.builder.def_var(var, h);
                        self.ptr_vars.insert(name.clone(), var);
                        return Ok(());
                    }
                    if matches!(effective_inner, TypeName::Func(_, _)) {
                        self.var_types.insert(name.clone(), decl_ty.clone());
                        let var = self.builder.declare_var(self.ptr_ty);
                        let h = if let Some(ie) = init {
                            self.emit_closure_handle(ie)?
                        } else {
                            self.builder.ins().iconst(self.ptr_ty, 0)
                        };
                        self.builder.def_var(var, h);
                        self.ptr_vars.insert(name.clone(), var);
                        return Ok(());
                    }
                    if matches!(effective_inner, TypeName::Text) {
                        self.var_types.insert(name.clone(), decl_ty.clone());
                        let var = if let Some(&existing) = self.text_vars.get(name) {
                            existing
                        } else {
                            let v = self.builder.declare_var(self.ptr_ty);
                            self.text_vars.insert(name.clone(), v);
                            v
                        };
                        let h = if let Some(ie) = init {
                            if matches!(ie, Expr::Null) {
                                self.builder.ins().iconst(self.ptr_ty, 0)
                            } else {
                                self.emit_expr_text(ie)?
                            }
                        } else if matches!(decl_ty, TypeName::Optional(_)) {
                            self.builder.ins().iconst(self.ptr_ty, 0)
                        } else {
                            self.emit_str_lit_handle("")?
                        };
                        self.builder.def_var(var, h);
                        self.ptr_vars.insert(name.clone(), var);
                        return Ok(());
                    }
                    if matches!(decl_ty, TypeName::Optional(_)) {
                        self.var_types.insert(name.clone(), decl_ty.clone());
                        let var = self.ensure_var(name);
                        let val = if let Some(ie) = init {
                            self.emit_expr_f64(ie)?
                        } else {
                            let c = self.builder.ins().call(self.refs.ext["zeng_rt_null_f64"], &[]);
                            self.builder.inst_results(c)[0]
                        };
                        self.builder.def_var(var, val);
                        return Ok(());
                    }
                }
                if let Some(ie) = init {
                    if self.is_text_list_expr(ie) {
                        let var = self.builder.declare_var(self.ptr_ty);
                        let lh = self.emit_text_list_handle(ie)?;
                        self.builder.def_var(var, lh);
                        self.text_lists.insert(name.clone(), var);
                        self.ptr_vars.insert(name.clone(), var);
                        self.var_types.insert(name.clone(), TypeName::List(Box::new(TypeName::Text)));
                        return Ok(());
                    }
                    if let Expr::ListLiteral(items) = ie {
                        let elem_ty = items.first().map(|e| self.expr_type(e)).unwrap_or(TypeName::Num);
                        if matches!(elem_ty, TypeName::Text) {
                            let var = self.builder.declare_var(self.ptr_ty);
                            let lh = self.emit_expr_ptr(ie)?;
                            self.builder.def_var(var, lh);
                            self.text_lists.insert(name.clone(), var);
                            self.ptr_vars.insert(name.clone(), var);
                            self.var_types.insert(name.clone(), TypeName::List(Box::new(TypeName::Text)));
                            return Ok(());
                        } else if !is_f64_list_elem(&elem_ty) {
                            let var = self.builder.declare_var(self.ptr_ty);
                            let lh = self.emit_expr_ptr(ie)?;
                            self.builder.def_var(var, lh);
                            self.plists.insert(name.clone(), var);
                            self.ptr_vars.insert(name.clone(), var);
                            self.var_types.insert(name.clone(), TypeName::List(Box::new(elem_ty)));
                            return Ok(());
                        } else {
                            let var = self.builder.declare_var(self.ptr_ty);
                            let lh = self.emit_list_handle(ie)?;
                            self.builder.def_var(var, lh);
                            self.lists.insert(name.clone(), var);
                            self.list_vars.push(var);
                            self.var_types.insert(name.clone(), TypeName::List(Box::new(TypeName::Num)));
                            return Ok(());
                        }
                    }
                    if matches!(ie, Expr::Call { callee, .. } if matches!(callee.as_ref(), Expr::Member { name: m, .. } if matches!(m.as_str(), "map" | "filter" | "slice"))) {
                        let var = self.builder.declare_var(self.ptr_ty);
                        let lh = self.emit_list_handle(ie)?;
                        self.builder.def_var(var, lh);
                        self.lists.insert(name.clone(), var);
                        self.list_vars.push(var);
                        self.var_types.insert(name.clone(), TypeName::List(Box::new(TypeName::Num)));
                        return Ok(());
                    }
                    if matches!(ie, Expr::Weak(_)) {
                        let wty = self.expr_type(ie);
                        let var = self.builder.declare_var(self.ptr_ty);
                        let h = self.emit_expr_ptr(ie)?;
                        self.builder.def_var(var, h);
                        self.ptr_vars.insert(name.clone(), var);
                        self.var_types.insert(name.clone(), wty);
                        self.weak_vars.push(var);
                        return Ok(());
                    }
                    if matches!(ie, Expr::Closure { .. } | Expr::ArrowFn { .. }) {
                        let fty = self.expr_type(ie);
                        let var = self.builder.declare_var(self.ptr_ty);
                        let h = self.emit_closure_handle(ie)?;
                        self.builder.def_var(var, h);
                        self.ptr_vars.insert(name.clone(), var);
                        self.var_types.insert(name.clone(), fty);
                        return Ok(());
                    }
                    let inferred = self.expr_type(ie);
                    if let TypeName::Func(_, _) = inferred {
                        let var = self.builder.declare_var(self.ptr_ty);
                        let h = self.emit_closure_handle(ie)?;
                        self.builder.def_var(var, h);
                        self.ptr_vars.insert(name.clone(), var);
                        self.var_types.insert(name.clone(), inferred);
                        return Ok(());
                    }
                    if let TypeName::Generic(ref b, _) = inferred {
                        if matches!(b.as_str(), "Task" | "Channel" | "Mutex") {
                            let var = self.builder.declare_var(self.ptr_ty);
                            let h = self.emit_expr_ptr(ie)?;
                            self.builder.def_var(var, h);
                            self.ptr_vars.insert(name.clone(), var);
                            self.var_types.insert(name.clone(), inferred);
                            return Ok(());
                        }
                    }
                    if let TypeName::Custom(ref sname) = inferred {
                        if self.struct_defs.contains_key(sname)
                            || self.refs.enum_defs.contains_key(sname)
                            || matches!(sname.as_str(), "Db" | "Ws" | "File" | "Bytes")
                        {
                            let var = self.builder.declare_var(self.ptr_ty);
                            let h = self.emit_expr_ptr(ie)?;
                            self.builder.def_var(var, h);
                            self.ptr_vars.insert(name.clone(), var);
                            self.var_types.insert(name.clone(), inferred.clone());
                            if self.struct_defs.contains_key(sname) {
                                self.struct_vars.insert(name.clone(), (var, sname.clone()));
                            }
                            return Ok(());
                        }
                    }
                    if let TypeName::List(ref inner) = inferred {
                        let var = self.builder.declare_var(self.ptr_ty);
                        let h = self.emit_expr_ptr(ie)?;
                        self.builder.def_var(var, h);
                        self.ptr_vars.insert(name.clone(), var);
                        self.var_types.insert(name.clone(), inferred.clone());
                        if matches!(inner.as_ref(), TypeName::Text) {
                            self.text_lists.insert(name.clone(), var);
                        } else if is_f64_list_elem(inner) {
                            self.lists.insert(name.clone(), var);
                        } else {
                            self.plists.insert(name.clone(), var);
                        }
                        return Ok(());
                    }
                    if let TypeName::Map(ref inner) = inferred {
                        let var = self.builder.declare_var(self.ptr_ty);
                        let h = self.emit_expr_ptr(ie)?;
                        self.builder.def_var(var, h);
                        self.ptr_vars.insert(name.clone(), var);
                        self.var_types.insert(name.clone(), inferred.clone());
                        if is_f64_map_val(inner) {
                            self.maps.insert(name.clone(), var);
                        } else {
                            self.pmaps.insert(name.clone(), var);
                        }
                        return Ok(());
                    }
                }
                let is_text = matches!(ty, Some(TypeName::Text))
                    || init.as_ref().is_some_and(|e| self.is_text_expr(e));
                if is_text {
                    let var = if let Some(&existing) = self.text_vars.get(name) {
                        existing
                    } else {
                        let v = self.builder.declare_var(self.ptr_ty);
                        self.text_vars.insert(name.clone(), v);
                        self.text_var_list.push(v);
                        v
                    };
                    let handle = if let Some(expr) = init {
                        self.emit_expr_text(expr)?
                    } else {
                        let (ptr_val, len_val) = self.emit_string_ptr("")?;
                        let call = self
                            .builder
                            .ins()
                            .call(self.refs.str_from_utf8, &[ptr_val, len_val]);
                        self.builder.inst_results(call)[0]
                    };
                    self.builder.def_var(var, handle);
                    self.ptr_vars.insert(name.clone(), var);
                    self.var_types.insert(name.clone(), TypeName::Text);
                } else {
                    let var = self.ensure_var(name);
                    if let Some(expr) = init {
                        let val = self.emit_expr_f64(expr)?;
                        self.builder.def_var(var, val);
                    }
                }
                Ok(())
            }
            Stmt::ListDecl {
                name,
                elem_ty,
                init,
                ..
            } => {
                self.var_types.insert(name.clone(), TypeName::List(Box::new(elem_ty.clone())));
                if *elem_ty == TypeName::Text {
                    let var = self.builder.declare_var(self.ptr_ty);
                    let call = self.builder.ins().call(self.refs.ext["zeng_rt_slist_new"], &[]);
                    let handle = self.builder.inst_results(call)[0];
                    self.builder.def_var(var, handle);
                    for elem in init {
                        let v = self.emit_expr_text(elem)?;
                        self.builder.ins().call(self.refs.ext["zeng_rt_slist_add"], &[handle, v]);
                    }
                    self.text_lists.insert(name.clone(), var);
                    self.ptr_vars.insert(name.clone(), var);
                    return Ok(());
                }
                if !is_f64_list_elem(elem_ty) {
                    let var = self.builder.declare_var(self.ptr_ty);
                    let call = self.builder.ins().call(self.refs.ext["zeng_rt_plist_new"], &[]);
                    let handle = self.builder.inst_results(call)[0];
                    self.builder.def_var(var, handle);
                    for elem in init {
                        let v = self.emit_expr_ptr(elem)?;
                        self.builder.ins().call(self.refs.ext["zeng_rt_plist_add"], &[handle, v]);
                    }
                    self.plists.insert(name.clone(), var);
                    self.ptr_vars.insert(name.clone(), var);
                    return Ok(());
                }
                let var = self.builder.declare_var(self.ptr_ty);
                let call = self.builder.ins().call(self.refs.list_new, &[]);
                let handle = self.builder.inst_results(call)[0];
                self.builder.def_var(var, handle);
                for elem in init {
                    let val = self.emit_expr_f64(elem)?;
                    self.builder.ins().call(self.refs.list_add, &[handle, val]);
                }
                self.lists.insert(name.clone(), var);
                self.list_vars.push(var);
                Ok(())
            }
            Stmt::MapDecl { name, val_ty, init, .. } => {
                self.var_types.insert(name.clone(), TypeName::Map(Box::new(val_ty.clone())));
                if !is_f64_map_val(val_ty) {
                    let var = self.builder.declare_var(self.ptr_ty);
                    let nc = self.builder.ins().call(self.refs.ext["zeng_rt_pmap_new"], &[]);
                    let handle = self.builder.inst_results(nc)[0];
                    self.builder.def_var(var, handle);
                    for (k, v) in init {
                        let kh = self.emit_expr_text(k)?;
                        let val = self.emit_expr_ptr(v)?;
                        self.builder.ins().call(self.refs.ext["zeng_rt_pmap_set"], &[handle, kh, val]);
                    }
                    self.pmaps.insert(name.clone(), var);
                    self.ptr_vars.insert(name.clone(), var);
                    return Ok(());
                }
                let var = self.builder.declare_var(self.ptr_ty);
                let nc = self.builder.ins().call(self.refs.map_new, &[]);
                let handle = self.builder.inst_results(nc)[0];
                self.builder.def_var(var, handle);
                for (k, v) in init {
                    let kh = self.emit_expr_text(k)?;
                    let val = self.emit_expr_f64(v)?;
                    self.builder
                        .ins()
                        .call(self.refs.map_set, &[handle, kh, val]);
                }
                self.maps.insert(name.clone(), var);
                self.map_vars.push(var);
                Ok(())
            }
            Stmt::IndexAssign {
                name, index, value, ..
            } => {
                if let Some(&mv) = self.pmaps.get(name) {
                    let handle = self.builder.use_var(mv);
                    let kh = self.emit_expr_text(index)?;
                    let val = self.emit_expr_ptr(value)?;
                    self.builder.ins().call(self.refs.ext["zeng_rt_pmap_set"], &[handle, kh, val]);
                } else if let Some(&map_var) = self.maps.get(name) {
                    let handle = self.builder.use_var(map_var);
                    let kh = self.emit_expr_text(index)?;
                    let val = self.emit_expr_f64(value)?;
                    self.builder
                        .ins()
                        .call(self.refs.map_set, &[handle, kh, val]);
                } else if let Some(&lv) = self.plists.get(name) {
                    let handle = self.builder.use_var(lv);
                    let idx = self.emit_expr_f64(index)?;
                    let val = self.emit_expr_ptr(value)?;
                    self.builder.ins().call(self.refs.ext["zeng_rt_plist_set"], &[handle, idx, val]);
                } else if let Some(&lv) = self.text_lists.get(name) {
                    let handle = self.builder.use_var(lv);
                    let idx = self.emit_expr_f64(index)?;
                    let val = self.emit_expr_text(value)?;
                    self.builder.ins().call(self.refs.ext["zeng_rt_slist_set"], &[handle, idx, val]);
                } else if let Some(&list_var) = self.lists.get(name) {
                    let handle = self.builder.use_var(list_var);
                    let idx = self.emit_expr_f64(index)?;
                    let val = self.emit_expr_f64(value)?;
                    self.builder
                        .ins()
                        .call(self.refs.list_set, &[handle, idx, val]);
                }
                Ok(())
            }
            Stmt::ChainIndexAssign {
                target,
                index,
                value,
                ..
            } => {
                let tgt_ty = self.expr_type(target);
                let oh = self.emit_expr_ptr(target)?;
                match tgt_ty {
                    TypeName::List(inner) if matches!(inner.as_ref(), TypeName::Text) => {
                        let idx = self.emit_expr_f64(index)?;
                        let vh = self.emit_expr_text(value)?;
                        self.builder.ins().call(self.refs.ext["zeng_rt_slist_set"], &[oh, idx, vh]);
                    }
                    TypeName::List(inner) if is_f64_list_elem(&inner) => {
                        let idx = self.emit_expr_f64(index)?;
                        let val = self.emit_expr_f64(value)?;
                        self.builder.ins().call(self.refs.list_set, &[oh, idx, val]);
                    }
                    TypeName::List(_) => {
                        let idx = self.emit_expr_f64(index)?;
                        let vh = self.emit_expr_ptr(value)?;
                        self.builder.ins().call(self.refs.ext["zeng_rt_plist_set"], &[oh, idx, vh]);
                    }
                    TypeName::Map(inner) if is_f64_map_val(&inner) => {
                        let kh = self.emit_expr_text(index)?;
                        let val = self.emit_expr_f64(value)?;
                        self.builder.ins().call(self.refs.map_set, &[oh, kh, val]);
                    }
                    TypeName::Map(_) => {
                        let kh = self.emit_expr_text(index)?;
                        let vh = self.emit_expr_ptr(value)?;
                        self.builder.ins().call(self.refs.ext["zeng_rt_pmap_set"], &[oh, kh, vh]);
                    }
                    _ => {}
                }
                Ok(())
            }
            Stmt::ForIn {
                var, iter, body, ..
            } => {
                // Support computed List(Text) iterables like `for k in cells.keys():`
                if !matches!(iter, Expr::Ident(_)) && self.is_text_list_expr(iter) {
                    let handle = self.emit_text_list_handle(iter)?;
                    let loop_var = if let Some(&tv) = self.text_vars.get(var) {
                        tv
                    } else {
                        let tv = self.builder.declare_var(self.ptr_ty);
                        let e = self.emit_str_lit_handle("")?;
                        self.builder.def_var(tv, e);
                        self.text_vars.insert(var.clone(), tv);
                        self.ptr_vars.insert(var.clone(), tv);
                        self.var_types.insert(var.clone(), TypeName::Text);
                        tv
                    };
                    let idx_var = self.builder.declare_var(types::F64);
                    let zero = self.builder.ins().f64const(0.0);
                    let one = self.builder.ins().f64const(1.0);
                    self.builder.def_var(idx_var, zero);
                    let header_blk = self.builder.create_block();
                    let body_blk = self.builder.create_block();
                    let step_blk = self.builder.create_block();
                    let exit_blk = self.builder.create_block();
                    self.builder.ins().jump(header_blk, &[]);
                    self.builder.switch_to_block(header_blk);
                    let lc = self.builder.ins().call(self.refs.ext["zeng_rt_slist_len"], &[handle]);
                    let len = self.builder.inst_results(lc)[0];
                    let cur_idx = self.builder.use_var(idx_var);
                    let cmp = self.builder.ins().fcmp(FloatCC::LessThan, cur_idx, len);
                    self.builder.ins().brif(cmp, body_blk, &[], exit_blk, &[]);
                    self.builder.switch_to_block(body_blk);
                    self.builder.seal_block(body_blk);
                    let gc = self.builder.ins().call(self.refs.ext["zeng_rt_slist_get"], &[handle, cur_idx]);
                    let elem = self.builder.inst_results(gc)[0];
                    self.builder.def_var(loop_var, elem);
                    self.loop_stack.push((step_blk, exit_blk));
                    self.terminated = false;
                    for s in body { self.emit_stmt(s)?; }
                    self.loop_stack.pop();
                    if !self.terminated { self.builder.ins().jump(step_blk, &[]); }
                    self.builder.switch_to_block(step_blk);
                    self.builder.seal_block(step_blk);
                    let cur_idx2 = self.builder.use_var(idx_var);
                    let next = self.builder.ins().fadd(cur_idx2, one);
                    self.builder.def_var(idx_var, next);
                    self.builder.ins().jump(header_blk, &[]);
                    self.builder.seal_block(header_blk);
                    self.builder.switch_to_block(exit_blk);
                    self.builder.seal_block(exit_blk);
                    self.terminated = false;
                    return Ok(());
                }
                if let Expr::Ident(list_name) = iter {
                    if let Some(&list_var) = self.plists.get(list_name) {
                        let elem_ty = match self.var_types.get(list_name) {
                            Some(TypeName::List(inner)) => *inner.clone(),
                            _ => TypeName::Any,
                        };
                        let loop_var = if let Some(&pv) = self.ptr_vars.get(var) {
                            pv
                        } else {
                            let pv = self.builder.declare_var(self.ptr_ty);
                            let z = self.builder.ins().iconst(self.ptr_ty, 0);
                            self.builder.def_var(pv, z);
                            self.ptr_vars.insert(var.clone(), pv);
                            self.var_types.insert(var.clone(), elem_ty.clone());
                            if let TypeName::Custom(ref sn) = elem_ty {
                                if self.struct_defs.contains_key(sn) {
                                    self.struct_vars.insert(var.clone(), (pv, sn.clone()));
                                }
                            } else if let TypeName::List(ref inner) = elem_ty {
                                if matches!(inner.as_ref(), TypeName::Text) {
                                    self.text_lists.insert(var.clone(), pv);
                                } else if is_f64_list_elem(inner) {
                                    self.lists.insert(var.clone(), pv);
                                } else {
                                    self.plists.insert(var.clone(), pv);
                                }
                            }
                            pv
                        };
                        let idx_var = self.builder.declare_var(types::F64);
                        let zero = self.builder.ins().f64const(0.0);
                        let one = self.builder.ins().f64const(1.0);
                        self.builder.def_var(idx_var, zero);
                        let header_blk = self.builder.create_block();
                        let body_blk = self.builder.create_block();
                        let step_blk = self.builder.create_block();
                        let exit_blk = self.builder.create_block();
                        self.builder.ins().jump(header_blk, &[]);
                        self.builder.switch_to_block(header_blk);
                        let handle = self.builder.use_var(list_var);
                        let lc = self.builder.ins().call(self.refs.ext["zeng_rt_plist_len"], &[handle]);
                        let len = self.builder.inst_results(lc)[0];
                        let cur_idx = self.builder.use_var(idx_var);
                        let cmp = self.builder.ins().fcmp(FloatCC::LessThan, cur_idx, len);
                        self.builder.ins().brif(cmp, body_blk, &[], exit_blk, &[]);
                        self.builder.switch_to_block(body_blk);
                        self.builder.seal_block(body_blk);
                        let gc = self.builder.ins().call(self.refs.ext["zeng_rt_plist_get"], &[handle, cur_idx]);
                        let elem = self.builder.inst_results(gc)[0];
                        self.builder.def_var(loop_var, elem);
                        self.loop_stack.push((step_blk, exit_blk));
                        self.terminated = false;
                        for s in body { self.emit_stmt(s)?; }
                        self.loop_stack.pop();
                        if !self.terminated { self.builder.ins().jump(step_blk, &[]); }
                        self.builder.switch_to_block(step_blk);
                        self.builder.seal_block(step_blk);
                        let cur_idx2 = self.builder.use_var(idx_var);
                        let next = self.builder.ins().fadd(cur_idx2, one);
                        self.builder.def_var(idx_var, next);
                        self.builder.ins().jump(header_blk, &[]);
                        self.builder.seal_block(header_blk);
                        self.builder.switch_to_block(exit_blk);
                        self.builder.seal_block(exit_blk);
                        self.terminated = false;
                        return Ok(());
                    }
                    if let Some(&list_var) = self.text_lists.get(list_name) {
                        let loop_var = if let Some(&tv) = self.text_vars.get(var) {
                            tv
                        } else {
                            let tv = self.builder.declare_var(self.ptr_ty);
                            let e = self.emit_str_lit_handle("")?;
                            self.builder.def_var(tv, e);
                            self.text_vars.insert(var.clone(), tv);
                            tv
                        };
                        let idx_var = self.builder.declare_var(types::F64);
                        let zero = self.builder.ins().f64const(0.0);
                        let one = self.builder.ins().f64const(1.0);
                        self.builder.def_var(idx_var, zero);

                        let header_blk = self.builder.create_block();
                        let body_blk = self.builder.create_block();
                        let step_blk = self.builder.create_block();
                        let exit_blk = self.builder.create_block();

                        self.builder.ins().jump(header_blk, &[]);
                        self.builder.switch_to_block(header_blk);
                        let handle = self.builder.use_var(list_var);
                        let lc = self.builder.ins().call(self.refs.ext["zeng_rt_slist_len"], &[handle]);
                        let len = self.builder.inst_results(lc)[0];
                        let cur_idx = self.builder.use_var(idx_var);
                        let cmp = self.builder.ins().fcmp(FloatCC::LessThan, cur_idx, len);
                        self.builder.ins().brif(cmp, body_blk, &[], exit_blk, &[]);

                        self.builder.switch_to_block(body_blk);
                        self.builder.seal_block(body_blk);
                        let gc = self.builder.ins().call(self.refs.ext["zeng_rt_slist_get"], &[handle, cur_idx]);
                        let elem = self.builder.inst_results(gc)[0];
                        self.builder.def_var(loop_var, elem);
                        self.loop_stack.push((step_blk, exit_blk));
                        self.terminated = false;
                        for s in body {
                            self.emit_stmt(s)?;
                        }
                        self.loop_stack.pop();
                        if !self.terminated {
                            self.builder.ins().jump(step_blk, &[]);
                        }

                        self.builder.switch_to_block(step_blk);
                        self.builder.seal_block(step_blk);
                        let cur2 = self.builder.use_var(idx_var);
                        let next = self.builder.ins().fadd(cur2, one);
                        self.builder.def_var(idx_var, next);
                        self.builder.ins().jump(header_blk, &[]);

                        self.builder.seal_block(header_blk);
                        self.builder.switch_to_block(exit_blk);
                        self.builder.seal_block(exit_blk);
                        self.terminated = false;
                        return Ok(());
                    }
                    if let Some(&list_var) = self.lists.get(list_name) {
                        let loop_var = self.ensure_var(var);
                        let idx_var = self.builder.declare_var(types::F64);
                        let zero = self.builder.ins().f64const(0.0);
                        let one = self.builder.ins().f64const(1.0);
                        self.builder.def_var(idx_var, zero);

                        let header_blk = self.builder.create_block();
                        let body_blk = self.builder.create_block();
                        let step_blk = self.builder.create_block();
                        let exit_blk = self.builder.create_block();

                        self.builder.ins().jump(header_blk, &[]);
                        self.builder.switch_to_block(header_blk);
                        let handle = self.builder.use_var(list_var);
                        let len_call = self.builder.ins().call(self.refs.list_len, &[handle]);
                        let len = self.builder.inst_results(len_call)[0];
                        let cur_idx = self.builder.use_var(idx_var);
                        let cmp = self.builder.ins().fcmp(FloatCC::LessThan, cur_idx, len);
                        self.builder.ins().brif(cmp, body_blk, &[], exit_blk, &[]);

                        self.builder.switch_to_block(body_blk);
                        self.builder.seal_block(body_blk);
                        let get_call = self
                            .builder
                            .ins()
                            .call(self.refs.list_get, &[handle, cur_idx]);
                        let elem = self.builder.inst_results(get_call)[0];
                        self.builder.def_var(loop_var, elem);

                        self.loop_stack.push((step_blk, exit_blk));
                        self.terminated = false;
                        for s in body {
                            self.emit_stmt(s)?;
                        }
                        self.loop_stack.pop();
                        if !self.terminated {
                            self.builder.ins().jump(step_blk, &[]);
                        }

                        self.builder.switch_to_block(step_blk);
                        self.builder.seal_block(step_blk);
                        let cur_idx2 = self.builder.use_var(idx_var);
                        let next_idx = self.builder.ins().fadd(cur_idx2, one);
                        self.builder.def_var(idx_var, next_idx);
                        self.builder.ins().jump(header_blk, &[]);

                        self.builder.seal_block(header_blk);
                        self.builder.switch_to_block(exit_blk);
                        self.builder.seal_block(exit_blk);
                        self.terminated = false;
                    }
                }
                Ok(())
            }
            Stmt::Assign {
                name, op, value, ..
            } => {
                if self.refs.shared_text_vars.contains(name) {
                    let vh = self.emit_expr_text(value)?;
                    let (p, l) = self.emit_string_ptr(name)?;
                    let kh = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                    let kh_v = self.builder.inst_results(kh)[0];
                    let fref = self.refs.ext["zeng_rt_win_set_text"];
                    self.builder.ins().call(fref, &[kh_v, vh]);
                    return Ok(());
                }
                if self.refs.shared_vars.contains(name) {
                    let (p, l) = self.emit_string_ptr(name)?;
                    let kh = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                    let kh_v = self.builder.inst_results(kh)[0];
                    let rhs = self.emit_expr_f64(value)?;
                    let final_val = match op {
                        AssignOp::Assign => rhs,
                        _ => {
                            let gr = self.refs.ext["zeng_rt_win_get_num"];
                            let gc = self.builder.ins().call(gr, &[kh_v]);
                            let cur = self.builder.inst_results(gc)[0];
                            match op {
                                AssignOp::AddAssign => self.builder.ins().fadd(cur, rhs),
                                AssignOp::SubAssign => self.builder.ins().fsub(cur, rhs),
                                AssignOp::MulAssign => self.builder.ins().fmul(cur, rhs),
                                AssignOp::DivAssign => self.builder.ins().fdiv(cur, rhs),
                                AssignOp::ModAssign => {
                                    let c = self.builder.ins().call(self.refs.fmod, &[cur, rhs]);
                                    self.builder.inst_results(c)[0]
                                }
                                AssignOp::Assign => unreachable!(),
                            }
                        }
                    };
                    let sr = self.refs.ext["zeng_rt_win_set_num"];
                    self.builder.ins().call(sr, &[kh_v, final_val]);
                    return Ok(());
                }
                if let Some(&tvar) = self.text_vars.get(name) {
                    let val_h = if *op == AssignOp::AddAssign {
                        let cur = self.builder.use_var(tvar);
                        let rhs = self.emit_expr_text(value)?;
                        let c = self.builder.ins().call(self.refs.str_concat, &[cur, rhs]);
                        self.builder.inst_results(c)[0]
                    } else {
                        self.emit_expr_text(value)?
                    };
                    self.builder.def_var(tvar, val_h);
                    return Ok(());
                }
                if let Some(&pv) = self.ptr_vars.get(name) {
                    let val_h = self.emit_expr_ptr(value)?;
                    self.builder.def_var(pv, val_h);
                    return Ok(());
                }
                let val_ty = self.expr_type(value);
                if *op == AssignOp::Assign && is_ptr_type(&val_ty) && !self.vars.contains_key(name) {
                    let pv = self.builder.declare_var(self.ptr_ty);
                    let val_h = self.emit_expr_ptr(value)?;
                    self.builder.def_var(pv, val_h);
                    self.ptr_vars.insert(name.clone(), pv);
                    self.var_types.insert(name.clone(), val_ty);
                    return Ok(());
                }
                let var = self.ensure_var(name);
                let rhs = self.emit_expr_f64(value)?;
                if self.builder.func.dfg.value_type(rhs) != types::F64 {
                    return Err(format!("Type mismatch assigning to numeric variable '{name}'"));
                }
                let final_val = match op {
                    AssignOp::Assign => rhs,
                    AssignOp::AddAssign => {
                        let cur = self.builder.use_var(var);
                        self.builder.ins().fadd(cur, rhs)
                    }
                    AssignOp::SubAssign => {
                        let cur = self.builder.use_var(var);
                        self.builder.ins().fsub(cur, rhs)
                    }
                    AssignOp::MulAssign => {
                        let cur = self.builder.use_var(var);
                        self.builder.ins().fmul(cur, rhs)
                    }
                    AssignOp::DivAssign => {
                        let cur = self.builder.use_var(var);
                        self.builder.ins().fdiv(cur, rhs)
                    }
                    AssignOp::ModAssign => {
                        let cur = self.builder.use_var(var);
                        let call = self.builder.ins().call(self.refs.fmod, &[cur, rhs]);
                        self.builder.inst_results(call)[0]
                    }
                };
                self.builder.def_var(var, final_val);
                Ok(())
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let cond_val = self.emit_expr_bool(cond)?;
                let then_blk = self.builder.create_block();
                let else_blk = self.builder.create_block();
                let merge_blk = self.builder.create_block();

                if else_body.is_empty() {
                    self.builder.ins().brif(cond_val, then_blk, &[], merge_blk, &[]);
                } else {
                    self.builder.ins().brif(cond_val, then_blk, &[], else_blk, &[]);
                }

                self.builder.switch_to_block(then_blk);
                self.builder.seal_block(then_blk);
                self.terminated = false;
                for s in then_body {
                    self.emit_stmt(s)?;
                }
                if !self.terminated {
                    self.builder.ins().jump(merge_blk, &[]);
                }

                if !else_body.is_empty() {
                    self.builder.switch_to_block(else_blk);
                    self.builder.seal_block(else_blk);
                    self.terminated = false;
                    for s in else_body {
                        self.emit_stmt(s)?;
                    }
                    if !self.terminated {
                        self.builder.ins().jump(merge_blk, &[]);
                    }
                } else {
                    self.builder.switch_to_block(else_blk);
                    self.builder.seal_block(else_blk);
                    self.builder.ins().jump(merge_blk, &[]);
                }

                self.builder.switch_to_block(merge_blk);
                self.builder.seal_block(merge_blk);
                self.terminated = false;
                Ok(())
            }
            Stmt::Match {
                subject, arms, span,
            } => {
                let is_enum_match = arms
                    .iter()
                    .any(|a| matches!(a.pattern, MatchPattern::Variant { .. }));
                if is_enum_match {
                    let subj_h = self.emit_expr_ptr(subject)?;
                    let tc = self.builder.ins().call(self.refs.ext["zeng_rt_enum_tag"], &[subj_h]);
                    let tag_val = self.builder.inst_results(tc)[0];
                    // Resolve enum name from subject type or first variant's enum_name
                    let subj_enum_name = match self.expr_type(subject) {
                        TypeName::Custom(n) if self.refs.enum_defs.contains_key(&n) => Some(n),
                        _ => arms.iter().find_map(|a| match &a.pattern {
                            MatchPattern::Variant { enum_name: Some(en), .. } => {
                                if self.refs.enum_defs.contains_key(en) {
                                    Some(en.clone())
                                } else {
                                    self.refs.enum_defs.keys().find(|k| k.starts_with(&format!("{en}__"))).cloned()
                                }
                            }
                            _ => None,
                        }),
                    };
                    let variants = subj_enum_name
                        .as_ref()
                        .and_then(|n| self.refs.enum_defs.get(n))
                        .cloned()
                        .unwrap_or_default();
                    let merge_blk = self.builder.create_block();
                    for arm in arms {
                        match &arm.pattern {
                            MatchPattern::Variant { variant, bindings, .. } => {
                                let Some((vidx, vdef)) = variants.iter().enumerate().find(|(_, v)| v.name == *variant) else {
                                    continue;
                                };
                                let tag_const = self.builder.ins().iconst(types::I64, vidx as i64);
                                let cmp = self.builder.ins().icmp(
                                    cranelift_codegen::ir::condcodes::IntCC::Equal,
                                    tag_val,
                                    tag_const,
                                );
                                let arm_blk = self.builder.create_block();
                                let next_blk = self.builder.create_block();
                                self.builder.ins().brif(cmp, arm_blk, &[], next_blk, &[]);
                                self.builder.switch_to_block(arm_blk);
                                self.builder.seal_block(arm_blk);
                                // Save outer bindings overwritten by destructuring
                                let saved_vars = self.vars.clone();
                                let saved_ptr = self.ptr_vars.clone();
                                let saved_txt = self.text_vars.clone();
                                let saved_st = self.struct_vars.clone();
                                let saved_types = self.var_types.clone();
                                for (fi, bname) in bindings.iter().enumerate() {
                                    if bname == "_" {
                                        continue;
                                    }
                                    let fty = vdef.fields.get(fi).map(|(_, t)| t.clone()).unwrap_or(TypeName::Num);
                                    let fi_v = self.builder.ins().iconst(types::I64, fi as i64);
                                    if is_ptr_type(&fty) {
                                        let gc = self.builder.ins().call(self.refs.ext["zeng_rt_enum_get_ptr"], &[subj_h, fi_v]);
                                        let hv = self.builder.inst_results(gc)[0];
                                        let pv = self.builder.declare_var(self.ptr_ty);
                                        self.builder.def_var(pv, hv);
                                        self.ptr_vars.insert(bname.clone(), pv);
                                        self.var_types.insert(bname.clone(), fty.clone());
                                        if matches!(fty, TypeName::Text) || matches!(&fty, TypeName::Optional(i) if matches!(i.as_ref(), TypeName::Text)) {
                                            self.text_vars.insert(bname.clone(), pv);
                                        }
                                        if let TypeName::Custom(ref sn) = fty {
                                            if self.struct_defs.contains_key(sn) {
                                                self.struct_vars.insert(bname.clone(), (pv, sn.clone()));
                                            }
                                        }
                                    } else {
                                        let gc = self.builder.ins().call(self.refs.ext["zeng_rt_enum_get_f64"], &[subj_h, fi_v]);
                                        let fv = self.builder.inst_results(gc)[0];
                                        let v = self.builder.declare_var(types::F64);
                                        self.builder.def_var(v, fv);
                                        self.vars.insert(bname.clone(), v);
                                        self.var_types.insert(bname.clone(), fty);
                                    }
                                }
                                self.terminated = false;
                                for s in &arm.body {
                                    self.emit_stmt(s)?;
                                }
                                self.vars = saved_vars;
                                self.ptr_vars = saved_ptr;
                                self.text_vars = saved_txt;
                                self.struct_vars = saved_st;
                                self.var_types = saved_types;
                                if !self.terminated {
                                    self.builder.ins().jump(merge_blk, &[]);
                                }
                                self.builder.switch_to_block(next_blk);
                                self.builder.seal_block(next_blk);
                                self.terminated = false;
                            }
                            MatchPattern::Wildcard => {
                                self.terminated = false;
                                for s in &arm.body {
                                    self.emit_stmt(s)?;
                                }
                                if !self.terminated {
                                    self.builder.ins().jump(merge_blk, &[]);
                                }
                                break;
                            }
                            MatchPattern::Expr(_) => {}
                        }
                    }
                    if !self.terminated {
                        self.builder.ins().jump(merge_blk, &[]);
                    }
                    self.builder.switch_to_block(merge_blk);
                    self.builder.seal_block(merge_blk);
                    self.terminated = false;
                    return Ok(());
                }
                // Build right-to-left if / else-if / else chain for scalar match
                let mut else_chain: Vec<Stmt> = Vec::new();
                for arm in arms.iter().rev() {
                    match &arm.pattern {
                        MatchPattern::Expr(pat) => {
                            let cond = Expr::Binary {
                                left: Box::new(subject.clone()),
                                op: BinOp::Eq,
                                right: Box::new(pat.clone()),
                            };
                            else_chain = vec![Stmt::If {
                                cond,
                                then_body: arm.body.clone(),
                                else_body: else_chain,
                                span: *span,
                            }];
                        }
                        MatchPattern::Wildcard => {
                            else_chain = arm.body.clone();
                        }
                        MatchPattern::Variant { .. } => {}
                    }
                }
                for s in &else_chain {
                    self.emit_stmt(s)?;
                }
                Ok(())
            }
            Stmt::ForRange {
                var,
                start,
                end,
                step,
                body,
                ..
            } => {
                let loop_var = self.ensure_var(var);
                let start_v = self.emit_expr_f64(start)?;
                let end_v = self.emit_expr_f64(end)?;
                let step_v = self.emit_expr_f64(step)?;
                self.builder.def_var(loop_var, start_v);

                let is_neg = matches!(step, Expr::Unary { op: UnaryOp::Neg, .. })
                    || matches!(step, Expr::Number(v, _) if *v < 0.0);
                let cc = if is_neg {
                    FloatCC::GreaterThanOrEqual
                } else {
                    FloatCC::LessThanOrEqual
                };

                let header_blk = self.builder.create_block();
                let body_blk = self.builder.create_block();
                let step_blk = self.builder.create_block();
                let exit_blk = self.builder.create_block();

                self.builder.ins().jump(header_blk, &[]);

                self.builder.switch_to_block(header_blk);
                let cur = self.builder.use_var(loop_var);
                let cmp = self.builder.ins().fcmp(cc, cur, end_v);
                self.builder.ins().brif(cmp, body_blk, &[], exit_blk, &[]);

                self.builder.switch_to_block(body_blk);
                self.builder.seal_block(body_blk);
                self.loop_stack.push((step_blk, exit_blk));
                self.terminated = false;
                for s in body {
                    self.emit_stmt(s)?;
                }
                self.loop_stack.pop();
                if !self.terminated {
                    self.builder.ins().jump(step_blk, &[]);
                }

                self.builder.switch_to_block(step_blk);
                self.builder.seal_block(step_blk);
                let cur2 = self.builder.use_var(loop_var);
                let next = self.builder.ins().fadd(cur2, step_v);
                self.builder.def_var(loop_var, next);
                self.builder.ins().jump(header_blk, &[]);

                self.builder.seal_block(header_blk);
                self.builder.switch_to_block(exit_blk);
                self.builder.seal_block(exit_blk);
                self.terminated = false;
                Ok(())
            }
            Stmt::Loop { body, .. } => {
                let body_blk = self.builder.create_block();
                let exit_blk = self.builder.create_block();
                self.builder.ins().jump(body_blk, &[]);

                self.builder.switch_to_block(body_blk);
                self.loop_stack.push((body_blk, exit_blk));
                self.terminated = false;
                for s in body {
                    self.emit_stmt(s)?;
                }
                self.loop_stack.pop();
                if !self.terminated {
                    self.builder.ins().jump(body_blk, &[]);
                }

                self.builder.seal_block(body_blk);
                self.builder.switch_to_block(exit_blk);
                self.builder.seal_block(exit_blk);
                self.terminated = false;
                Ok(())
            }
            Stmt::While { cond, body, .. } => {
                let header_blk = self.builder.create_block();
                let body_blk = self.builder.create_block();
                let exit_blk = self.builder.create_block();
                self.builder.ins().jump(header_blk, &[]);

                self.builder.switch_to_block(header_blk);
                let c = self.emit_expr_bool(cond)?;
                self.builder.ins().brif(c, body_blk, &[], exit_blk, &[]);

                self.builder.switch_to_block(body_blk);
                self.builder.seal_block(body_blk);
                self.loop_stack.push((header_blk, exit_blk));
                self.terminated = false;
                for s in body {
                    self.emit_stmt(s)?;
                }
                self.loop_stack.pop();
                if !self.terminated {
                    self.builder.ins().jump(header_blk, &[]);
                }

                self.builder.seal_block(header_blk);
                self.builder.switch_to_block(exit_blk);
                self.builder.seal_block(exit_blk);
                self.terminated = false;
                Ok(())
            }
            Stmt::Break(_) => {
                if let Some(&(_, exit_blk)) = self.loop_stack.last() {
                    self.builder.ins().jump(exit_blk, &[]);
                    self.terminated = true;
                }
                Ok(())
            }
            Stmt::Continue(_) => {
                if let Some(&(cont_blk, _)) = self.loop_stack.last() {
                    self.builder.ins().jump(cont_blk, &[]);
                    self.terminated = true;
                }
                Ok(())
            }
            Stmt::Return(expr_opt, _) => {
                if self.is_main {
                    self.emit_free_weak_vars();
                    for lv in &self.list_vars {
                        let handle = self.builder.use_var(*lv);
                        self.builder.ins().call(self.refs.list_free, &[handle]);
                    }
                    for tv in &self.text_var_list {
                        let handle = self.builder.use_var(*tv);
                        self.builder.ins().call(self.refs.str_free, &[handle]);
                    }
                    for sv in &self.struct_var_list {
                        let handle = self.builder.use_var(*sv);
                        self.builder.ins().call(self.refs.struct_free, &[handle]);
                    }
                    for mv in &self.map_vars {
                        let handle = self.builder.use_var(*mv);
                        self.builder.ins().call(self.refs.map_free, &[handle]);
                    }
                    self.emit_trace_pop();
                    let ec = self.builder.ins().call(self.refs.ext["zeng_rt_check_uncaught_at_exit"], &[]);
                    let code = self.builder.inst_results(ec)[0];
                    self.builder.ins().return_(&[code]);
                } else if self.is_route {
                    let handle = match expr_opt {
                        Some(Expr::ObjectLiteral(pairs)) => {
                            let jh = self.emit_json_literal(pairs)?;
                            let fref = self.refs.ext["zeng_rt_res_json"];
                            let c = self.builder.ins().call(fref, &[jh]);
                            self.builder.inst_results(c)[0]
                        }
                        Some(e) if self.is_text_expr(e) => self.emit_expr_text(e)?,
                        Some(e) => {
                            let v = self.emit_expr_f64(e)?;
                            let fref = self.refs.ext["zeng_rt_num_to_str"];
                            let c = self.builder.ins().call(fref, &[v]);
                            self.builder.inst_results(c)[0]
                        }
                        None => self.emit_str_lit_handle("")?,
                    };
                    self.emit_free_weak_vars();
                    self.emit_trace_pop();
                    self.builder.ins().return_(&[handle]);
                } else if self.ret_is_text {
                    let handle = match expr_opt {
                        Some(e) if self.is_text_expr(e) => self.emit_expr_text(e)?,
                        Some(e) => {
                            let v = self.emit_expr_f64(e)?;
                            let fref = self.refs.ext["zeng_rt_num_to_str"];
                            let c = self.builder.ins().call(fref, &[v]);
                            self.builder.inst_results(c)[0]
                        }
                        None => self.emit_str_lit_handle("")?,
                    };
                    self.emit_free_weak_vars();
                    self.emit_trace_pop();
                    self.builder.ins().return_(&[handle]);
                } else if self.ret_is_ptr {
                    let handle = match expr_opt {
                        Some(e) => self.emit_expr_ptr(e)?,
                        None => self.builder.ins().iconst(self.ptr_ty, 0),
                    };
                    self.emit_free_weak_vars();
                    self.emit_trace_pop();
                    self.builder.ins().return_(&[handle]);
                } else {
                    let val = if let Some(expr) = expr_opt {
                        self.emit_expr_f64(expr)?
                    } else {
                        self.builder.ins().f64const(0.0)
                    };
                    self.emit_free_weak_vars();
                    self.emit_trace_pop();
                    self.builder.ins().return_(&[val]);
                }
                self.terminated = true;
                Ok(())
            }
            Stmt::Route { .. }
            | Stmt::ServerConfig { .. }
            | Stmt::StaticMount { .. }
            | Stmt::BeforeHook { .. } => Ok(()),
            Stmt::Expr(Expr::Call { callee, args, .. }, _) => {
                if matches!(callee.as_ref(), Expr::Ident(n) if n == "assert") {
                    let ok = if let Some(a) = args.first() {
                        self.emit_expr_bool(&a.value)?
                    } else {
                        self.builder.ins().iconst(types::I8, 0)
                    };
                    let ok_blk = self.builder.create_block();
                    let fail_blk = self.builder.create_block();
                    self.builder.ins().brif(ok, ok_blk, &[], fail_blk, &[]);
                    self.builder.switch_to_block(fail_blk);
                    self.builder.seal_block(fail_blk);
                    if let Some(m) = args.get(1) {
                        let mh = self.emit_expr_text(&m.value)?;
                        self.builder.ins().call(self.refs.ext["zeng_rt_runtime_error_h"], &[mh]);
                    } else {
                        let (mp, ml) = self.emit_string_ptr("AssertionError: assertion failed")?;
                        self.builder.ins().call(self.refs.ext["zeng_rt_runtime_error"], &[mp, ml]);
                    }
                    self.builder.ins().jump(ok_blk, &[]);
                    self.builder.switch_to_block(ok_blk);
                    self.builder.seal_block(ok_blk);
                } else if matches!(callee.as_ref(), Expr::Ident(n) if n == "assertEq" || n == "assertNe") {
                    let is_eq = matches!(callee.as_ref(), Expr::Ident(n) if n == "assertEq");
                    let cond_ok = if args.len() >= 2 {
                        let a = &args[0].value;
                        let b = &args[1].value;
                        let eq_val = if self.is_text_expr(a) || self.is_text_expr(b) {
                            let ah = self.emit_expr_text(a)?;
                            let bh = self.emit_expr_text(b)?;
                            let c = self.builder.ins().call(self.refs.str_eq, &[ah, bh]);
                            self.builder.inst_results(c)[0]
                        } else {
                            let av = self.emit_expr_f64(a)?;
                            let bv = self.emit_expr_f64(b)?;
                            self.builder.ins().fcmp(FloatCC::Equal, av, bv)
                        };
                        if is_eq {
                            eq_val
                        } else {
                            let one = self.builder.ins().iconst(types::I8, 1);
                            self.builder.ins().bxor(eq_val, one)
                        }
                    } else {
                        self.builder.ins().iconst(types::I8, 0)
                    };
                    let ok_blk = self.builder.create_block();
                    let fail_blk = self.builder.create_block();
                    self.builder.ins().brif(cond_ok, ok_blk, &[], fail_blk, &[]);
                    self.builder.switch_to_block(fail_blk);
                    self.builder.seal_block(fail_blk);
                    if let Some(m) = args.get(2) {
                        let mh = self.emit_expr_text(&m.value)?;
                        self.builder.ins().call(self.refs.ext["zeng_rt_runtime_error_h"], &[mh]);
                    } else {
                        let msg = if is_eq { "AssertionError: assertEq failed" } else { "AssertionError: assertNe failed" };
                        let (mp, ml) = self.emit_string_ptr(msg)?;
                        self.builder.ins().call(self.refs.ext["zeng_rt_runtime_error"], &[mp, ml]);
                    }
                    self.builder.ins().jump(ok_blk, &[]);
                    self.builder.switch_to_block(ok_blk);
                    self.builder.seal_block(ok_blk);
                } else if matches!(callee.as_ref(), Expr::Ident(n) if n == "print") {
                    if let Some(arg) = args.first().map(|a| &a.value) {
                        if let Expr::Str(raw) = arg {
                            for (is_expr, seg) in Self::split_interpolation(raw) {
                                if is_expr {
                                    if let Some(&tvar) = self.text_vars.get(seg.trim()) {
                                        let handle = self.builder.use_var(tvar);
                                        self.builder
                                            .ins()
                                            .call(self.refs.print_str_handle, &[handle]);
                                    } else if let Some(expr) = Self::parse_interp_expr(&seg) {
                                        if self.is_text_expr(&expr) {
                                            let handle = self.emit_expr_text(&expr)?;
                                            self.builder
                                                .ins()
                                                .call(self.refs.print_str_handle, &[handle]);
                                        } else {
                                            let v = self.emit_expr_f64(&expr)?;
                                            self.builder.ins().call(self.refs.print_num, &[v]);
                                        }
                                    } else {
                                        self.emit_print_str(&format!("{{{seg}}}"))?;
                                    }
                                } else {
                                    self.emit_print_str(&seg)?;
                                }
                            }
                        } else if self.is_text_expr(arg) {
                            let handle = self.emit_expr_text(arg)?;
                            self.builder
                                .ins()
                                .call(self.refs.print_str_handle, &[handle]);
                        } else {
                            let v = self.emit_expr_f64(arg)?;
                            self.builder.ins().call(self.refs.print_num, &[v]);
                        }
                    }
                    self.builder.ins().call(self.refs.println, &[]);
                } else if matches!(callee.as_ref(), Expr::Ident(n) if n == "input") {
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
                    let (ptr_val, len_val) = self.emit_string_ptr(&prompt)?;
                    let call = self
                        .builder
                        .ins()
                        .call(self.refs.input_num, &[ptr_val, len_val]);
                    let val = self.builder.inst_results(call)[0];
                    if let Some(vname) = bind_var {
                        let var = self.ensure_var(&vname);
                        self.builder.def_var(var, val);
                    }
                } else if let Expr::Member { object, name } = callee.as_ref() {
                    if matches!(object.as_ref(), Expr::Ident(n) if n == "draw") {
                        match name.as_str() {
                            "clear" => {
                                let ch = if let Some(a) = args.first() {
                                    self.emit_expr_text(&a.value)?
                                } else {
                                    let (p, l) = self.emit_string_ptr("#000000")?;
                                    let c = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                                    self.builder.inst_results(c)[0]
                                };
                                let fref = self.refs.ext["zeng_rt_draw_clear"];
                                self.builder.ins().call(fref, &[ch]);
                            }
                            "rect" | "rectOutline" => {
                                if args.len() >= 5 {
                                    let mut vals = Vec::with_capacity(5);
                                    for a in &args[..4] {
                                        vals.push(self.emit_expr_f64(&a.value)?);
                                    }
                                    vals.push(self.emit_expr_text(&args[4].value)?);
                                    let sym = if name == "rect" {
                                        "zeng_rt_draw_rect"
                                    } else {
                                        "zeng_rt_draw_rect_outline"
                                    };
                                    let fref = self.refs.ext[sym];
                                    self.builder.ins().call(fref, &vals);
                                }
                            }
                            "circle" => {
                                if args.len() >= 4 {
                                    let mut vals = Vec::with_capacity(4);
                                    for a in &args[..3] {
                                        vals.push(self.emit_expr_f64(&a.value)?);
                                    }
                                    vals.push(self.emit_expr_text(&args[3].value)?);
                                    let fref = self.refs.ext["zeng_rt_draw_circle"];
                                    self.builder.ins().call(fref, &vals);
                                }
                            }
                            "line" => {
                                if args.len() >= 7 {
                                    let mut vals = Vec::with_capacity(7);
                                    for a in &args[..6] {
                                        vals.push(self.emit_expr_f64(&a.value)?);
                                    }
                                    vals.push(self.emit_expr_text(&args[6].value)?);
                                    let fref = self.refs.ext["zeng_rt_draw3d_line"];
                                    self.builder.ins().call(fref, &vals);
                                } else if args.len() >= 5 {
                                    let mut vals = Vec::with_capacity(5);
                                    for a in &args[..4] {
                                        vals.push(self.emit_expr_f64(&a.value)?);
                                    }
                                    vals.push(self.emit_expr_text(&args[4].value)?);
                                    let fref = self.refs.ext["zeng_rt_draw_line"];
                                    self.builder.ins().call(fref, &vals);
                                }
                            }
                            "line3d" if args.len() >= 7 => {
                                let mut vals = Vec::with_capacity(7);
                                for a in &args[..6] { vals.push(self.emit_expr_f64(&a.value)?); }
                                vals.push(self.emit_expr_text(&args[6].value)?);
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw3d_line"], &vals);
                            }
                            "grid" if args.len() >= 3 => {
                                let s = self.emit_expr_f64(&args[0].value)?;
                                let st = self.emit_expr_f64(&args[1].value)?;
                                let ch = self.emit_expr_text(&args[2].value)?;
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw3d_grid"], &[s, st, ch]);
                            }
                            "cube" | "pyramid" if args.len() >= 6 => {
                                let mut vals = Vec::with_capacity(6);
                                for a in &args[..5] { vals.push(self.emit_expr_f64(&a.value)?); }
                                vals.push(self.emit_expr_text(&args[5].value)?);
                                let sym = if name == "cube" { "zeng_rt_draw3d_cube" } else { "zeng_rt_draw3d_pyramid" };
                                self.builder.ins().call(self.refs.ext[sym], &vals);
                            }
                            "box" if args.len() >= 10 => {
                                let mut vals = Vec::with_capacity(10);
                                for a in &args[..9] { vals.push(self.emit_expr_f64(&a.value)?); }
                                vals.push(self.emit_expr_text(&args[9].value)?);
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw3d_box"], &vals);
                            }
                            "cylinder" | "cone" | "plane" if args.len() >= 6 => {
                                let mut vals = Vec::with_capacity(6);
                                for a in &args[..5] { vals.push(self.emit_expr_f64(&a.value)?); }
                                vals.push(self.emit_expr_text(&args[5].value)?);
                                let sym = match name.as_str() {
                                    "cylinder" => "zeng_rt_draw3d_cylinder",
                                    "cone" => "zeng_rt_draw3d_cone",
                                    _ => "zeng_rt_draw3d_plane",
                                };
                                self.builder.ins().call(self.refs.ext[sym], &vals);
                            }
                            "sphere" if args.len() >= 5 => {
                                let mut vals = Vec::with_capacity(5);
                                for a in &args[..4] { vals.push(self.emit_expr_f64(&a.value)?); }
                                vals.push(self.emit_expr_text(&args[4].value)?);
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw3d_sphere"], &vals);
                            }
                            "billboard" if args.len() >= 5 => {
                                let mut vals = Vec::with_capacity(5);
                                for a in &args[..4] { vals.push(self.emit_expr_f64(&a.value)?); }
                                vals.push(self.emit_expr_text(&args[4].value)?);
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw_billboard"], &vals);
                            }
                            "label3d" if args.len() >= 6 => {
                                let wx = self.emit_expr_f64(&args[0].value)?;
                                let wy = self.emit_expr_f64(&args[1].value)?;
                                let wz = self.emit_expr_f64(&args[2].value)?;
                                let th = self.emit_expr_text(&args[3].value)?;
                                let sc = self.emit_expr_f64(&args[4].value)?;
                                let ch = self.emit_expr_text(&args[5].value)?;
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw_label3d"], &[wx, wy, wz, th, sc, ch]);
                            }
                            "label3d" if args.len() == 5 => {
                                let wx = self.emit_expr_f64(&args[0].value)?;
                                let wy = self.emit_expr_f64(&args[1].value)?;
                                let wz = self.emit_expr_f64(&args[2].value)?;
                                let th = self.emit_expr_text(&args[3].value)?;
                                let sc = self.builder.ins().f64const(1.0);
                                let ch = self.emit_expr_text(&args[4].value)?;
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw_label3d"], &[wx, wy, wz, th, sc, ch]);
                            }
                            "triangle" => {
                                if args.len() >= 7 {
                                    let mut vals = Vec::with_capacity(7);
                                    for a in &args[..6] {
                                        vals.push(self.emit_expr_f64(&a.value)?);
                                    }
                                    vals.push(self.emit_expr_text(&args[6].value)?);
                                    let fref = self.refs.ext["zeng_rt_draw_triangle"];
                                    self.builder.ins().call(fref, &vals);
                                }
                            }
                            "roundRect" if args.len() >= 6 => {
                                let mut vals = Vec::with_capacity(6);
                                for a in &args[..5] { vals.push(self.emit_expr_f64(&a.value)?); }
                                vals.push(self.emit_expr_text(&args[5].value)?);
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw_round_rect"], &vals);
                            }
                            "circleOutline" if args.len() >= 4 => {
                                let mut vals = Vec::with_capacity(4);
                                for a in &args[..3] { vals.push(self.emit_expr_f64(&a.value)?); }
                                vals.push(self.emit_expr_text(&args[3].value)?);
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw_circle_outline"], &vals);
                            }
                            "ellipse" if args.len() >= 5 => {
                                let mut vals = Vec::with_capacity(5);
                                for a in &args[..4] { vals.push(self.emit_expr_f64(&a.value)?); }
                                vals.push(self.emit_expr_text(&args[4].value)?);
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw_ellipse"], &vals);
                            }
                            "pixel" if args.len() >= 3 => {
                                let x = self.emit_expr_f64(&args[0].value)?;
                                let y = self.emit_expr_f64(&args[1].value)?;
                                let ch = self.emit_expr_text(&args[2].value)?;
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw_pixel"], &[x, y, ch]);
                            }
                            "text" if args.len() >= 5 => {
                                let x = self.emit_expr_f64(&args[0].value)?;
                                let y = self.emit_expr_f64(&args[1].value)?;
                                let th = self.emit_expr_text(&args[2].value)?;
                                let sc = self.emit_expr_f64(&args[3].value)?;
                                let ch = self.emit_expr_text(&args[4].value)?;
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw_text"], &[x, y, th, sc, ch]);
                            }
                            "text" if args.len() == 4 => {
                                let x = self.emit_expr_f64(&args[0].value)?;
                                let y = self.emit_expr_f64(&args[1].value)?;
                                let th = self.emit_expr_text(&args[2].value)?;
                                let sc = self.builder.ins().f64const(1.0);
                                let ch = self.emit_expr_text(&args[3].value)?;
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw_text"], &[x, y, th, sc, ch]);
                            }
                            "sprite" if args.len() >= 5 => {
                                let mut vals = Vec::with_capacity(5);
                                for a in &args[..5] { vals.push(self.emit_expr_f64(&a.value)?); }
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw_sprite"], &vals);
                            }
                            "spriteRegion" if args.len() >= 9 => {
                                let mut vals = Vec::with_capacity(9);
                                for a in &args[..9] { vals.push(self.emit_expr_f64(&a.value)?); }
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw_sprite_region"], &vals);
                            }
                            "model" if args.len() >= 9 => {
                                let mut vals = Vec::with_capacity(9);
                                for a in &args[..8] { vals.push(self.emit_expr_f64(&a.value)?); }
                                vals.push(self.emit_expr_text(&args[8].value)?);
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw_model"], &vals);
                            }
                            "modelTextured" if args.len() >= 9 => {
                                let mut vals = Vec::with_capacity(9);
                                for a in &args[..9] { vals.push(self.emit_expr_f64(&a.value)?); }
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw_model_textured"], &vals);
                            }
                            "boxTextured" if args.len() >= 10 => {
                                let mut vals = Vec::with_capacity(10);
                                for a in &args[..10] { vals.push(self.emit_expr_f64(&a.value)?); }
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw_box_textured"], &vals);
                            }
                            "shadowEnable" if !args.is_empty() => {
                                let e = self.emit_expr_f64(&args[0].value)?;
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw_shadow_enable"], &[e]);
                            }
                            "shadowPlane" if !args.is_empty() => {
                                let y = self.emit_expr_f64(&args[0].value)?;
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw_shadow_plane"], &[y]);
                            }
                            _ => {}
                        }
                    } else if matches!(object.as_ref(), Expr::Ident(n) if n == "camera") {
                        if name == "set" && args.len() >= 5 {
                            let mut vals = Vec::with_capacity(5);
                            for a in &args[..5] { vals.push(self.emit_expr_f64(&a.value)?); }
                            self.builder.ins().call(self.refs.ext["zeng_rt_camera_set"], &vals);
                        } else if name == "lookAt" && args.len() >= 6 {
                            let mut vals = Vec::with_capacity(6);
                            for a in &args[..6] { vals.push(self.emit_expr_f64(&a.value)?); }
                            self.builder.ins().call(self.refs.ext["zeng_rt_camera_look_at"], &vals);
                        } else if name == "fov" && !args.is_empty() {
                            let d = self.emit_expr_f64(&args[0].value)?;
                            self.builder.ins().call(self.refs.ext["zeng_rt_camera_fov"], &[d]);
                        }
                    } else if matches!(object.as_ref(), Expr::Ident(n) if n == "light") && name == "set" && args.len() >= 4 {
                        let mut vals = Vec::with_capacity(4);
                        for a in &args[..4] { vals.push(self.emit_expr_f64(&a.value)?); }
                        self.builder.ins().call(self.refs.ext["zeng_rt_light_set"], &vals);
                    } else if matches!(object.as_ref(), Expr::Ident(n) if n == "draw3d") {
                        match name.as_str() {
                            "clear" => {
                                let ch = if let Some(a) = args.first() {
                                    self.emit_expr_text(&a.value)?
                                } else {
                                    let (p, l) = self.emit_string_ptr("#000000")?;
                                    let c = self.builder.ins().call(self.refs.str_from_utf8, &[p, l]);
                                    self.builder.inst_results(c)[0]
                                };
                                let fref = self.refs.ext["zeng_rt_draw3d_clear"];
                                self.builder.ins().call(fref, &[ch]);
                            }
                            "grid" if args.len() >= 3 => {
                                let s = self.emit_expr_f64(&args[0].value)?;
                                let st = self.emit_expr_f64(&args[1].value)?;
                                let ch = self.emit_expr_text(&args[2].value)?;
                                let fref = self.refs.ext["zeng_rt_draw3d_grid"];
                                self.builder.ins().call(fref, &[s, st, ch]);
                            }
                            "cube" | "pyramid" if args.len() >= 6 => {
                                let mut vals = Vec::with_capacity(6);
                                for a in &args[..5] {
                                    vals.push(self.emit_expr_f64(&a.value)?);
                                }
                                vals.push(self.emit_expr_text(&args[5].value)?);
                                let sym = if name == "cube" {
                                    "zeng_rt_draw3d_cube"
                                } else {
                                    "zeng_rt_draw3d_pyramid"
                                };
                                let fref = self.refs.ext[sym];
                                self.builder.ins().call(fref, &vals);
                            }
                            "sphere" if args.len() >= 5 => {
                                let mut vals = Vec::with_capacity(5);
                                for a in &args[..4] {
                                    vals.push(self.emit_expr_f64(&a.value)?);
                                }
                                vals.push(self.emit_expr_text(&args[4].value)?);
                                let fref = self.refs.ext["zeng_rt_draw3d_sphere"];
                                self.builder.ins().call(fref, &vals);
                            }
                            "line" if args.len() >= 7 => {
                                let mut vals = Vec::with_capacity(7);
                                for a in &args[..6] {
                                    vals.push(self.emit_expr_f64(&a.value)?);
                                }
                                vals.push(self.emit_expr_text(&args[6].value)?);
                                let fref = self.refs.ext["zeng_rt_draw3d_line"];
                                self.builder.ins().call(fref, &vals);
                            }
                            "box" if args.len() >= 10 => {
                                let mut vals = Vec::with_capacity(10);
                                for a in &args[..9] { vals.push(self.emit_expr_f64(&a.value)?); }
                                vals.push(self.emit_expr_text(&args[9].value)?);
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw3d_box"], &vals);
                            }
                            "cylinder" if args.len() >= 6 => {
                                let mut vals = Vec::with_capacity(6);
                                for a in &args[..5] { vals.push(self.emit_expr_f64(&a.value)?); }
                                vals.push(self.emit_expr_text(&args[5].value)?);
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw3d_cylinder"], &vals);
                            }
                            "cone" if args.len() >= 6 => {
                                let mut vals = Vec::with_capacity(6);
                                for a in &args[..5] { vals.push(self.emit_expr_f64(&a.value)?); }
                                vals.push(self.emit_expr_text(&args[5].value)?);
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw3d_cone"], &vals);
                            }
                            "plane" if args.len() >= 6 => {
                                let mut vals = Vec::with_capacity(6);
                                for a in &args[..5] { vals.push(self.emit_expr_f64(&a.value)?); }
                                vals.push(self.emit_expr_text(&args[5].value)?);
                                self.builder.ins().call(self.refs.ext["zeng_rt_draw3d_plane"], &vals);
                            }
                            _ => {}
                        }
                    } else if matches!(object.as_ref(), Expr::Ident(n) if n == "sys") && name == "sleep" {
                        let ms = if let Some(a) = args.first() {
                            self.emit_expr_f64(&a.value)?
                        } else {
                            self.builder.ins().f64const(0.0)
                        };
                        let fref = self.refs.ext["zeng_rt_sys_sleep"];
                        self.builder.ins().call(fref, &[ms]);
                    } else if name == "remove" {
                        if let Expr::Ident(map_name) = object.as_ref() {
                            if let Some(&map_var) = self.maps.get(map_name) {
                                let handle = self.builder.use_var(map_var);
                                let kh = if let Some(a) = args.first() {
                                    self.emit_expr_text(&a.value)?
                                } else {
                                    let (p, l) = self.emit_string_ptr("")?;
                                    let c = self
                                        .builder
                                        .ins()
                                        .call(self.refs.str_from_utf8, &[p, l]);
                                    self.builder.inst_results(c)[0]
                                };
                                self.builder
                                    .ins()
                                    .call(self.refs.map_remove, &[handle, kh]);
                            } else if let Some(&mv) = self.pmaps.get(map_name) {
                                let handle = self.builder.use_var(mv);
                                let kh = if let Some(a) = args.first() {
                                    self.emit_expr_text(&a.value)?
                                } else {
                                    self.emit_str_lit_handle("")?
                                };
                                self.builder.ins().call(self.refs.ext["zeng_rt_pmap_remove"], &[handle, kh]);
                            }
                        }
                    } else if name == "clear" {
                        if let Expr::Ident(list_name) = object.as_ref() {
                            if self.refs.shared_str_lists.contains(list_name) {
                                let kh = self.emit_str_lit_handle(list_name)?;
                                self.builder.ins().call(self.refs.ext["zeng_rt_win_slist_clear"], &[kh]);
                            } else if self.refs.shared_lists.contains(list_name) {
                                let kh = self.emit_str_lit_handle(list_name)?;
                                self.builder.ins().call(self.refs.ext["zeng_rt_win_list_clear"], &[kh]);
                            } else if let Some(&lv) = self.plists.get(list_name) {
                                let handle = self.builder.use_var(lv);
                                self.builder.ins().call(self.refs.ext["zeng_rt_plist_clear"], &[handle]);
                            } else if let Some(&mv) = self.pmaps.get(list_name) {
                                let handle = self.builder.use_var(mv);
                                self.builder.ins().call(self.refs.ext["zeng_rt_pmap_clear"], &[handle]);
                            } else if let Some(&lv) = self.text_lists.get(list_name) {
                                let handle = self.builder.use_var(lv);
                                self.builder.ins().call(self.refs.ext["zeng_rt_slist_clear"], &[handle]);
                            } else if let Some(&list_var) = self.lists.get(list_name) {
                                let handle = self.builder.use_var(list_var);
                                self.builder.ins().call(self.refs.list_clear, &[handle]);
                            }
                        }
                    } else if name == "reserve" {
                        if let Expr::Ident(list_name) = object.as_ref() {
                            if let Some(&list_var) = self.lists.get(list_name) {
                                let handle = self.builder.use_var(list_var);
                                let v = if let Some(a) = args.first() {
                                    self.emit_expr_f64(&a.value)?
                                } else {
                                    self.builder.ins().f64const(0.0)
                                };
                                self.builder.ins().call(self.refs.ext["zeng_rt_list_reserve"], &[handle, v]);
                            }
                        }
                    } else if name == "add" {
                        if let Expr::Ident(list_name) = object.as_ref() {
                            if self.refs.shared_str_lists.contains(list_name) {
                                let v = if let Some(a) = args.first() {
                                    self.emit_expr_text(&a.value)?
                                } else {
                                    self.emit_str_lit_handle("")?
                                };
                                let kh = self.emit_str_lit_handle(list_name)?;
                                self.builder.ins().call(self.refs.ext["zeng_rt_win_slist_push"], &[kh, v]);
                            } else if self.refs.shared_lists.contains(list_name) {
                                let v = if let Some(a) = args.first() {
                                    self.emit_expr_f64(&a.value)?
                                } else {
                                    self.builder.ins().f64const(0.0)
                                };
                                let kh = self.emit_str_lit_handle(list_name)?;
                                self.builder.ins().call(self.refs.ext["zeng_rt_win_list_push"], &[kh, v]);
                            } else if let Some(&lv) = self.plists.get(list_name) {
                                let v = if let Some(a) = args.first() {
                                    self.emit_expr_ptr(&a.value)?
                                } else {
                                    self.builder.ins().iconst(self.ptr_ty, 0)
                                };
                                let handle = self.builder.use_var(lv);
                                self.builder.ins().call(self.refs.ext["zeng_rt_plist_add"], &[handle, v]);
                            } else if let Some(&lv) = self.text_lists.get(list_name) {
                                let v = if let Some(a) = args.first() {
                                    self.emit_expr_text(&a.value)?
                                } else {
                                    self.emit_str_lit_handle("")?
                                };
                                let handle = self.builder.use_var(lv);
                                self.builder.ins().call(self.refs.ext["zeng_rt_slist_add"], &[handle, v]);
                            } else if let Some(&list_var) = self.lists.get(list_name) {
                                let v = if let Some(a) = args.first() {
                                    self.emit_expr_f64(&a.value)?
                                } else {
                                    self.builder.ins().f64const(0.0)
                                };
                                let handle = self.builder.use_var(list_var);
                                self.builder.ins().call(self.refs.list_add, &[handle, v]);
                            }
                        }
                    } else {
                        let call_expr = Expr::Call {
                            callee: callee.clone(),
                            type_args: Vec::new(),
                            args: args.clone(),
                        };
                        let _ = self.emit_expr_f64(&call_expr)?;
                    }
                }
                Ok(())
            }
            Stmt::Expr(expr, _) => {
                let _ = self.emit_expr_f64(expr)?;
                Ok(())
            }
            Stmt::Throw { value, .. } => {
                let mh = if self.is_text_expr(value) {
                    self.emit_expr_text(value)?
                } else {
                    let v = self.emit_expr_f64(value)?;
                    let c = self.builder.ins().call(self.refs.ext["zeng_rt_num_to_str"], &[v]);
                    self.builder.inst_results(c)[0]
                };
                self.builder.ins().call(self.refs.ext["zeng_rt_throw"], &[mh]);
                if let Some(catch_blk) = self.catch_target {
                    self.builder.ins().jump(catch_blk, &[]);
                    self.terminated = true;
                }
                Ok(())
            }
            Stmt::TryCatch {
                try_body,
                catch_var,
                catch_body,
                finally_body,
                ..
            } => {
                let catch_blk = self.builder.create_block();
                let finally_blk = self.builder.create_block();
                let prev_catch = self.catch_target;
                self.catch_target = Some(catch_blk);
                self.terminated = false;
                for s in try_body {
                    if self.terminated {
                        break;
                    }
                    self.emit_stmt(s)?;
                    if !self.terminated {
                        let hc = self.builder.ins().call(self.refs.ext["zeng_rt_has_err"], &[]);
                        let has_err = self.builder.inst_results(hc)[0];
                        let cont_blk = self.builder.create_block();
                        self.builder.ins().brif(has_err, catch_blk, &[], cont_blk, &[]);
                        self.builder.switch_to_block(cont_blk);
                        self.builder.seal_block(cont_blk);
                    }
                }
                self.catch_target = prev_catch;
                let try_term = self.terminated;
                if !try_term {
                    self.builder.ins().jump(finally_blk, &[]);
                }

                self.builder.switch_to_block(catch_blk);
                self.builder.seal_block(catch_blk);
                self.terminated = false;
                let tc = self.builder.ins().call(self.refs.ext["zeng_rt_take_err"], &[]);
                let err_h = self.builder.inst_results(tc)[0];
                if let Some(cv) = catch_var {
                    let tvar = if let Some(&existing) = self.text_vars.get(cv) {
                        existing
                    } else {
                        let v = self.builder.declare_var(self.ptr_ty);
                        self.text_vars.insert(cv.clone(), v);
                        v
                    };
                    self.builder.def_var(tvar, err_h);
                }
                for s in catch_body {
                    if self.terminated {
                        break;
                    }
                    self.emit_stmt(s)?;
                }
                if !self.terminated {
                    self.builder.ins().jump(finally_blk, &[]);
                }

                self.builder.switch_to_block(finally_blk);
                self.builder.seal_block(finally_blk);
                self.terminated = false;
                for s in finally_body {
                    if self.terminated {
                        break;
                    }
                    self.emit_stmt(s)?;
                }
                Ok(())
            }
            Stmt::TimerHook { .. } => Ok(()),
            Stmt::ComponentDecl { .. }
            | Stmt::Computed { .. }
            | Stmt::Watch { .. }
            | Stmt::OnMount { .. }
            | Stmt::WsDecl { .. } => Ok(()),
        }
    }
}

fn make_sig<M: Module>(module: &M, params: &[Type], ret: Option<Type>) -> Signature {
    let mut sig = module.make_signature();
    for &p in params {
        sig.params.push(AbiParam::new(p));
    }
    if let Some(r) = ret {
        sig.returns.push(AbiParam::new(r));
    }
    sig
}

fn declare_runtime<M: Module>(module: &mut M, ptr_ty: Type) -> Result<RuntimeFuncs, String> {
    let mut decl = |name: &str, params: &[Type], ret: Option<Type>| -> Result<FuncId, String> {
        let sig = make_sig(module, params, ret);
        module
            .declare_function(name, Linkage::Import, &sig)
            .map_err(|e| format!("Failed to declare runtime fn {name}: {e}"))
    };
    Ok(RuntimeFuncs {
        print_str: decl("zeng_rt_print_str", &[ptr_ty, ptr_ty], None)?,
        print_num: decl("zeng_rt_print_num", &[types::F64], None)?,
        println: decl("zeng_rt_println", &[], None)?,
        random_range: decl(
            "zeng_rt_random_range",
            &[types::F64, types::F64],
            Some(types::F64),
        )?,
        input_num: decl("zeng_rt_input_num", &[ptr_ty, ptr_ty], Some(types::F64))?,
        list_new: decl("zeng_rt_list_new", &[], Some(ptr_ty))?,
        list_add: decl("zeng_rt_list_add", &[ptr_ty, types::F64], None)?,
        list_len: decl("zeng_rt_list_len", &[ptr_ty], Some(types::F64))?,
        list_free: decl("zeng_rt_list_free", &[ptr_ty], None)?,
        list_get: decl("zeng_rt_list_get", &[ptr_ty, types::F64], Some(types::F64))?,
        list_set: decl("zeng_rt_list_set", &[ptr_ty, types::F64, types::F64], None)?,
        str_from_utf8: decl("zeng_rt_str_from_utf8", &[ptr_ty, ptr_ty], Some(ptr_ty))?,
        print_str_handle: decl("zeng_rt_print_str_handle", &[ptr_ty], None)?,
        str_free: decl("zeng_rt_str_free", &[ptr_ty], None)?,
        str_concat: decl("zeng_rt_str_concat", &[ptr_ty, ptr_ty], Some(ptr_ty))?,
        str_eq: decl("zeng_rt_str_eq", &[ptr_ty, ptr_ty], Some(types::I8))?,
        str_len: decl("zeng_rt_str_len", &[ptr_ty], Some(types::F64))?,
        str_upper: decl("zeng_rt_str_upper", &[ptr_ty], Some(ptr_ty))?,
        str_lower: decl("zeng_rt_str_lower", &[ptr_ty], Some(ptr_ty))?,
        str_contains: decl("zeng_rt_str_contains", &[ptr_ty, ptr_ty], Some(types::F64))?,
        http_clear: decl("zeng_rt_http_clear", &[], None)?,
        http_register: decl(
            "zeng_rt_http_register",
            &[ptr_ty, ptr_ty, ptr_ty, ptr_ty, ptr_ty],
            None,
        )?,
        http_serve: decl("zeng_rt_http_serve", &[types::I64], None)?,
        fmod: decl("zeng_rt_fmod", &[types::F64, types::F64], Some(types::F64))?,
        math_sqrt: decl("zeng_rt_math_sqrt", &[types::F64], Some(types::F64))?,
        math_abs: decl("zeng_rt_math_abs", &[types::F64], Some(types::F64))?,
        math_floor: decl("zeng_rt_math_floor", &[types::F64], Some(types::F64))?,
        math_ceil: decl("zeng_rt_math_ceil", &[types::F64], Some(types::F64))?,
        math_pow: decl("zeng_rt_math_pow", &[types::F64, types::F64], Some(types::F64))?,
        math_max: decl("zeng_rt_math_max", &[types::F64, types::F64], Some(types::F64))?,
        math_min: decl("zeng_rt_math_min", &[types::F64, types::F64], Some(types::F64))?,
        fs_write_text: decl(
            "zeng_rt_fs_write_text",
            &[ptr_ty, ptr_ty],
            Some(types::F64),
        )?,
        fs_read_text: decl("zeng_rt_fs_read_text", &[ptr_ty], Some(ptr_ty))?,
        time_now: decl("zeng_rt_time_now", &[], Some(types::F64))?,
        struct_new: decl("zeng_rt_struct_new", &[types::I64], Some(ptr_ty))?,
        struct_get: decl(
            "zeng_rt_struct_get",
            &[ptr_ty, types::I64],
            Some(types::F64),
        )?,
        struct_set: decl("zeng_rt_struct_set", &[ptr_ty, types::I64, types::F64], None)?,
        struct_free: decl("zeng_rt_struct_free", &[ptr_ty], None)?,
        map_new: decl("zeng_rt_map_new", &[], Some(ptr_ty))?,
        map_set: decl("zeng_rt_map_set", &[ptr_ty, ptr_ty, types::F64], None)?,
        map_get: decl("zeng_rt_map_get", &[ptr_ty, ptr_ty], Some(types::F64))?,
        map_has: decl("zeng_rt_map_has", &[ptr_ty, ptr_ty], Some(types::F64))?,
        map_remove: decl("zeng_rt_map_remove", &[ptr_ty, ptr_ty], None)?,
        map_len: decl("zeng_rt_map_len", &[ptr_ty], Some(types::F64))?,
        map_free: decl("zeng_rt_map_free", &[ptr_ty], None)?,
        list_pop: decl("zeng_rt_list_pop", &[ptr_ty], Some(types::F64))?,
        list_contains: decl(
            "zeng_rt_list_contains",
            &[ptr_ty, types::F64],
            Some(types::F64),
        )?,
        list_clear: decl("zeng_rt_list_clear", &[ptr_ty], None)?,
        str_trim: decl("zeng_rt_str_trim", &[ptr_ty], Some(ptr_ty))?,
        str_replace: decl("zeng_rt_str_replace", &[ptr_ty, ptr_ty, ptr_ty], Some(ptr_ty))?,
        str_starts_with: decl(
            "zeng_rt_str_starts_with",
            &[ptr_ty, ptr_ty],
            Some(types::F64),
        )?,
        str_ends_with: decl(
            "zeng_rt_str_ends_with",
            &[ptr_ty, ptr_ty],
            Some(types::F64),
        )?,
        ext: {
            let mut m = HashMap::new();
            for name in [
                "zeng_rt_math_fact", "zeng_rt_math_sin", "zeng_rt_math_cos", "zeng_rt_math_tan",
                "zeng_rt_math_asin", "zeng_rt_math_acos", "zeng_rt_math_atan", "zeng_rt_math_log",
                "zeng_rt_math_ln", "zeng_rt_math_log2", "zeng_rt_math_exp", "zeng_rt_math_round",
                "zeng_rt_math_sign", "zeng_rt_math_deg", "zeng_rt_math_rad",
            ] {
                m.insert(name, decl(name, &[types::F64], Some(types::F64))?);
            }
            for name in [
                "zeng_rt_math_comb", "zeng_rt_math_perm", "zeng_rt_math_gcd",
                "zeng_rt_math_lcm", "zeng_rt_math_atan2",
            ] {
                m.insert(name, decl(name, &[types::F64, types::F64], Some(types::F64))?);
            }
            for name in ["zeng_rt_math_clamp", "zeng_rt_math_lerp"] {
                m.insert(name, decl(name, &[types::F64, types::F64, types::F64], Some(types::F64))?);
            }
            for name in [
                "zeng_rt_stat_sum", "zeng_rt_stat_mean", "zeng_rt_stat_median",
                "zeng_rt_stat_mode", "zeng_rt_stat_variance", "zeng_rt_stat_stdev",
                "zeng_rt_stat_min", "zeng_rt_stat_max", "zeng_rt_stat_range",
            ] {
                m.insert(name, decl(name, &[ptr_ty], Some(types::F64))?);
            }
            m.insert("zeng_rt_stat_percentile", decl("zeng_rt_stat_percentile", &[ptr_ty, types::F64], Some(types::F64))?);
            for name in ["zeng_rt_calc_diff", "zeng_rt_calc_diff2", "zeng_rt_calc_root", "zeng_rt_calc_limit"] {
                m.insert(name, decl(name, &[ptr_ty, types::F64], Some(types::F64))?);
            }
            m.insert("zeng_rt_calc_integrate", decl("zeng_rt_calc_integrate", &[ptr_ty, types::F64, types::F64], Some(types::F64))?);
            m.insert("zeng_rt_sys_sleep", decl("zeng_rt_sys_sleep", &[types::F64], None)?);
            m.insert("zeng_rt_sys_env", decl("zeng_rt_sys_env", &[ptr_ty], Some(ptr_ty))?);
            m.insert("zeng_rt_sys_os", decl("zeng_rt_sys_os", &[], Some(ptr_ty))?);
            m.insert("zeng_rt_sys_cwd", decl("zeng_rt_sys_cwd", &[], Some(ptr_ty))?);
            m.insert("zeng_rt_fs_exists", decl("zeng_rt_fs_exists", &[ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_fs_delete", decl("zeng_rt_fs_delete", &[ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_fs_append_text", decl("zeng_rt_fs_append_text", &[ptr_ty, ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_fs_mkdir", decl("zeng_rt_fs_mkdir", &[ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_win_get_num", decl("zeng_rt_win_get_num", &[ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_win_set_num", decl("zeng_rt_win_set_num", &[ptr_ty, types::F64], None)?);
            m.insert("zeng_rt_win_get_text", decl("zeng_rt_win_get_text", &[ptr_ty], Some(ptr_ty))?);
            m.insert("zeng_rt_win_set_text", decl("zeng_rt_win_set_text", &[ptr_ty, ptr_ty], None)?);
            for name in ["zeng_rt_draw_clear", "zeng_rt_draw3d_clear"] {
                m.insert(name, decl(name, &[ptr_ty], None)?);
            }
            for name in ["zeng_rt_draw_rect", "zeng_rt_draw_rect_outline", "zeng_rt_draw_line", "zeng_rt_draw3d_sphere"] {
                m.insert(name, decl(name, &[types::F64, types::F64, types::F64, types::F64, ptr_ty], None)?);
            }
            m.insert("zeng_rt_draw_circle", decl("zeng_rt_draw_circle", &[types::F64, types::F64, types::F64, ptr_ty], None)?);
            m.insert("zeng_rt_draw_triangle", decl("zeng_rt_draw_triangle", &[types::F64, types::F64, types::F64, types::F64, types::F64, types::F64, ptr_ty], None)?);
            m.insert("zeng_rt_draw3d_grid", decl("zeng_rt_draw3d_grid", &[types::F64, types::F64, ptr_ty], None)?);
            for name in ["zeng_rt_draw3d_cube", "zeng_rt_draw3d_pyramid"] {
                m.insert(name, decl(name, &[types::F64, types::F64, types::F64, types::F64, types::F64, ptr_ty], None)?);
            }
            m.insert("zeng_rt_draw3d_line", decl("zeng_rt_draw3d_line", &[types::F64, types::F64, types::F64, types::F64, types::F64, types::F64, ptr_ty], None)?);
            m.insert("zeng_rt_camera_set", decl("zeng_rt_camera_set", &[types::F64, types::F64, types::F64, types::F64, types::F64], None)?);
            m.insert("zeng_rt_hit_rect", decl("zeng_rt_hit_rect", &[types::F64; 8], Some(types::F64))?);
            m.insert("zeng_rt_hit_circle", decl("zeng_rt_hit_circle", &[types::F64; 6], Some(types::F64))?);
            m.insert("zeng_rt_key_down", decl("zeng_rt_key_down", &[ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_mouse_x", decl("zeng_rt_mouse_x", &[], Some(types::F64))?);
            m.insert("zeng_rt_mouse_y", decl("zeng_rt_mouse_y", &[], Some(types::F64))?);
            // v0.9.0 Zscript conversions, JSON, req.*, res.*, store.*
            m.insert("zeng_rt_num_to_str", decl("zeng_rt_num_to_str", &[types::F64], Some(ptr_ty))?);
            m.insert("zeng_rt_str_to_num", decl("zeng_rt_str_to_num", &[ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_json_quote", decl("zeng_rt_json_quote", &[ptr_ty], Some(ptr_ty))?);
            m.insert("zeng_rt_http_set_cors", decl("zeng_rt_http_set_cors", &[types::F64], None)?);
            m.insert("zeng_rt_server_tls", decl("zeng_rt_server_tls", &[ptr_ty, ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_http_serve_tls", decl("zeng_rt_http_serve_tls", &[types::F64, ptr_ty, ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_stage_renderer", decl("zeng_rt_stage_renderer", &[ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_stage_gpu_active", decl("zeng_rt_stage_gpu_active", &[], Some(types::F64))?);
            m.insert("zeng_rt_stage_gpu_cmd_count", decl("zeng_rt_stage_gpu_cmd_count", &[], Some(types::F64))?);
            m.insert("zeng_rt_http_add_static", decl("zeng_rt_http_add_static", &[ptr_ty, ptr_ty], None)?);
            m.insert("zeng_rt_http_add_before", decl("zeng_rt_http_add_before", &[ptr_ty], None)?);
            for name in ["zeng_rt_req_method", "zeng_rt_req_path", "zeng_rt_req_body"] {
                m.insert(name, decl(name, &[], Some(ptr_ty))?);
            }
            for name in [
                "zeng_rt_req_param", "zeng_rt_req_query", "zeng_rt_req_header",
                "zeng_rt_req_cookie", "zeng_rt_req_json",
            ] {
                m.insert(name, decl(name, &[ptr_ty], Some(ptr_ty))?);
            }
            for name in ["zeng_rt_req_query_or", "zeng_rt_req_json_or"] {
                m.insert(name, decl(name, &[ptr_ty, ptr_ty], Some(ptr_ty))?);
            }
            m.insert("zeng_rt_res_status", decl("zeng_rt_res_status", &[types::F64], Some(types::F64))?);
            for name in ["zeng_rt_res_header", "zeng_rt_res_cookie"] {
                m.insert(name, decl(name, &[ptr_ty, ptr_ty], Some(types::F64))?);
            }
            for name in ["zeng_rt_res_ok", "zeng_rt_res_html", "zeng_rt_res_json", "zeng_rt_res_file", "zeng_rt_res_redirect"] {
                m.insert(name, decl(name, &[ptr_ty], Some(ptr_ty))?);
            }
            m.insert("zeng_rt_res_error", decl("zeng_rt_res_error", &[types::F64, ptr_ty], Some(ptr_ty))?);
            for name in ["zeng_rt_store_set", "zeng_rt_store_push"] {
                m.insert(name, decl(name, &[ptr_ty, ptr_ty], Some(types::F64))?);
            }
            for name in ["zeng_rt_store_get", "zeng_rt_store_all_json"] {
                m.insert(name, decl(name, &[ptr_ty], Some(ptr_ty))?);
            }
            m.insert("zeng_rt_store_get_or", decl("zeng_rt_store_get_or", &[ptr_ty, ptr_ty], Some(ptr_ty))?);
            m.insert("zeng_rt_store_remove_at", decl("zeng_rt_store_remove_at", &[ptr_ty, types::F64], Some(types::F64))?);
            for name in [
                "zeng_rt_store_has", "zeng_rt_store_del", "zeng_rt_store_inc", "zeng_rt_store_dec",
                "zeng_rt_store_count", "zeng_rt_store_clear", "zeng_rt_store_save", "zeng_rt_store_load",
            ] {
                m.insert(name, decl(name, &[ptr_ty], Some(types::F64))?);
            }
            // v0.10.0 JS-parity stdlib
            m.insert("zeng_rt_throw", decl("zeng_rt_throw", &[ptr_ty], None)?);
            m.insert("zeng_rt_has_err", decl("zeng_rt_has_err", &[], Some(types::I8))?);
            m.insert("zeng_rt_take_err", decl("zeng_rt_take_err", &[], Some(ptr_ty))?);
            m.insert("zeng_rt_clear_err", decl("zeng_rt_clear_err", &[], None)?);
            m.insert("zeng_rt_timer_spawn", decl("zeng_rt_timer_spawn", &[types::F64, types::F64, ptr_ty], None)?);
            m.insert("zeng_rt_req_form", decl("zeng_rt_req_form", &[ptr_ty], Some(ptr_ty))?);
            for name in ["zeng_rt_math_cbrt", "zeng_rt_math_sinh", "zeng_rt_math_cosh", "zeng_rt_math_tanh", "zeng_rt_math_trunc"] {
                m.insert(name, decl(name, &[types::F64], Some(types::F64))?);
            }
            m.insert("zeng_rt_math_hypot", decl("zeng_rt_math_hypot", &[types::F64, types::F64], Some(types::F64))?);
            m.insert("zeng_rt_str_slice", decl("zeng_rt_str_slice", &[ptr_ty, types::F64, types::F64], Some(ptr_ty))?);
            for name in ["zeng_rt_str_index_of", "zeng_rt_str_last_index_of"] {
                m.insert(name, decl(name, &[ptr_ty, ptr_ty], Some(types::F64))?);
            }
            for name in ["zeng_rt_str_repeat", "zeng_rt_str_char_at"] {
                m.insert(name, decl(name, &[ptr_ty, types::F64], Some(ptr_ty))?);
            }
            for name in ["zeng_rt_str_pad_start", "zeng_rt_str_pad_end"] {
                m.insert(name, decl(name, &[ptr_ty, types::F64, ptr_ty], Some(ptr_ty))?);
            }
            m.insert("zeng_rt_str_replace_all", decl("zeng_rt_str_replace_all", &[ptr_ty, ptr_ty, ptr_ty], Some(ptr_ty))?);
            m.insert("zeng_rt_str_split", decl("zeng_rt_str_split", &[ptr_ty, ptr_ty], Some(ptr_ty))?);
            for name in ["zeng_rt_list_sort", "zeng_rt_list_reverse", "zeng_rt_list_shift", "zeng_rt_list_first", "zeng_rt_list_last"] {
                m.insert(name, decl(name, &[ptr_ty], Some(types::F64))?);
            }
            for name in ["zeng_rt_list_index_of", "zeng_rt_list_unshift", "zeng_rt_list_reserve"] {
                m.insert(name, decl(name, &[ptr_ty, types::F64], Some(types::F64))?);
            }
            m.insert("zeng_rt_list_slice", decl("zeng_rt_list_slice", &[ptr_ty, types::F64, types::F64], Some(ptr_ty))?);
            m.insert("zeng_rt_list_join", decl("zeng_rt_list_join", &[ptr_ty, ptr_ty], Some(ptr_ty))?);
            for name in ["zeng_rt_list_map", "zeng_rt_list_filter"] {
                m.insert(name, decl(name, &[ptr_ty, ptr_ty], Some(ptr_ty))?);
            }
            m.insert("zeng_rt_list_reduce", decl("zeng_rt_list_reduce", &[ptr_ty, ptr_ty, types::F64], Some(types::F64))?);
            for name in ["zeng_rt_list_find", "zeng_rt_list_some", "zeng_rt_list_every"] {
                m.insert(name, decl(name, &[ptr_ty, ptr_ty], Some(types::F64))?);
            }
            m.insert("zeng_rt_slist_new", decl("zeng_rt_slist_new", &[], Some(ptr_ty))?);
            m.insert("zeng_rt_slist_add", decl("zeng_rt_slist_add", &[ptr_ty, ptr_ty], None)?);
            m.insert("zeng_rt_slist_pop", decl("zeng_rt_slist_pop", &[ptr_ty], Some(ptr_ty))?);
            for name in ["zeng_rt_slist_len", "zeng_rt_slist_reverse", "zeng_rt_slist_sort"] {
                m.insert(name, decl(name, &[ptr_ty], Some(types::F64))?);
            }
            m.insert("zeng_rt_slist_get", decl("zeng_rt_slist_get", &[ptr_ty, types::F64], Some(ptr_ty))?);
            m.insert("zeng_rt_slist_set", decl("zeng_rt_slist_set", &[ptr_ty, types::F64, ptr_ty], None)?);
            for name in ["zeng_rt_slist_contains", "zeng_rt_slist_index_of"] {
                m.insert(name, decl(name, &[ptr_ty, ptr_ty], Some(types::F64))?);
            }
            m.insert("zeng_rt_slist_join", decl("zeng_rt_slist_join", &[ptr_ty, ptr_ty], Some(ptr_ty))?);
            for name in ["zeng_rt_slist_clear", "zeng_rt_slist_free", "zeng_rt_map_clear"] {
                m.insert(name, decl(name, &[ptr_ty], None)?);
            }
            for name in ["zeng_rt_regex_test", "zeng_rt_regex_count"] {
                m.insert(name, decl(name, &[ptr_ty, ptr_ty], Some(types::F64))?);
            }
            m.insert("zeng_rt_regex_find", decl("zeng_rt_regex_find", &[ptr_ty, ptr_ty], Some(ptr_ty))?);
            m.insert("zeng_rt_regex_replace", decl("zeng_rt_regex_replace", &[ptr_ty, ptr_ty, ptr_ty], Some(ptr_ty))?);
            for name in ["zeng_rt_crypto_uuid", "zeng_rt_time_iso"] {
                m.insert(name, decl(name, &[], Some(ptr_ty))?);
            }
            for name in ["zeng_rt_crypto_sha256", "zeng_rt_crypto_b64_enc", "zeng_rt_crypto_b64_dec", "zeng_rt_auth_hash_pw", "zeng_rt_json_pretty", "zeng_rt_time_format", "zeng_rt_url_encode", "zeng_rt_url_decode", "zeng_rt_path_ext", "zeng_rt_path_name", "zeng_rt_path_dir"] {
                m.insert(name, decl(name, &[ptr_ty], Some(ptr_ty))?);
            }
            for name in ["zeng_rt_crypto_hmac", "zeng_rt_auth_sign", "zeng_rt_auth_verify", "zeng_rt_json_get", "zeng_rt_path_join"] {
                m.insert(name, decl(name, &[ptr_ty, ptr_ty], Some(ptr_ty))?);
            }
            m.insert("zeng_rt_crypto_token", decl("zeng_rt_crypto_token", &[types::F64], Some(ptr_ty))?);
            for name in ["zeng_rt_auth_verify_pw", "zeng_rt_json_has"] {
                m.insert(name, decl(name, &[ptr_ty, ptr_ty], Some(types::F64))?);
            }
            m.insert("zeng_rt_json_valid", decl("zeng_rt_json_valid", &[ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_http_client_req", decl("zeng_rt_http_client_req", &[ptr_ty, ptr_ty, ptr_ty], Some(ptr_ty))?);
            for name in ["zeng_rt_time_ms", "zeng_rt_time_year", "zeng_rt_time_month", "zeng_rt_time_day", "zeng_rt_time_hour", "zeng_rt_time_minute", "zeng_rt_time_second"] {
                m.insert(name, decl(name, &[], Some(types::F64))?);
            }
            for name in ["zeng_rt_log_info", "zeng_rt_log_warn", "zeng_rt_log_error"] {
                m.insert(name, decl(name, &[ptr_ty], Some(types::F64))?);
            }
            m.insert("zeng_rt_mouse_down", decl("zeng_rt_mouse_down", &[], Some(types::F64))?);
            // v0.11.0 app.windows stdlib, GUI, 2D & 3D engine
            for name in ["zeng_rt_math_norm_pdf", "zeng_rt_math_norm_cdf"] {
                m.insert(name, decl(name, &[types::F64, types::F64, types::F64], Some(types::F64))?);
            }
            for name in ["zeng_rt_stat_cov", "zeng_rt_stat_corr", "zeng_rt_stat_linreg_slope", "zeng_rt_stat_linreg_intercept"] {
                m.insert(name, decl(name, &[ptr_ty, ptr_ty], Some(types::F64))?);
            }
            m.insert("zeng_rt_stat_zscore", decl("zeng_rt_stat_zscore", &[ptr_ty, types::F64], Some(types::F64))?);
            m.insert("zeng_rt_stat_rms", decl("zeng_rt_stat_rms", &[ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_calc_simpson", decl("zeng_rt_calc_simpson", &[ptr_ty, types::F64, types::F64, types::F64], Some(types::F64))?);
            m.insert("zeng_rt_calc_bisect", decl("zeng_rt_calc_bisect", &[ptr_ty, types::F64, types::F64], Some(types::F64))?);
            for name in ["zeng_rt_vec_len2", "zeng_rt_vec_angle2"] {
                m.insert(name, decl(name, &[types::F64, types::F64], Some(types::F64))?);
            }
            m.insert("zeng_rt_vec_len3", decl("zeng_rt_vec_len3", &[types::F64; 3], Some(types::F64))?);
            for name in ["zeng_rt_vec_dot2", "zeng_rt_vec_dist2"] {
                m.insert(name, decl(name, &[types::F64; 4], Some(types::F64))?);
            }
            for name in ["zeng_rt_vec_dot3", "zeng_rt_vec_dist3"] {
                m.insert(name, decl(name, &[types::F64; 6], Some(types::F64))?);
            }
            m.insert("zeng_rt_sys_exec", decl("zeng_rt_sys_exec", &[ptr_ty], Some(ptr_ty))?);
            m.insert("zeng_rt_sys_argc", decl("zeng_rt_sys_argc", &[], Some(types::F64))?);
            m.insert("zeng_rt_sys_arg", decl("zeng_rt_sys_arg", &[types::F64], Some(ptr_ty))?);
            m.insert("zeng_rt_sys_exec_code", decl("zeng_rt_sys_exec_code", &[ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_ffi_open", decl("zeng_rt_ffi_open", &[ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_ffi_close", decl("zeng_rt_ffi_close", &[types::F64], Some(types::F64))?);
            m.insert("zeng_rt_ffi_sym", decl("zeng_rt_ffi_sym", &[types::F64, ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_ffi_alloc", decl("zeng_rt_ffi_alloc", &[types::F64], Some(types::F64))?);
            m.insert("zeng_rt_ffi_free", decl("zeng_rt_ffi_free", &[types::F64], Some(types::F64))?);
            m.insert("zeng_rt_ffi_read_text", decl("zeng_rt_ffi_read_text", &[types::F64], Some(ptr_ty))?);
            m.insert("zeng_rt_ffi_write_text", decl("zeng_rt_ffi_write_text", &[types::F64, ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_ffi_call_num", decl("zeng_rt_ffi_call_num", &[types::F64, ptr_ty, types::F64, types::F64, types::F64, types::F64, ptr_ty, ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_ffi_call_text", decl("zeng_rt_ffi_call_text", &[types::F64, ptr_ty, types::F64, types::F64, ptr_ty, ptr_ty], Some(ptr_ty))?);
            m.insert("zeng_rt_fs_list_dir", decl("zeng_rt_fs_list_dir", &[ptr_ty], Some(ptr_ty))?);
            // M2 runtime symbols
            m.insert("zeng_rt_struct_get_ptr", decl("zeng_rt_struct_get_ptr", &[ptr_ty, types::I64], Some(ptr_ty))?);
            m.insert("zeng_rt_struct_set_ptr", decl("zeng_rt_struct_set_ptr", &[ptr_ty, types::I64, ptr_ty], None)?);
            m.insert("zeng_rt_plist_new", decl("zeng_rt_plist_new", &[], Some(ptr_ty))?);
            m.insert("zeng_rt_plist_add", decl("zeng_rt_plist_add", &[ptr_ty, ptr_ty], None)?);
            m.insert("zeng_rt_plist_get", decl("zeng_rt_plist_get", &[ptr_ty, types::F64], Some(ptr_ty))?);
            m.insert("zeng_rt_plist_set", decl("zeng_rt_plist_set", &[ptr_ty, types::F64, ptr_ty], None)?);
            m.insert("zeng_rt_plist_pop", decl("zeng_rt_plist_pop", &[ptr_ty], Some(ptr_ty))?);
            m.insert("zeng_rt_plist_len", decl("zeng_rt_plist_len", &[ptr_ty], Some(types::F64))?);
            for name in ["zeng_rt_plist_clear", "zeng_rt_plist_free"] {
                m.insert(name, decl(name, &[ptr_ty], None)?);
            }
            m.insert("zeng_rt_pmap_new", decl("zeng_rt_pmap_new", &[], Some(ptr_ty))?);
            m.insert("zeng_rt_pmap_set", decl("zeng_rt_pmap_set", &[ptr_ty, ptr_ty, ptr_ty], None)?);
            m.insert("zeng_rt_pmap_get", decl("zeng_rt_pmap_get", &[ptr_ty, ptr_ty], Some(ptr_ty))?);
            m.insert("zeng_rt_pmap_has", decl("zeng_rt_pmap_has", &[ptr_ty, ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_pmap_remove", decl("zeng_rt_pmap_remove", &[ptr_ty, ptr_ty], None)?);
            m.insert("zeng_rt_pmap_len", decl("zeng_rt_pmap_len", &[ptr_ty], Some(types::F64))?);
            for name in ["zeng_rt_pmap_clear", "zeng_rt_pmap_free"] {
                m.insert(name, decl(name, &[ptr_ty], None)?);
            }
            m.insert("zeng_rt_pmap_keys", decl("zeng_rt_pmap_keys", &[ptr_ty], Some(ptr_ty))?);
            m.insert("zeng_rt_map_keys", decl("zeng_rt_map_keys", &[ptr_ty], Some(ptr_ty))?);
            m.insert("zeng_rt_enum_new", decl("zeng_rt_enum_new", &[types::I64, types::I64], Some(ptr_ty))?);
            m.insert("zeng_rt_enum_tag", decl("zeng_rt_enum_tag", &[ptr_ty], Some(types::I64))?);
            m.insert("zeng_rt_enum_set_f64", decl("zeng_rt_enum_set_f64", &[ptr_ty, types::I64, types::F64], None)?);
            m.insert("zeng_rt_enum_get_f64", decl("zeng_rt_enum_get_f64", &[ptr_ty, types::I64], Some(types::F64))?);
            m.insert("zeng_rt_enum_set_ptr", decl("zeng_rt_enum_set_ptr", &[ptr_ty, types::I64, ptr_ty], None)?);
            m.insert("zeng_rt_enum_get_ptr", decl("zeng_rt_enum_get_ptr", &[ptr_ty, types::I64], Some(ptr_ty))?);
            m.insert("zeng_rt_enum_free", decl("zeng_rt_enum_free", &[ptr_ty], None)?);
            m.insert("zeng_rt_closure_new", decl("zeng_rt_closure_new", &[ptr_ty, types::I64], Some(ptr_ty))?);
            m.insert("zeng_rt_closure_fn", decl("zeng_rt_closure_fn", &[ptr_ty], Some(ptr_ty))?);
            m.insert("zeng_rt_closure_env_set_f64", decl("zeng_rt_closure_env_set_f64", &[ptr_ty, types::I64, types::F64], None)?);
            m.insert("zeng_rt_closure_env_get_f64", decl("zeng_rt_closure_env_get_f64", &[ptr_ty, types::I64], Some(types::F64))?);
            m.insert("zeng_rt_closure_env_set_ptr", decl("zeng_rt_closure_env_set_ptr", &[ptr_ty, types::I64, ptr_ty], None)?);
            m.insert("zeng_rt_closure_env_get_ptr", decl("zeng_rt_closure_env_get_ptr", &[ptr_ty, types::I64], Some(ptr_ty))?);
            m.insert("zeng_rt_closure_free", decl("zeng_rt_closure_free", &[ptr_ty], None)?);
            for name in ["zeng_rt_list_map_cl", "zeng_rt_list_filter_cl"] {
                m.insert(name, decl(name, &[ptr_ty, ptr_ty], Some(ptr_ty))?);
            }
            m.insert("zeng_rt_list_reduce_cl", decl("zeng_rt_list_reduce_cl", &[ptr_ty, ptr_ty, types::F64], Some(types::F64))?);
            for name in ["zeng_rt_list_find_cl", "zeng_rt_list_some_cl", "zeng_rt_list_every_cl"] {
                m.insert(name, decl(name, &[ptr_ty, ptr_ty], Some(types::F64))?);
            }
            m.insert("zeng_rt_null_f64", decl("zeng_rt_null_f64", &[], Some(types::F64))?);
            m.insert("zeng_rt_is_null_f64", decl("zeng_rt_is_null_f64", &[types::F64], Some(types::I8))?);
            // M3 ARC & Stack Trace runtime symbols
            for name in ["zeng_rt_arc_retain", "zeng_rt_arc_release", "zeng_rt_weak_free", "zeng_rt_runtime_error_h"] {
                m.insert(name, decl(name, &[ptr_ty], None)?);
            }
            for name in ["zeng_rt_weak_new", "zeng_rt_weak_upgrade"] {
                m.insert(name, decl(name, &[ptr_ty], Some(ptr_ty))?);
            }
            for name in ["zeng_rt_arc_strong_count", "zeng_rt_arc_weak_count"] {
                m.insert(name, decl(name, &[ptr_ty], Some(types::F64))?);
            }
            m.insert("zeng_rt_arc_live_count", decl("zeng_rt_arc_live_count", &[], Some(types::F64))?);
            m.insert("zeng_rt_trace_push", decl("zeng_rt_trace_push", &[ptr_ty, ptr_ty, ptr_ty, ptr_ty, types::I64, types::I64], None)?);
            m.insert("zeng_rt_trace_set_loc", decl("zeng_rt_trace_set_loc", &[types::I64, types::I64], None)?);
            m.insert("zeng_rt_trace_pop", decl("zeng_rt_trace_pop", &[], None)?);
            m.insert("zeng_rt_trace_clear", decl("zeng_rt_trace_clear", &[], None)?);
            m.insert("zeng_rt_trace_format", decl("zeng_rt_trace_format", &[], Some(ptr_ty))?);
            m.insert("zeng_rt_runtime_error", decl("zeng_rt_runtime_error", &[ptr_ty, ptr_ty], None)?);
            for name in ["zeng_rt_checked_div", "zeng_rt_checked_mod"] {
                m.insert(name, decl(name, &[types::F64, types::F64], Some(types::F64))?);
            }
            m.insert("zeng_rt_check_non_null", decl("zeng_rt_check_non_null", &[ptr_ty, ptr_ty, ptr_ty], Some(ptr_ty))?);
            m.insert("zeng_rt_check_uncaught_at_exit", decl("zeng_rt_check_uncaught_at_exit", &[], Some(types::I32))?);
            // M5 Concurrency & Production Stdlib symbols
            for name in ["zeng_rt_task_spawn_f64", "zeng_rt_task_spawn_ptr", "zeng_rt_task_await_ptr", "zeng_rt_chan_recv_ptr", "zeng_rt_chan_try_recv_ptr", "zeng_rt_mutex_new_ptr", "zeng_rt_mutex_get_ptr", "zeng_rt_ws_connect", "zeng_rt_ws_recv", "zeng_rt_db_open", "zeng_rt_bytes_from_text", "zeng_rt_bytes_to_text", "zeng_rt_bytes_to_hex", "zeng_rt_bytes_from_hex", "zeng_rt_bytes_read_file", "zeng_rt_csv_parse_json", "zeng_rt_csv_read_file_json", "zeng_rt_toml_to_json", "zeng_rt_zip_list", "zeng_rt_process_run", "zeng_rt_fs_open_read", "zeng_rt_fs_open_write"] {
                m.insert(name, decl(name, &[ptr_ty], Some(ptr_ty))?);
            }
            for name in ["zeng_rt_task_await_f64", "zeng_rt_chan_recv_f64", "zeng_rt_chan_try_recv_f64", "zeng_rt_mutex_get_f64", "zeng_rt_bytes_len", "zeng_rt_csv_row_count"] {
                m.insert(name, decl(name, &[ptr_ty], Some(types::F64))?);
            }
            for name in ["zeng_rt_chan_new", "zeng_rt_bytes_new"] {
                m.insert(name, decl(name, &[], Some(ptr_ty))?);
            }
            for name in ["zeng_rt_http_last_status", "zeng_rt_process_pid"] {
                m.insert(name, decl(name, &[], Some(types::F64))?);
            }
            for name in ["zeng_rt_ws_start_echo_server"] {
                m.insert(name, decl(name, &[types::F64], Some(types::F64))?);
            }
            m.insert("zeng_rt_process_exit", decl("zeng_rt_process_exit", &[types::F64], None)?);
            m.insert("zeng_rt_mutex_new_f64", decl("zeng_rt_mutex_new_f64", &[types::F64], Some(ptr_ty))?);
            for name in ["zeng_rt_chan_close", "zeng_rt_chan_free", "zeng_rt_mutex_free", "zeng_rt_ws_close", "zeng_rt_db_close", "zeng_rt_bytes_free", "zeng_rt_fs_close"] {
                m.insert(name, decl(name, &[ptr_ty], None)?);
            }
            for name in ["zeng_rt_chan_send_f64", "zeng_rt_mutex_set_f64", "zeng_rt_bytes_push"] {
                m.insert(name, decl(name, &[ptr_ty, types::F64], None)?);
            }
            for name in ["zeng_rt_chan_send_ptr", "zeng_rt_mutex_set_ptr"] {
                m.insert(name, decl(name, &[ptr_ty, ptr_ty], None)?);
            }
            m.insert("zeng_rt_mutex_update_f64", decl("zeng_rt_mutex_update_f64", &[ptr_ty, ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_http_request", decl("zeng_rt_http_request", &[ptr_ty, ptr_ty, ptr_ty, ptr_ty], Some(ptr_ty))?);
            for name in ["zeng_rt_ws_send", "zeng_rt_db_exec", "zeng_rt_db_query_num", "zeng_rt_bytes_write_file", "zeng_rt_fs_write_chunk"] {
                m.insert(name, decl(name, &[ptr_ty, ptr_ty], Some(types::F64))?);
            }
            for name in ["zeng_rt_db_begin", "zeng_rt_db_commit", "zeng_rt_db_rollback"] {
                m.insert(name, decl(name, &[ptr_ty], Some(types::F64))?);
            }
            m.insert("zeng_rt_db_exec_params", decl("zeng_rt_db_exec_params", &[ptr_ty, ptr_ty, ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_db_query_params_json", decl("zeng_rt_db_query_params_json", &[ptr_ty, ptr_ty, ptr_ty], Some(ptr_ty))?);
            for name in ["zeng_rt_db_query_json", "zeng_rt_db_query_scalar", "zeng_rt_bytes_concat", "zeng_rt_toml_get", "zeng_rt_zip_read_text"] {
                m.insert(name, decl(name, &[ptr_ty, ptr_ty], Some(ptr_ty))?);
            }
            m.insert("zeng_rt_bytes_get", decl("zeng_rt_bytes_get", &[ptr_ty, types::F64], Some(types::F64))?);
            m.insert("zeng_rt_bytes_set", decl("zeng_rt_bytes_set", &[ptr_ty, types::F64, types::F64], None)?);
            m.insert("zeng_rt_bytes_slice", decl("zeng_rt_bytes_slice", &[ptr_ty, types::F64, types::F64], Some(ptr_ty))?);
            m.insert("zeng_rt_fs_read_chunk", decl("zeng_rt_fs_read_chunk", &[ptr_ty, types::F64], Some(ptr_ty))?);
            m.insert("zeng_rt_zip_create", decl("zeng_rt_zip_create", &[ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_zip_add_text", decl("zeng_rt_zip_add_text", &[ptr_ty, ptr_ty, ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_win_set_bool", decl("zeng_rt_win_set_bool", &[ptr_ty, types::F64], None)?);
            m.insert("zeng_rt_win_get_bool", decl("zeng_rt_win_get_bool", &[ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_win_list_push", decl("zeng_rt_win_list_push", &[ptr_ty, types::F64], None)?);
            m.insert("zeng_rt_win_list_clear", decl("zeng_rt_win_list_clear", &[ptr_ty], None)?);
            m.insert("zeng_rt_win_list_len", decl("zeng_rt_win_list_len", &[ptr_ty], Some(types::F64))?);
            // M6: ext window pro (str_lists, dialog, clipboard) & ext game assets
            m.insert("zeng_rt_win_set_slist", decl("zeng_rt_win_set_slist", &[ptr_ty, ptr_ty], None)?);
            m.insert("zeng_rt_win_slist_push", decl("zeng_rt_win_slist_push", &[ptr_ty, ptr_ty], None)?);
            m.insert("zeng_rt_win_slist_clear", decl("zeng_rt_win_slist_clear", &[ptr_ty], None)?);
            m.insert("zeng_rt_win_slist_len", decl("zeng_rt_win_slist_len", &[ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_dialog_open_file", decl("zeng_rt_dialog_open_file", &[ptr_ty, ptr_ty], Some(ptr_ty))?);
            m.insert("zeng_rt_dialog_save_file", decl("zeng_rt_dialog_save_file", &[ptr_ty, ptr_ty], Some(ptr_ty))?);
            m.insert("zeng_rt_dialog_message", decl("zeng_rt_dialog_message", &[ptr_ty, ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_clipboard_get", decl("zeng_rt_clipboard_get", &[], Some(ptr_ty))?);
            m.insert("zeng_rt_clipboard_set", decl("zeng_rt_clipboard_set", &[ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_texture_load", decl("zeng_rt_texture_load", &[ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_texture_create_checker", decl("zeng_rt_texture_create_checker", &[types::F64, types::F64, ptr_ty, ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_texture_width", decl("zeng_rt_texture_width", &[types::F64], Some(types::F64))?);
            m.insert("zeng_rt_texture_height", decl("zeng_rt_texture_height", &[types::F64], Some(types::F64))?);
            m.insert("zeng_rt_draw_sprite", decl("zeng_rt_draw_sprite", &[types::F64; 5], None)?);
            m.insert("zeng_rt_draw_sprite_region", decl("zeng_rt_draw_sprite_region", &[types::F64; 9], None)?);
            m.insert("zeng_rt_audio_play", decl("zeng_rt_audio_play", &[ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_audio_play_bgm", decl("zeng_rt_audio_play_bgm", &[ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_audio_stop", decl("zeng_rt_audio_stop", &[], Some(types::F64))?);
            m.insert("zeng_rt_audio_tone", decl("zeng_rt_audio_tone", &[types::F64, types::F64], Some(types::F64))?);
            m.insert("zeng_rt_model_load", decl("zeng_rt_model_load", &[ptr_ty], Some(types::F64))?);
            m.insert("zeng_rt_model_vertex_count", decl("zeng_rt_model_vertex_count", &[types::F64], Some(types::F64))?);
            m.insert("zeng_rt_model_triangle_count", decl("zeng_rt_model_triangle_count", &[types::F64], Some(types::F64))?);
            m.insert("zeng_rt_draw_shadow_enable", decl("zeng_rt_draw_shadow_enable", &[types::F64], None)?);
            m.insert("zeng_rt_draw_shadow_plane", decl("zeng_rt_draw_shadow_plane", &[types::F64], None)?);
            m.insert("zeng_rt_stage_culled_count", decl("zeng_rt_stage_culled_count", &[], Some(types::F64))?);
            m.insert("zeng_rt_stage_drawn_triangles", decl("zeng_rt_stage_drawn_triangles", &[], Some(types::F64))?);
            m.insert("zeng_rt_draw_model", decl("zeng_rt_draw_model", &[types::F64, types::F64, types::F64, types::F64, types::F64, types::F64, types::F64, types::F64, ptr_ty], None)?);
            m.insert("zeng_rt_draw_model_textured", decl("zeng_rt_draw_model_textured", &[types::F64; 9], None)?);
            m.insert("zeng_rt_draw_box_textured", decl("zeng_rt_draw_box_textured", &[types::F64; 10], None)?);
            m.insert("zeng_rt_draw_text", decl("zeng_rt_draw_text", &[types::F64, types::F64, ptr_ty, types::F64, ptr_ty], None)?);
            m.insert("zeng_rt_draw_circle_outline", decl("zeng_rt_draw_circle_outline", &[types::F64, types::F64, types::F64, ptr_ty], None)?);
            m.insert("zeng_rt_draw_round_rect", decl("zeng_rt_draw_round_rect", &[types::F64, types::F64, types::F64, types::F64, types::F64, ptr_ty], None)?);
            m.insert("zeng_rt_draw_ellipse", decl("zeng_rt_draw_ellipse", &[types::F64, types::F64, types::F64, types::F64, ptr_ty], None)?);
            m.insert("zeng_rt_draw_pixel", decl("zeng_rt_draw_pixel", &[types::F64, types::F64, ptr_ty], None)?);
            for name in ["zeng_rt_key_pressed", "zeng_rt_key_released"] {
                m.insert(name, decl(name, &[ptr_ty], Some(types::F64))?);
            }
            for name in ["zeng_rt_mouse_clicked", "zeng_rt_mouse_right_down", "zeng_rt_stage_width", "zeng_rt_stage_height", "zeng_rt_stage_fps", "zeng_rt_stage_time"] {
                m.insert(name, decl(name, &[], Some(types::F64))?);
            }
            m.insert("zeng_rt_hit_point_rect", decl("zeng_rt_hit_point_rect", &[types::F64; 6], Some(types::F64))?);
            m.insert("zeng_rt_hit_point_circle", decl("zeng_rt_hit_point_circle", &[types::F64; 5], Some(types::F64))?);
            m.insert("zeng_rt_hit3d_box", decl("zeng_rt_hit3d_box", &[types::F64; 12], Some(types::F64))?);
            m.insert("zeng_rt_hit3d_sphere", decl("zeng_rt_hit3d_sphere", &[types::F64; 8], Some(types::F64))?);
            m.insert("zeng_rt_draw3d_box", decl("zeng_rt_draw3d_box", &[types::F64, types::F64, types::F64, types::F64, types::F64, types::F64, types::F64, types::F64, types::F64, ptr_ty], None)?);
            for name in ["zeng_rt_draw3d_cylinder", "zeng_rt_draw3d_cone", "zeng_rt_draw3d_plane"] {
                m.insert(name, decl(name, &[types::F64, types::F64, types::F64, types::F64, types::F64, ptr_ty], None)?);
            }
            m.insert("zeng_rt_camera_look_at", decl("zeng_rt_camera_look_at", &[types::F64; 6], None)?);
            m.insert("zeng_rt_camera_fov", decl("zeng_rt_camera_fov", &[types::F64], None)?);
            m.insert("zeng_rt_light_set", decl("zeng_rt_light_set", &[types::F64; 4], None)?);
            // v0.12.0 2D <-> 3D fusion bridge
            for name in ["zeng_rt_camera_project_x", "zeng_rt_camera_project_y", "zeng_rt_camera_project_visible"] {
                m.insert(name, decl(name, &[types::F64; 3], Some(types::F64))?);
            }
            m.insert("zeng_rt_draw_billboard", decl("zeng_rt_draw_billboard", &[types::F64, types::F64, types::F64, types::F64, ptr_ty], None)?);
            m.insert("zeng_rt_draw_label3d", decl("zeng_rt_draw_label3d", &[types::F64, types::F64, types::F64, ptr_ty, types::F64, ptr_ty], None)?);
            // M1 unified AOT/JIT window & game entrypoints
            m.insert("zeng_rt_win_reset", decl("zeng_rt_win_reset", &[], None)?);
            m.insert("zeng_rt_win_clear_cbs", decl("zeng_rt_win_clear_cbs", &[], None)?);
            m.insert("zeng_rt_win_register_cb", decl("zeng_rt_win_register_cb", &[types::I64, ptr_ty], None)?);
            m.insert("zeng_rt_win_launch_spec", decl("zeng_rt_win_launch_spec", &[ptr_ty, ptr_ty], Some(types::I32))?);
            m.insert("zeng_rt_game_run", decl("zeng_rt_game_run", &[ptr_ty, types::F64, types::F64, ptr_ty, ptr_ty, ptr_ty], Some(types::I32))?);
            m
        },
    })
}

fn import_local_refs<M: Module>(
    module: &mut M,
    func: &mut cranelift_codegen::ir::Function,
    rt: &RuntimeFuncs,
    user_fn_ids: &HashMap<String, FuncId>,
) -> LocalRefs {
    let mut user_funcs = HashMap::new();
    for (name, &fid) in user_fn_ids {
        user_funcs.insert(name.clone(), module.declare_func_in_func(fid, func));
    }
    LocalRefs {
        print_str: module.declare_func_in_func(rt.print_str, func),
        print_num: module.declare_func_in_func(rt.print_num, func),
        println: module.declare_func_in_func(rt.println, func),
        random_range: module.declare_func_in_func(rt.random_range, func),
        input_num: module.declare_func_in_func(rt.input_num, func),
        list_new: module.declare_func_in_func(rt.list_new, func),
        list_add: module.declare_func_in_func(rt.list_add, func),
        list_len: module.declare_func_in_func(rt.list_len, func),
        list_free: module.declare_func_in_func(rt.list_free, func),
        list_get: module.declare_func_in_func(rt.list_get, func),
        list_set: module.declare_func_in_func(rt.list_set, func),
        str_from_utf8: module.declare_func_in_func(rt.str_from_utf8, func),
        print_str_handle: module.declare_func_in_func(rt.print_str_handle, func),
        str_free: module.declare_func_in_func(rt.str_free, func),
        str_concat: module.declare_func_in_func(rt.str_concat, func),
        str_eq: module.declare_func_in_func(rt.str_eq, func),
        str_len: module.declare_func_in_func(rt.str_len, func),
        str_upper: module.declare_func_in_func(rt.str_upper, func),
        str_lower: module.declare_func_in_func(rt.str_lower, func),
        str_contains: module.declare_func_in_func(rt.str_contains, func),
        http_clear: module.declare_func_in_func(rt.http_clear, func),
        http_register: module.declare_func_in_func(rt.http_register, func),
        http_serve: module.declare_func_in_func(rt.http_serve, func),
        fmod: module.declare_func_in_func(rt.fmod, func),
        math_sqrt: module.declare_func_in_func(rt.math_sqrt, func),
        math_abs: module.declare_func_in_func(rt.math_abs, func),
        math_floor: module.declare_func_in_func(rt.math_floor, func),
        math_ceil: module.declare_func_in_func(rt.math_ceil, func),
        math_pow: module.declare_func_in_func(rt.math_pow, func),
        math_max: module.declare_func_in_func(rt.math_max, func),
        math_min: module.declare_func_in_func(rt.math_min, func),
        fs_write_text: module.declare_func_in_func(rt.fs_write_text, func),
        fs_read_text: module.declare_func_in_func(rt.fs_read_text, func),
        time_now: module.declare_func_in_func(rt.time_now, func),
        struct_new: module.declare_func_in_func(rt.struct_new, func),
        struct_get: module.declare_func_in_func(rt.struct_get, func),
        struct_set: module.declare_func_in_func(rt.struct_set, func),
        struct_free: module.declare_func_in_func(rt.struct_free, func),
        map_new: module.declare_func_in_func(rt.map_new, func),
        map_set: module.declare_func_in_func(rt.map_set, func),
        map_get: module.declare_func_in_func(rt.map_get, func),
        map_has: module.declare_func_in_func(rt.map_has, func),
        map_remove: module.declare_func_in_func(rt.map_remove, func),
        map_len: module.declare_func_in_func(rt.map_len, func),
        map_free: module.declare_func_in_func(rt.map_free, func),
        list_pop: module.declare_func_in_func(rt.list_pop, func),
        list_contains: module.declare_func_in_func(rt.list_contains, func),
        list_clear: module.declare_func_in_func(rt.list_clear, func),
        str_trim: module.declare_func_in_func(rt.str_trim, func),
        str_replace: module.declare_func_in_func(rt.str_replace, func),
        str_starts_with: module.declare_func_in_func(rt.str_starts_with, func),
        str_ends_with: module.declare_func_in_func(rt.str_ends_with, func),
        ext: rt
            .ext
            .iter()
            .map(|(&k, &fid)| (k, module.declare_func_in_func(fid, func)))
            .collect(),
        shared_vars: HashSet::new(),
        shared_text_vars: HashSet::new(),
        shared_lists: HashSet::new(),
        shared_str_lists: HashSet::new(),
        user_funcs,
        user_fn_meta: HashMap::new(),
        struct_methods: HashMap::new(),
        struct_method_meta: HashMap::new(),
        closure_fns: HashMap::new(),
        closure_meta: HashMap::new(),
        tramp_fns: HashMap::new(),
        enum_defs: HashMap::new(),
        source_file: "<main>.bag".to_string(),
    }
}

fn convert_win_widget(w: &crate::ast::WindowWidget) -> crate::ext_window::WinWidget {
    use crate::ast::WindowWidget as AW;
    use crate::ext_window::{WinProgress, WinWidget as WW};
    match w {
        AW::Theme(s) => WW::Theme(s.clone()),
        AW::Heading(s) => WW::Heading(s.clone()),
        AW::Label(s) => WW::Label(s.clone()),
        AW::Badge(s) => WW::Badge(s.clone()),
        AW::Code(s) => WW::Code(s.clone()),
        AW::Spacer(h) => WW::Spacer(*h),
        AW::Input { placeholder, bind } => WW::Input { placeholder: placeholder.clone(), bind: bind.clone() },
        AW::Textarea { placeholder, bind } => WW::Textarea { placeholder: placeholder.clone(), bind: bind.clone() },
        AW::Checkbox { label, bind } => WW::Checkbox { label: label.clone(), bind: bind.clone() },
        AW::Select { label, options, bind } => WW::Select { label: label.clone(), options: options.clone(), bind: bind.clone() },
        AW::Radio { label, value, bind } => WW::Radio { label: label.clone(), value: value.clone(), bind: bind.clone() },
        AW::Slider { label, min, max, bind } => WW::Slider { label: label.clone(), min: *min, max: *max, bind: bind.clone() },
        AW::Progress(expr) => match expr {
            Expr::Number(v, _) => WW::Progress(WinProgress::Const(*v)),
            Expr::Ident(n) => WW::Progress(WinProgress::Var(n.clone())),
            _ => WW::Progress(WinProgress::Const(0.0)),
        },
        AW::Chart { title, data } => WW::Chart { title: title.clone(), data: data.clone() },
        AW::Separator => WW::Separator,
        AW::Row(inner) => WW::Row(inner.iter().map(convert_win_widget).collect()),
        AW::Col(inner) => WW::Col(inner.iter().map(convert_win_widget).collect()),
        AW::Card { title, children } => WW::Card { title: title.clone(), children: children.iter().map(convert_win_widget).collect() },
        AW::Scroll { height, children } => WW::Scroll { height: *height, children: children.iter().map(convert_win_widget).collect() },
        AW::Tabs { bind, tabs } => WW::Tabs {
            bind: bind.clone(),
            tabs: tabs.iter().map(|(t, cs)| (t.clone(), cs.iter().map(convert_win_widget).collect())).collect(),
        },
        AW::If { var, eq, then_widgets, else_widgets } => WW::If {
            var: var.clone(),
            eq: eq.clone(),
            then_widgets: then_widgets.iter().map(convert_win_widget).collect(),
            else_widgets: else_widgets.iter().map(convert_win_widget).collect(),
        },
        AW::Button { label, .. } => WW::Button { label: label.clone() },
        AW::MenuBar(menus) => WW::MenuBar(
            menus.iter().map(|(t, items)| (t.clone(), items.iter().map(convert_win_widget).collect())).collect()
        ),
        AW::ContextMenu { label, items } => WW::ContextMenu {
            label: label.clone(),
            items: items.iter().map(convert_win_widget).collect(),
        },
        AW::For { var, list, body } => WW::For {
            var: var.clone(),
            list: list.clone(),
            body: body.iter().map(convert_win_widget).collect(),
        },
        AW::Table { headers, rows_var, height } => WW::Table {
            headers: headers.clone(),
            rows_var: rows_var.clone(),
            height: *height,
        },
        AW::Canvas { width, height, cmds_var } => WW::Canvas {
            width: *width,
            height: *height,
            cmds_var: cmds_var.clone(),
        },
        AW::Shortcut { key, .. } => WW::Shortcut { key: key.clone() },
    }
}

fn build_win_spec(
    program: &Program,
    title: &str,
    width: f64,
    height: f64,
    widgets: &[crate::ast::WindowWidget],
) -> crate::ext_window::WinSpec {
    let mut init_state = crate::ext_window::SharedWinState::default();
    for stmt in &program.stmts {
        match stmt {
            Stmt::VarDecl { name, init, .. } => match init {
                Some(Expr::Number(v, _)) => { init_state.nums.insert(name.clone(), *v); }
                Some(Expr::Unary { op: UnaryOp::Neg, operand }) => {
                    if let Expr::Number(v, _) = operand.as_ref() {
                        init_state.nums.insert(name.clone(), -*v);
                    }
                }
                Some(Expr::Str(s)) => { init_state.texts.insert(name.clone(), s.clone()); }
                Some(Expr::Bool(b)) => {
                    init_state.bools.insert(name.clone(), *b);
                    init_state.nums.insert(name.clone(), if *b { 1.0 } else { 0.0 });
                }
                _ => { init_state.nums.insert(name.clone(), 0.0); }
            },
            Stmt::ListDecl { name, elem_ty, init, .. } => {
                if matches!(elem_ty, TypeName::Text) {
                    let mut svals = Vec::new();
                    for e in init {
                        if let Expr::Str(s) = e { svals.push(s.clone()); }
                    }
                    init_state.str_lists.insert(name.clone(), svals);
                } else {
                    let mut vals = Vec::new();
                    for e in init {
                        match e {
                            Expr::Number(v, _) => vals.push(*v),
                            Expr::Unary { op: UnaryOp::Neg, operand } => {
                                if let Expr::Number(v, _) = operand.as_ref() { vals.push(-*v); }
                            }
                            _ => {}
                        }
                    }
                    init_state.lists.insert(name.clone(), vals);
                }
            }
            _ => {}
        }
    }
    crate::ext_window::WinSpec {
        title: title.to_string(),
        width,
        height,
        widgets: widgets.iter().map(convert_win_widget).collect(),
        init_state,
    }
}

pub(crate) fn compile_program<M: Module>(
    module: &mut M,
    program: &Program,
    main_sym: &str,
) -> Result<FuncId, String> {
    let mono_prog = crate::mono::monomorphize(program);
    let program = &mono_prog;
    let frontend_config = module.target_config();
    let ptr_ty = frontend_config.pointer_type();
    let rt = declare_runtime(module, ptr_ty)?;

    // Unified WindowDecl path (identical for JIT & AOT staticlib .exe)
    if let Some((title, width, height, widgets)) = program.stmts.iter().find_map(|s| match s {
        Stmt::WindowDecl { title, width, height, widgets, .. } => {
            Some((title.clone(), *width, *height, widgets.clone()))
        }
        _ => None,
    }) {
        let spec = build_win_spec(program, &title, width, height, &widgets);
        let spec_bytes = spec.encode();
        let shared_vars: HashSet<String> = spec.init_state.nums.keys().cloned().collect();
        let shared_text_vars: HashSet<String> = spec.init_state.texts.keys().cloned().collect();
        let shared_lists: HashSet<String> = spec.init_state.lists.keys().cloned().collect();
        let shared_str_lists: HashSet<String> = spec.init_state.str_lists.keys().cloned().collect();

        let mut user_fn_ids: HashMap<String, FuncId> = HashMap::new();
        let mut user_fn_meta: HashMap<String, UserFnMeta> = HashMap::new();
        for stmt in &program.stmts {
            if let Stmt::FuncDecl { name, params, ret_ty, .. } = stmt {
                let param_is_text: Vec<bool> = params
                    .iter()
                    .map(|(_, ty, _)| matches!(ty, Some(TypeName::Text)))
                    .collect();
                let ret_is_text = matches!(ret_ty, Some(TypeName::Text));
                let defaults: Vec<Option<Expr>> = params.iter().map(|(_, _, d)| d.clone()).collect();
                let param_tys: Vec<Type> = param_is_text
                    .iter()
                    .map(|&t| if t { ptr_ty } else { types::F64 })
                    .collect();
                let sig = make_sig(module, &param_tys, Some(if ret_is_text { ptr_ty } else { types::F64 }));
                let fid = module
                    .declare_function(&format!("zeng_fn_{name}"), Linkage::Local, &sig)
                    .map_err(|e| e.to_string())?;
                user_fn_ids.insert(name.clone(), fid);
                user_fn_meta.insert(name.clone(), UserFnMeta {
                    param_is_text,
                    ret_is_text,
                    param_tys: params.iter().map(|(_, t, _)| t.clone().unwrap_or(TypeName::Num)).collect(),
                    ret_ty: ret_ty.clone(),
                    defaults,
                });
            }
        }
        let mut fn_ctx = FunctionBuilderContext::new();
        let mut ctx = module.make_context();
        for stmt in &program.stmts {
            if let Stmt::FuncDecl { name, params, body, .. } = stmt {
                let fid = user_fn_ids[name];
                let meta = user_fn_meta[name].clone();
                let param_tys: Vec<Type> = meta
                    .param_is_text
                    .iter()
                    .map(|&t| if t { ptr_ty } else { types::F64 })
                    .collect();
                ctx.func.signature = make_sig(module, &param_tys, Some(if meta.ret_is_text { ptr_ty } else { types::F64 }));
                let mut refs = import_local_refs(module, &mut ctx.func, &rt, &user_fn_ids);
                refs.user_fn_meta = user_fn_meta.clone();
                refs.shared_vars = shared_vars.clone();
                refs.shared_text_vars = shared_text_vars.clone();
                refs.shared_lists = shared_lists.clone();
            refs.shared_str_lists = shared_str_lists.clone();
                {
                    let mut fb = FunctionBuilder::new(&mut ctx.func, &mut fn_ctx);
                    let entry = fb.create_block();
                    fb.append_block_params_for_function_params(entry);
                    fb.switch_to_block(entry);
                    fb.seal_block(entry);
                    let mut vars = HashMap::new();
                    let mut text_vars = HashMap::new();
                    let entry_params: Vec<Value> = fb.block_params(entry).to_vec();
                    for (((pname, _, _), &is_t), pval) in params
                        .iter()
                        .zip(meta.param_is_text.iter())
                        .zip(entry_params.into_iter())
                    {
                        if is_t {
                            let var = fb.declare_var(ptr_ty);
                            fb.def_var(var, pval);
                            text_vars.insert(pname.clone(), var);
                        } else {
                            let var = fb.declare_var(types::F64);
                            fb.def_var(var, pval);
                            vars.insert(pname.clone(), var);
                        }
                    }
                    let mut compiler = FnCompiler {
                        module: &mut *module,
                        builder: fb,
                        ptr_ty,
                        refs,
                        vars,
                        text_vars,
                        text_var_list: Vec::new(),
                        lists: HashMap::new(),
                        list_vars: Vec::new(),
                        text_lists: HashMap::new(),
                        plists: HashMap::new(),
                        pmaps: HashMap::new(),
                        ptr_vars: HashMap::new(),
                        weak_vars: Vec::new(),
                        var_types: HashMap::new(),
                        struct_defs: HashMap::new(),
                        struct_vars: HashMap::new(),
                        struct_var_list: Vec::new(),
                        maps: HashMap::new(),
                        map_vars: Vec::new(),
                        loop_stack: Vec::new(),
                        catch_target: None,
                        terminated: false,
                        is_main: false,
                        is_route: false,
                        ret_is_text: meta.ret_is_text,
                        ret_is_ptr: meta.ret_is_text,
                    };
                    for s in body { compiler.emit_stmt(s)?; }
                    if !compiler.terminated {
                        if meta.ret_is_text {
                            let h = compiler.emit_str_lit_handle("")?;
                            compiler.builder.ins().return_(&[h]);
                        } else {
                            let z = compiler.builder.ins().f64const(0.0);
                            compiler.builder.ins().return_(&[z]);
                        }
                    }
                    compiler.builder.finalize(frontend_config);
                }
                module.define_function(fid, &mut ctx).map_err(|e| e.to_string())?;
                module.clear_context(&mut ctx);
            }
        }
        let mut cb_bodies: Vec<(usize, Vec<Stmt>)> = Vec::new();
        fn collect_btns(ws: &[crate::ast::WindowWidget], out: &mut Vec<(usize, Vec<Stmt>)>) {
            for w in ws {
                match w {
                    crate::ast::WindowWidget::Button { body, .. }
                    | crate::ast::WindowWidget::Shortcut { body, .. } => {
                        let id = out.len();
                        out.push((id, body.clone()));
                    }
                    crate::ast::WindowWidget::MenuBar(menus) => {
                        for (_, items) in menus { collect_btns(items, out); }
                    }
                    crate::ast::WindowWidget::ContextMenu { items, .. } => collect_btns(items, out),
                    crate::ast::WindowWidget::Row(inner)
                    | crate::ast::WindowWidget::Col(inner)
                    | crate::ast::WindowWidget::Card { children: inner, .. }
                    | crate::ast::WindowWidget::Scroll { children: inner, .. } => collect_btns(inner, out),
                    crate::ast::WindowWidget::Tabs { tabs, .. } => {
                        for (_, tw) in tabs { collect_btns(tw, out); }
                    }
                    crate::ast::WindowWidget::If { then_widgets, else_widgets, .. } => {
                        collect_btns(then_widgets, out);
                        collect_btns(else_widgets, out);
                    }
                    _ => {}
                }
            }
        }
        collect_btns(&widgets, &mut cb_bodies);
        let mut cb_ids = Vec::new();
        for (id, body) in cb_bodies {
            let sig = make_sig(module, &[], None);
            let fid = module
                .declare_function(&format!("zeng_win_cb_{id}"), Linkage::Local, &sig)
                .map_err(|e| e.to_string())?;
            ctx.func.signature = sig;
            let mut refs = import_local_refs(module, &mut ctx.func, &rt, &user_fn_ids);
            refs.user_fn_meta = user_fn_meta.clone();
            refs.shared_vars = shared_vars.clone();
            refs.shared_text_vars = shared_text_vars.clone();
            refs.shared_lists = shared_lists.clone();
            refs.shared_str_lists = shared_str_lists.clone();
            {
                let mut fb = FunctionBuilder::new(&mut ctx.func, &mut fn_ctx);
                let entry = fb.create_block();
                fb.switch_to_block(entry);
                fb.seal_block(entry);
                let mut compiler = FnCompiler {
                    module: &mut *module,
                    builder: fb,
                    ptr_ty,
                    refs,
                    vars: HashMap::new(),
                    text_vars: HashMap::new(),
                    text_var_list: Vec::new(),
                    lists: HashMap::new(),
                    list_vars: Vec::new(),
                    text_lists: HashMap::new(),
                    plists: HashMap::new(),
                    pmaps: HashMap::new(),
                    ptr_vars: HashMap::new(),
                    weak_vars: Vec::new(),
                    var_types: HashMap::new(),
                    struct_defs: HashMap::new(),
                    struct_vars: HashMap::new(),
                    struct_var_list: Vec::new(),
                    maps: HashMap::new(),
                    map_vars: Vec::new(),
                    loop_stack: Vec::new(),
                    catch_target: None,
                    terminated: false,
                    is_main: false,
                    is_route: false,
                    ret_is_text: false,
                    ret_is_ptr: false,
                };
                for s in &body { compiler.emit_stmt(s)?; }
                if !compiler.terminated { compiler.builder.ins().return_(&[]); }
                compiler.builder.finalize(frontend_config);
            }
            module.define_function(fid, &mut ctx).map_err(|e| e.to_string())?;
            module.clear_context(&mut ctx);
            cb_ids.push((id, fid));
        }

        // Emit main entrypoint that registers callbacks and launches WinSpec
        let spec_data_id = module
            .declare_anonymous_data(false, false)
            .map_err(|e| e.to_string())?;
        let mut spec_desc = DataDescription::new();
        let spec_len = spec_bytes.len();
        spec_desc.define(spec_bytes.into_boxed_slice());
        module.define_data(spec_data_id, &spec_desc).map_err(|e| e.to_string())?;

        let main_sig = make_sig(module, &[], Some(types::I32));
        let main_id = module
            .declare_function(main_sym, Linkage::Export, &main_sig)
            .map_err(|e| e.to_string())?;
        ctx.func.signature = main_sig;
        let clear_ref = module.declare_func_in_func(rt.ext["zeng_rt_win_clear_cbs"], &mut ctx.func);
        let reg_ref = module.declare_func_in_func(rt.ext["zeng_rt_win_register_cb"], &mut ctx.func);
        let launch_ref = module.declare_func_in_func(rt.ext["zeng_rt_win_launch_spec"], &mut ctx.func);
        let cb_refs: Vec<(usize, FuncRef)> = cb_ids
            .iter()
            .map(|(id, fid)| (*id, module.declare_func_in_func(*fid, &mut ctx.func)))
            .collect();
        let spec_gv = module.declare_data_in_func(spec_data_id, &mut ctx.func);
        {
            let mut fb = FunctionBuilder::new(&mut ctx.func, &mut fn_ctx);
            let entry = fb.create_block();
            fb.switch_to_block(entry);
            fb.seal_block(entry);
            fb.ins().call(clear_ref, &[]);
            for (id, fref) in cb_refs {
                let id_v = fb.ins().iconst(types::I64, id as i64);
                let addr = fb.ins().func_addr(ptr_ty, fref);
                fb.ins().call(reg_ref, &[id_v, addr]);
            }
            let ptr_v = fb.ins().symbol_value(ptr_ty, spec_gv);
            let len_v = fb.ins().iconst(ptr_ty, spec_len as i64);
            let call = fb.ins().call(launch_ref, &[ptr_v, len_v]);
            let rc = fb.inst_results(call)[0];
            fb.ins().return_(&[rc]);
            fb.finalize(frontend_config);
        }
        module.define_function(main_id, &mut ctx).map_err(|e| e.to_string())?;
        module.clear_context(&mut ctx);
        return Ok(main_id);
    }

    // Unified StageDecl path (2D + 3D ext game, identical for JIT & AOT staticlib .exe)
    if let Some((title, width, height, vars, on_start, on_update, on_draw)) =
        program.stmts.iter().find_map(|s| match s {
            Stmt::StageDecl { title, width, height, vars, on_start, on_update, on_draw, .. } => {
                Some((title.clone(), *width, *height, vars.clone(), on_start.clone(), on_update.clone(), on_draw.clone()))
            }
            _ => None,
        })
    {
        let mut shared_vars = HashSet::new();
        let mut shared_text_vars = HashSet::new();
        let mut init_stmts = Vec::new();
        for s in &vars {
            if let Stmt::VarDecl { name, ty, init, .. } = s {
                if matches!(ty, Some(TypeName::Text)) || matches!(init, Some(Expr::Str(_))) {
                    shared_text_vars.insert(name.clone());
                } else {
                    shared_vars.insert(name.clone());
                }
                if let Some(expr) = init {
                    init_stmts.push(Stmt::Assign {
                        name: name.clone(),
                        op: AssignOp::Assign,
                        value: expr.clone(),
                        span: crate::token::Span::new(1, 1),
                    });
                }
            }
        }
        let mut stage_fn_ids: HashMap<String, FuncId> = HashMap::new();
        let mut stage_fn_meta: HashMap<String, UserFnMeta> = HashMap::new();
        for stmt in &program.stmts {
            if let Stmt::FuncDecl { name, params, ret_ty, .. } = stmt {
                let param_is_text: Vec<bool> = params
                    .iter()
                    .map(|(_, ty, _)| matches!(ty, Some(TypeName::Text)))
                    .collect();
                let ret_is_text = matches!(ret_ty, Some(TypeName::Text));
                let defaults: Vec<Option<Expr>> = params.iter().map(|(_, _, d)| d.clone()).collect();
                let param_tys: Vec<Type> = param_is_text
                    .iter()
                    .map(|&t| if t { ptr_ty } else { types::F64 })
                    .collect();
                let sig = make_sig(module, &param_tys, Some(if ret_is_text { ptr_ty } else { types::F64 }));
                let fid = module
                    .declare_function(&format!("zeng_fn_{name}"), Linkage::Local, &sig)
                    .map_err(|e| e.to_string())?;
                stage_fn_ids.insert(name.clone(), fid);
                stage_fn_meta.insert(name.clone(), UserFnMeta {
                    param_is_text,
                    ret_is_text,
                    param_tys: params.iter().map(|(_, t, _)| t.clone().unwrap_or(TypeName::Num)).collect(),
                    ret_ty: ret_ty.clone(),
                    defaults,
                });
            }
        }
        let mut fn_ctx = FunctionBuilderContext::new();
        let mut ctx = module.make_context();
        for stmt in &program.stmts {
            if let Stmt::FuncDecl { name, params, body, .. } = stmt {
                let fid = stage_fn_ids[name];
                let meta = stage_fn_meta[name].clone();
                let param_tys: Vec<Type> = meta
                    .param_is_text
                    .iter()
                    .map(|&t| if t { ptr_ty } else { types::F64 })
                    .collect();
                ctx.func.signature = make_sig(module, &param_tys, Some(if meta.ret_is_text { ptr_ty } else { types::F64 }));
                let mut refs = import_local_refs(module, &mut ctx.func, &rt, &stage_fn_ids);
                refs.user_fn_meta = stage_fn_meta.clone();
                refs.shared_vars = shared_vars.clone();
                refs.shared_text_vars = shared_text_vars.clone();
                {
                    let mut fb = FunctionBuilder::new(&mut ctx.func, &mut fn_ctx);
                    let entry = fb.create_block();
                    fb.append_block_params_for_function_params(entry);
                    fb.switch_to_block(entry);
                    fb.seal_block(entry);
                    let mut vars = HashMap::new();
                    let mut text_vars = HashMap::new();
                    let entry_params: Vec<Value> = fb.block_params(entry).to_vec();
                    for (((pname, _, _), &is_t), pval) in params
                        .iter()
                        .zip(meta.param_is_text.iter())
                        .zip(entry_params.into_iter())
                    {
                        if is_t {
                            let var = fb.declare_var(ptr_ty);
                            fb.def_var(var, pval);
                            text_vars.insert(pname.clone(), var);
                        } else {
                            let var = fb.declare_var(types::F64);
                            fb.def_var(var, pval);
                            vars.insert(pname.clone(), var);
                        }
                    }
                    let mut compiler = FnCompiler {
                        module: &mut *module,
                        builder: fb,
                        ptr_ty,
                        refs,
                        vars,
                        text_vars,
                        text_var_list: Vec::new(),
                        lists: HashMap::new(),
                        list_vars: Vec::new(),
                        text_lists: HashMap::new(),
                        plists: HashMap::new(),
                        pmaps: HashMap::new(),
                        ptr_vars: HashMap::new(),
                        weak_vars: Vec::new(),
                        var_types: HashMap::new(),
                        struct_defs: HashMap::new(),
                        struct_vars: HashMap::new(),
                        struct_var_list: Vec::new(),
                        maps: HashMap::new(),
                        map_vars: Vec::new(),
                        loop_stack: Vec::new(),
                        catch_target: None,
                        terminated: false,
                        is_main: false,
                        is_route: false,
                        ret_is_text: meta.ret_is_text,
                        ret_is_ptr: meta.ret_is_text,
                    };
                    for s in body { compiler.emit_stmt(s)?; }
                    if !compiler.terminated {
                        if meta.ret_is_text {
                            let h = compiler.emit_str_lit_handle("")?;
                            compiler.builder.ins().return_(&[h]);
                        } else {
                            let z = compiler.builder.ins().f64const(0.0);
                            compiler.builder.ins().return_(&[z]);
                        }
                    }
                    compiler.builder.finalize(frontend_config);
                }
                module.define_function(fid, &mut ctx).map_err(|e| e.to_string())?;
                module.clear_context(&mut ctx);
            }
        }
        let compile_hook = |module: &mut M,
                            ctx: &mut cranelift_codegen::Context,
                            fn_ctx: &mut FunctionBuilderContext,
                            sym: &str,
                            dt_param: Option<&str>,
                            body: &[Stmt]|
         -> Result<FuncId, String> {
            let params = if dt_param.is_some() { vec![types::F64] } else { vec![] };
            let sig = make_sig(module, &params, None);
            let fid = module.declare_function(sym, Linkage::Local, &sig).map_err(|e| e.to_string())?;
            ctx.func.signature = sig;
            let mut refs = import_local_refs(module, &mut ctx.func, &rt, &stage_fn_ids);
            refs.user_fn_meta = stage_fn_meta.clone();
            refs.shared_vars = shared_vars.clone();
            refs.shared_text_vars = shared_text_vars.clone();
            {
                let mut fb = FunctionBuilder::new(&mut ctx.func, fn_ctx);
                let entry = fb.create_block();
                fb.append_block_params_for_function_params(entry);
                fb.switch_to_block(entry);
                fb.seal_block(entry);
                let mut local_vars = HashMap::new();
                if let Some(dt_name) = dt_param {
                    let pval = fb.block_params(entry)[0];
                    let dv = fb.declare_var(types::F64);
                    fb.def_var(dv, pval);
                    local_vars.insert(dt_name.to_string(), dv);
                    refs.shared_vars.remove(dt_name);
                }
                let mut compiler = FnCompiler {
                    module,
                    builder: fb,
                    ptr_ty,
                    refs,
                    vars: local_vars,
                    text_vars: HashMap::new(),
                    text_var_list: Vec::new(),
                    lists: HashMap::new(),
                    list_vars: Vec::new(),
                    text_lists: HashMap::new(),
                    plists: HashMap::new(),
                    pmaps: HashMap::new(),
                    ptr_vars: HashMap::new(),
                    weak_vars: Vec::new(),
                    var_types: HashMap::new(),
                    struct_defs: HashMap::new(),
                    struct_vars: HashMap::new(),
                    struct_var_list: Vec::new(),
                    maps: HashMap::new(),
                    map_vars: Vec::new(),
                    loop_stack: Vec::new(),
                    catch_target: None,
                    terminated: false,
                    is_main: false,
                    is_route: false,
                    ret_is_text: false,
                    ret_is_ptr: false,
                };
                for s in body { compiler.emit_stmt(s)?; }
                if !compiler.terminated { compiler.builder.ins().return_(&[]); }
                compiler.builder.finalize(frontend_config);
            }
            module.define_function(fid, ctx).map_err(|e| e.to_string())?;
            module.clear_context(ctx);
            Ok(fid)
        };
        let mut start_body = init_stmts;
        start_body.extend(on_start);
        let start_id = compile_hook(module, &mut ctx, &mut fn_ctx, "zeng_game_start", None, &start_body)?;
        let update_id = if let Some((dt_name, body)) = on_update {
            Some(compile_hook(module, &mut ctx, &mut fn_ctx, "zeng_game_update", Some(&dt_name), &body)?)
        } else {
            None
        };
        let draw_id = compile_hook(module, &mut ctx, &mut fn_ctx, "zeng_game_draw", None, &on_draw)?;

        let title_data_id = module
            .declare_anonymous_data(false, false)
            .map_err(|e| e.to_string())?;
        let mut title_desc = DataDescription::new();
        let title_len = title.len();
        title_desc.define(title.as_bytes().to_vec().into_boxed_slice());
        module.define_data(title_data_id, &title_desc).map_err(|e| e.to_string())?;

        let main_sig = make_sig(module, &[], Some(types::I32));
        let main_id = module
            .declare_function(main_sym, Linkage::Export, &main_sig)
            .map_err(|e| e.to_string())?;
        ctx.func.signature = main_sig;
        let reset_ref = module.declare_func_in_func(rt.ext["zeng_rt_win_reset"], &mut ctx.func);
        let str_ref = module.declare_func_in_func(rt.str_from_utf8, &mut ctx.func);
        let game_ref = module.declare_func_in_func(rt.ext["zeng_rt_game_run"], &mut ctx.func);
        let start_ref = module.declare_func_in_func(start_id, &mut ctx.func);
        let update_ref = update_id.map(|id| module.declare_func_in_func(id, &mut ctx.func));
        let draw_ref = module.declare_func_in_func(draw_id, &mut ctx.func);
        let title_gv = module.declare_data_in_func(title_data_id, &mut ctx.func);
        {
            let mut fb = FunctionBuilder::new(&mut ctx.func, &mut fn_ctx);
            let entry = fb.create_block();
            fb.switch_to_block(entry);
            fb.seal_block(entry);
            fb.ins().call(reset_ref, &[]);
            let tp = fb.ins().symbol_value(ptr_ty, title_gv);
            let tl = fb.ins().iconst(ptr_ty, title_len as i64);
            let th_call = fb.ins().call(str_ref, &[tp, tl]);
            let th = fb.inst_results(th_call)[0];
            let w_v = fb.ins().f64const(width);
            let h_v = fb.ins().f64const(height);
            let start_p = fb.ins().func_addr(ptr_ty, start_ref);
            let update_p = if let Some(ur) = update_ref {
                fb.ins().func_addr(ptr_ty, ur)
            } else {
                fb.ins().iconst(ptr_ty, 0)
            };
            let draw_p = fb.ins().func_addr(ptr_ty, draw_ref);
            let rc_call = fb.ins().call(game_ref, &[th, w_v, h_v, start_p, update_p, draw_p]);
            let rc = fb.inst_results(rc_call)[0];
            fb.ins().return_(&[rc]);
            fb.finalize(frontend_config);
        }
        module.define_function(main_id, &mut ctx).map_err(|e| e.to_string())?;
        module.clear_context(&mut ctx);
        return Ok(main_id);
    }

    // Forward-declare all top-level structs (with field types) and enums
    let mut struct_defs: HashMap<String, Vec<(String, TypeName)>> = HashMap::new();
    let mut enum_defs: HashMap<String, Vec<EnumVariant>> = HashMap::new();
    for stmt in &program.stmts {
        match stmt {
            Stmt::TypeDecl { name, fields, .. } => {
                struct_defs.insert(name.clone(), fields.clone());
            }
            Stmt::EnumDecl { name, variants, .. } => {
                enum_defs.insert(name.clone(), variants.clone());
            }
            _ => {}
        }
    }

    // Forward-declare all top-level user functions (supporting full M2 ptr/f64 params & returns & defaults)
    let mut user_fn_ids: HashMap<String, FuncId> = HashMap::new();
    let mut user_fn_meta: HashMap<String, UserFnMeta> = HashMap::new();
    let mut tramp_fn_ids: HashMap<String, FuncId> = HashMap::new();
    for stmt in &program.stmts {
        if let Stmt::FuncDecl { name, params, ret_ty, .. } = stmt {
            let p_tys: Vec<TypeName> = params
                .iter()
                .map(|(_, ty, _)| ty.clone().unwrap_or(TypeName::Num))
                .collect();
            let param_is_text: Vec<bool> = p_tys
                .iter()
                .map(|t| matches!(t, TypeName::Text))
                .collect();
            let ret_is_text = matches!(ret_ty, Some(TypeName::Text));
            let ret_is_ptr = ret_ty.as_ref().is_some_and(is_ptr_type);
            let defaults: Vec<Option<Expr>> = params.iter().map(|(_, _, d)| d.clone()).collect();
            let ir_param_tys: Vec<Type> = p_tys
                .iter()
                .map(|t| if is_ptr_type(t) { ptr_ty } else { types::F64 })
                .collect();
            let ir_ret_ty = if ret_is_ptr { ptr_ty } else { types::F64 };
            let sig = make_sig(module, &ir_param_tys, Some(ir_ret_ty));
            let sym = format!("zeng_fn_{name}");
            let fid = module
                .declare_function(&sym, Linkage::Local, &sig)
                .map_err(|e| format!("Failed to declare func '{name}': {e}"))?;
            user_fn_ids.insert(name.clone(), fid);
            // 0-capture trampoline: zeng_tramp_{name}(env: ptr_ty, params...) -> ret
            let mut t_param_tys = Vec::with_capacity(1 + ir_param_tys.len());
            t_param_tys.push(ptr_ty);
            t_param_tys.extend(ir_param_tys.iter().copied());
            let tsig = make_sig(module, &t_param_tys, Some(ir_ret_ty));
            let tfid = module
                .declare_function(&format!("zeng_tramp_{name}"), Linkage::Local, &tsig)
                .map_err(|e| format!("Failed to declare trampoline '{name}': {e}"))?;
            tramp_fn_ids.insert(name.clone(), tfid);
            user_fn_meta.insert(
                name.clone(),
                UserFnMeta {
                    param_is_text,
                    ret_is_text,
                    param_tys: p_tys,
                    ret_ty: ret_ty.clone(),
                    defaults,
                },
            );
        }
    }

    // Forward-declare all extend struct methods: zeng_method_{Type}_{method}(this: ptr_ty, params...) -> ret
    let mut struct_method_ids: HashMap<(String, String), FuncId> = HashMap::new();
    let mut struct_method_meta: HashMap<(String, String), UserFnMeta> = HashMap::new();
    for stmt in &program.stmts {
        if let Stmt::ExtendDecl {
            type_name, methods, ..
        } = stmt
        {
            for m in methods {
                if let Stmt::FuncDecl {
                    name,
                    params,
                    ret_ty,
                    ..
                } = m
                {
                    let p_tys: Vec<TypeName> = params
                        .iter()
                        .map(|(_, ty, _)| ty.clone().unwrap_or(TypeName::Num))
                        .collect();
                    let param_is_text: Vec<bool> = p_tys
                        .iter()
                        .map(|t| matches!(t, TypeName::Text))
                        .collect();
                    let ret_is_text = matches!(ret_ty, Some(TypeName::Text));
                    let ret_is_ptr = ret_ty.as_ref().is_some_and(is_ptr_type);
                    let defaults: Vec<Option<Expr>> =
                        params.iter().map(|(_, _, d)| d.clone()).collect();
                    let mut ir_param_tys = Vec::with_capacity(1 + p_tys.len());
                    ir_param_tys.push(ptr_ty); // implicit `this`
                    for t in &p_tys {
                        ir_param_tys.push(if is_ptr_type(t) { ptr_ty } else { types::F64 });
                    }
                    let sig = make_sig(
                        module,
                        &ir_param_tys,
                        Some(if ret_is_ptr { ptr_ty } else { types::F64 }),
                    );
                    let sym = format!("zeng_method_{type_name}_{name}");
                    let fid = module
                        .declare_function(&sym, Linkage::Local, &sig)
                        .map_err(|e| format!("Failed to declare method '{type_name}.{name}': {e}"))?;
                    struct_method_ids.insert((type_name.clone(), name.clone()), fid);
                    struct_method_meta.insert(
                        (type_name.clone(), name.clone()),
                        UserFnMeta {
                            param_is_text,
                            ret_is_text,
                            param_tys: p_tys,
                            ret_ty: ret_ty.clone(),
                            defaults,
                        },
                    );
                }
            }
        }
    }

    // Unified M2 Closure collection (ArrowFn + Closure) with lexical free-variable capture analysis
    enum ClosureBody {
        Expr(Expr),
        Stmts(Vec<Stmt>),
    }
    struct ClosureDef {
        key: String,
        params: Vec<(String, Option<TypeName>)>,
        ret_ty: TypeName,
        body: ClosureBody,
        captures: Vec<(String, TypeName)>,
    }

    fn collect_free_expr(
        expr: &Expr,
        bound: &HashSet<String>,
        scope: &HashMap<String, TypeName>,
        out: &mut Vec<String>,
    ) {
        match expr {
            Expr::Ident(n) => {
                if !bound.contains(n) && scope.contains_key(n) && !out.iter().any(|x| x == n) {
                    out.push(n.clone());
                }
            }
            Expr::Str(s) if s.contains('{') => {
                for (is_expr, seg) in FnCompiler::<JITModule>::split_interpolation(s) {
                    if is_expr {
                        if let Some(sub) = FnCompiler::<JITModule>::parse_interp_expr(&seg) {
                            collect_free_expr(&sub, bound, scope, out);
                        }
                    }
                }
            }
            Expr::Binary { left, right, .. } => {
                collect_free_expr(left, bound, scope, out);
                collect_free_expr(right, bound, scope, out);
            }
            Expr::Weak(i) | Expr::Await(i) | Expr::Spawn(i) => collect_free_expr(i, bound, scope, out),
            Expr::Unary { operand, .. } => collect_free_expr(operand, bound, scope, out),
            Expr::Member { object, .. } => collect_free_expr(object, bound, scope, out),
            Expr::Index { object, index } => {
                collect_free_expr(object, bound, scope, out);
                collect_free_expr(index, bound, scope, out);
            }
            Expr::Ternary { cond, then_expr, else_expr } => {
                collect_free_expr(cond, bound, scope, out);
                collect_free_expr(then_expr, bound, scope, out);
                collect_free_expr(else_expr, bound, scope, out);
            }
            Expr::ListLiteral(items) => {
                for it in items { collect_free_expr(it, bound, scope, out); }
            }
            Expr::ObjectLiteral(pairs) => {
                for (_, v) in pairs { collect_free_expr(v, bound, scope, out); }
            }
            Expr::Call { callee, args, .. } => {
                collect_free_expr(callee, bound, scope, out);
                for a in args { collect_free_expr(&a.value, bound, scope, out); }
            }
            Expr::ArrowFn { params, body, .. } => {
                let mut b2 = bound.clone();
                for p in params { b2.insert(p.clone()); }
                collect_free_expr(body, &b2, scope, out);
            }
            Expr::Closure { params, body, .. } => {
                let mut b2 = bound.clone();
                for (p, _) in params { b2.insert(p.clone()); }
                collect_free_stmts(body, &mut b2, scope, out);
            }
            _ => {}
        }
    }

    fn collect_free_stmts(
        stmts: &[Stmt],
        bound: &mut HashSet<String>,
        scope: &HashMap<String, TypeName>,
        out: &mut Vec<String>,
    ) {
        for s in stmts {
            match s {
                Stmt::VarDecl { name, init, .. } => {
                    if let Some(e) = init { collect_free_expr(e, bound, scope, out); }
                    bound.insert(name.clone());
                }
                Stmt::ListDecl { name, init, .. } => {
                    for e in init { collect_free_expr(e, bound, scope, out); }
                    bound.insert(name.clone());
                }
                Stmt::MapDecl { name, init, .. } => {
                    for (k, v) in init {
                        collect_free_expr(k, bound, scope, out);
                        collect_free_expr(v, bound, scope, out);
                    }
                    bound.insert(name.clone());
                }
                Stmt::Assign { name, value, .. } => {
                    if !bound.contains(name) && scope.contains_key(name) && !out.iter().any(|x| x == name) {
                        out.push(name.clone());
                    }
                    collect_free_expr(value, bound, scope, out);
                }
                Stmt::FieldAssign { object, value, .. } => {
                    if !bound.contains(object) && scope.contains_key(object) && !out.iter().any(|x| x == object) {
                        out.push(object.clone());
                    }
                    collect_free_expr(value, bound, scope, out);
                }
                Stmt::ChainFieldAssign { target, value, .. } => {
                    collect_free_expr(target, bound, scope, out);
                    collect_free_expr(value, bound, scope, out);
                }
                Stmt::IndexAssign { name, index, value, .. } => {
                    if !bound.contains(name) && scope.contains_key(name) && !out.iter().any(|x| x == name) {
                        out.push(name.clone());
                    }
                    collect_free_expr(index, bound, scope, out);
                    collect_free_expr(value, bound, scope, out);
                }
                Stmt::ChainIndexAssign { target, index, value, .. } => {
                    collect_free_expr(target, bound, scope, out);
                    collect_free_expr(index, bound, scope, out);
                    collect_free_expr(value, bound, scope, out);
                }
                Stmt::Return(Some(e), _) | Stmt::Throw { value: e, .. } | Stmt::Expr(e, _) => {
                    collect_free_expr(e, bound, scope, out);
                }
                Stmt::If { cond, then_body, else_body, .. } => {
                    collect_free_expr(cond, bound, scope, out);
                    let mut tb = bound.clone();
                    collect_free_stmts(then_body, &mut tb, scope, out);
                    let mut eb = bound.clone();
                    collect_free_stmts(else_body, &mut eb, scope, out);
                }
                Stmt::Match { subject, arms, .. } => {
                    collect_free_expr(subject, bound, scope, out);
                    for a in arms {
                        let mut ab = bound.clone();
                        if let MatchPattern::Variant { bindings, .. } = &a.pattern {
                            for b in bindings { ab.insert(b.clone()); }
                        }
                        collect_free_stmts(&a.body, &mut ab, scope, out);
                    }
                }
                Stmt::ForRange { var, start, end, step, body, .. } => {
                    collect_free_expr(start, bound, scope, out);
                    collect_free_expr(end, bound, scope, out);
                    collect_free_expr(step, bound, scope, out);
                    let mut bb = bound.clone();
                    bb.insert(var.clone());
                    collect_free_stmts(body, &mut bb, scope, out);
                }
                Stmt::ForIn { var, iter, body, .. } => {
                    collect_free_expr(iter, bound, scope, out);
                    let mut bb = bound.clone();
                    bb.insert(var.clone());
                    collect_free_stmts(body, &mut bb, scope, out);
                }
                Stmt::While { cond, body, .. } => {
                    collect_free_expr(cond, bound, scope, out);
                    let mut bb = bound.clone();
                    collect_free_stmts(body, &mut bb, scope, out);
                }
                Stmt::Loop { body, .. } => {
                    let mut bb = bound.clone();
                    collect_free_stmts(body, &mut bb, scope, out);
                }
                Stmt::TryCatch { try_body, catch_var, catch_body, finally_body, .. } => {
                    let mut tb = bound.clone();
                    collect_free_stmts(try_body, &mut tb, scope, out);
                    let mut cb = bound.clone();
                    if let Some(cv) = catch_var { cb.insert(cv.clone()); }
                    collect_free_stmts(catch_body, &mut cb, scope, out);
                    let mut fb = bound.clone();
                    collect_free_stmts(finally_body, &mut fb, scope, out);
                }
                _ => {}
            }
        }
    }

    fn guess_expr_ty(
        expr: &Expr,
        scope: &HashMap<String, TypeName>,
        struct_defs: &HashMap<String, Vec<(String, TypeName)>>,
        enum_defs: &HashMap<String, Vec<EnumVariant>>,
        user_fn_meta: &HashMap<String, UserFnMeta>,
    ) -> TypeName {
        match expr {
            Expr::Number(_, _) => TypeName::Num,
            Expr::Str(_) | Expr::ObjectLiteral(_) => TypeName::Text,
            Expr::Bool(_) => TypeName::Bool,
            Expr::Null => TypeName::Null,
            Expr::Ident(n) => scope.get(n).cloned().unwrap_or(TypeName::Num),
            Expr::ListLiteral(items) => {
                let inner = items
                    .first()
                    .map(|e| guess_expr_ty(e, scope, struct_defs, enum_defs, user_fn_meta))
                    .unwrap_or(TypeName::Num);
                TypeName::List(Box::new(inner))
            }
            Expr::Closure { params, ret_ty, .. } => TypeName::Func(
                params.iter().map(|(_, t)| t.clone().unwrap_or(TypeName::Num)).collect(),
                Box::new(ret_ty.clone().unwrap_or(TypeName::Num)),
            ),
            Expr::ArrowFn { params, .. } => {
                TypeName::Func(vec![TypeName::Num; params.len()], Box::new(TypeName::Num))
            }
            Expr::Call { callee, .. } => {
                if let Expr::Ident(n) = callee.as_ref() {
                    if n == "toText" || n == "typeof" { return TypeName::Text; }
                    if n == "toNum" || n == "random" { return TypeName::Num; }
                    if struct_defs.contains_key(n) { return TypeName::Custom(n.clone()); }
                    if let Some(m) = user_fn_meta.get(n) {
                        return m.ret_ty.clone().unwrap_or(if m.ret_is_text { TypeName::Text } else { TypeName::Num });
                    }
                    if let Some(TypeName::Func(_, r)) = scope.get(n) {
                        return *r.clone();
                    }
                }
                if let Expr::Member { object, name } = callee.as_ref() {
                    if let Expr::Ident(en) = object.as_ref() {
                        if enum_defs.contains_key(en) { return TypeName::Custom(en.clone()); }
                    }
                    if name == "split" || name == "keys" {
                        return TypeName::List(Box::new(TypeName::Text));
                    }
                }
                TypeName::Num
            }
            Expr::Member { object, name } => {
                if let Expr::Ident(en) = object.as_ref() {
                    if enum_defs.contains_key(en) { return TypeName::Custom(en.clone()); }
                }
                if let TypeName::Custom(sn) = guess_expr_ty(object, scope, struct_defs, enum_defs, user_fn_meta) {
                    if let Some(fs) = struct_defs.get(&sn) {
                        if let Some((_, ft)) = fs.iter().find(|(fn_, _)| fn_ == name) {
                            return ft.clone();
                        }
                    }
                }
                TypeName::Num
            }
            Expr::Binary { left, op: BinOp::Coalesce, right } => {
                match guess_expr_ty(left, scope, struct_defs, enum_defs, user_fn_meta) {
                    TypeName::Optional(inner) => *inner,
                    TypeName::Null => guess_expr_ty(right, scope, struct_defs, enum_defs, user_fn_meta),
                    other => other,
                }
            }
            _ => TypeName::Num,
        }
    }

    fn collect_closures_expr(
        expr: &Expr,
        scope: &HashMap<String, TypeName>,
        struct_defs: &HashMap<String, Vec<(String, TypeName)>>,
        enum_defs: &HashMap<String, Vec<EnumVariant>>,
        user_fn_meta: &HashMap<String, UserFnMeta>,
        out: &mut Vec<ClosureDef>,
    ) {
        match expr {
            Expr::ArrowFn { params, body, span } => {
                let key = format!("{}:{}", span.line, span.col);
                if !out.iter().any(|c| c.key == key) {
                    let mut bound = HashSet::new();
                    let mut inner_scope = scope.clone();
                    for p in params {
                        bound.insert(p.clone());
                        inner_scope.insert(p.clone(), TypeName::Num);
                    }
                    let mut fvs = Vec::new();
                    collect_free_expr(body, &bound, scope, &mut fvs);
                    let captures: Vec<(String, TypeName)> = fvs
                        .into_iter()
                        .filter_map(|n| scope.get(&n).cloned().map(|t| (n, t)))
                        .collect();
                    let ret_ty = guess_expr_ty(body, &inner_scope, struct_defs, enum_defs, user_fn_meta);
                    out.push(ClosureDef {
                        key,
                        params: params.iter().map(|p| (p.clone(), Some(TypeName::Num))).collect(),
                        ret_ty,
                        body: ClosureBody::Expr((**body).clone()),
                        captures,
                    });
                    collect_closures_expr(body, &inner_scope, struct_defs, enum_defs, user_fn_meta, out);
                }
            }
            Expr::Closure { params, ret_ty, body, span } => {
                let key = format!("{}:{}", span.line, span.col);
                if !out.iter().any(|c| c.key == key) {
                    let mut bound = HashSet::new();
                    let mut inner_scope = scope.clone();
                    for (p, pt) in params {
                        bound.insert(p.clone());
                        inner_scope.insert(p.clone(), pt.clone().unwrap_or(TypeName::Num));
                    }
                    let mut fvs = Vec::new();
                    collect_free_stmts(body, &mut bound, scope, &mut fvs);
                    let captures: Vec<(String, TypeName)> = fvs
                        .into_iter()
                        .filter_map(|n| scope.get(&n).cloned().map(|t| (n, t)))
                        .collect();
                    let rty = ret_ty.clone().unwrap_or(TypeName::Num);
                    out.push(ClosureDef {
                        key,
                        params: params.clone(),
                        ret_ty: rty,
                        body: ClosureBody::Stmts(body.clone()),
                        captures,
                    });
                    collect_closures_stmts(body, &mut inner_scope, struct_defs, enum_defs, user_fn_meta, out);
                }
            }
            Expr::Binary { left, right, .. } => {
                collect_closures_expr(left, scope, struct_defs, enum_defs, user_fn_meta, out);
                collect_closures_expr(right, scope, struct_defs, enum_defs, user_fn_meta, out);
            }
            Expr::Weak(i) | Expr::Await(i) | Expr::Spawn(i) => {
                collect_closures_expr(i, scope, struct_defs, enum_defs, user_fn_meta, out);
            }
            Expr::Unary { operand, .. } => collect_closures_expr(operand, scope, struct_defs, enum_defs, user_fn_meta, out),
            Expr::Member { object, .. } => collect_closures_expr(object, scope, struct_defs, enum_defs, user_fn_meta, out),
            Expr::Call { callee, args, .. } => {
                collect_closures_expr(callee, scope, struct_defs, enum_defs, user_fn_meta, out);
                for a in args { collect_closures_expr(&a.value, scope, struct_defs, enum_defs, user_fn_meta, out); }
            }
            Expr::Index { object, index } => {
                collect_closures_expr(object, scope, struct_defs, enum_defs, user_fn_meta, out);
                collect_closures_expr(index, scope, struct_defs, enum_defs, user_fn_meta, out);
            }
            Expr::Ternary { cond, then_expr, else_expr } => {
                collect_closures_expr(cond, scope, struct_defs, enum_defs, user_fn_meta, out);
                collect_closures_expr(then_expr, scope, struct_defs, enum_defs, user_fn_meta, out);
                collect_closures_expr(else_expr, scope, struct_defs, enum_defs, user_fn_meta, out);
            }
            Expr::ListLiteral(items) => {
                for i in items { collect_closures_expr(i, scope, struct_defs, enum_defs, user_fn_meta, out); }
            }
            Expr::ObjectLiteral(pairs) => {
                for (_, v) in pairs { collect_closures_expr(v, scope, struct_defs, enum_defs, user_fn_meta, out); }
            }
            Expr::AsyncCallback { callee, args, body, .. } => {
                collect_closures_expr(callee, scope, struct_defs, enum_defs, user_fn_meta, out);
                for a in args { collect_closures_expr(&a.value, scope, struct_defs, enum_defs, user_fn_meta, out); }
                let mut sc = scope.clone();
                collect_closures_stmts(body, &mut sc, struct_defs, enum_defs, user_fn_meta, out);
            }
            _ => {}
        }
    }

    fn collect_closures_stmts(
        stmts: &[Stmt],
        scope: &mut HashMap<String, TypeName>,
        struct_defs: &HashMap<String, Vec<(String, TypeName)>>,
        enum_defs: &HashMap<String, Vec<EnumVariant>>,
        user_fn_meta: &HashMap<String, UserFnMeta>,
        out: &mut Vec<ClosureDef>,
    ) {
        for s in stmts {
            match s {
                Stmt::VarDecl { name, ty, init, .. } => {
                    if let Some(e) = init {
                        collect_closures_expr(e, scope, struct_defs, enum_defs, user_fn_meta, out);
                    }
                    let t = ty.clone().or_else(|| {
                        init.as_ref().map(|e| guess_expr_ty(e, scope, struct_defs, enum_defs, user_fn_meta))
                    }).unwrap_or(TypeName::Num);
                    scope.insert(name.clone(), t);
                }
                Stmt::ListDecl { name, elem_ty, init, .. } => {
                    for e in init { collect_closures_expr(e, scope, struct_defs, enum_defs, user_fn_meta, out); }
                    scope.insert(name.clone(), TypeName::List(Box::new(elem_ty.clone())));
                }
                Stmt::MapDecl { name, val_ty, init, .. } => {
                    for (k, v) in init {
                        collect_closures_expr(k, scope, struct_defs, enum_defs, user_fn_meta, out);
                        collect_closures_expr(v, scope, struct_defs, enum_defs, user_fn_meta, out);
                    }
                    scope.insert(name.clone(), TypeName::Map(Box::new(val_ty.clone())));
                }
                Stmt::Assign { name, value, .. } => {
                    collect_closures_expr(value, scope, struct_defs, enum_defs, user_fn_meta, out);
                    if !scope.contains_key(name) {
                        let guessed = guess_expr_ty(value, scope, struct_defs, enum_defs, user_fn_meta);
                        scope.insert(name.clone(), guessed);
                    }
                }
                Stmt::FieldAssign { value: e, .. }
                | Stmt::Throw { value: e, .. }
                | Stmt::Return(Some(e), _)
                | Stmt::Expr(e, _) => collect_closures_expr(e, scope, struct_defs, enum_defs, user_fn_meta, out),
                Stmt::ChainFieldAssign { target, value, .. } => {
                    collect_closures_expr(target, scope, struct_defs, enum_defs, user_fn_meta, out);
                    collect_closures_expr(value, scope, struct_defs, enum_defs, user_fn_meta, out);
                }
                Stmt::IndexAssign { index, value, .. } => {
                    collect_closures_expr(index, scope, struct_defs, enum_defs, user_fn_meta, out);
                    collect_closures_expr(value, scope, struct_defs, enum_defs, user_fn_meta, out);
                }
                Stmt::ChainIndexAssign { target, index, value, .. } => {
                    collect_closures_expr(target, scope, struct_defs, enum_defs, user_fn_meta, out);
                    collect_closures_expr(index, scope, struct_defs, enum_defs, user_fn_meta, out);
                    collect_closures_expr(value, scope, struct_defs, enum_defs, user_fn_meta, out);
                }
                Stmt::FuncDecl { params, body, .. } => {
                    let mut fscope = HashMap::new();
                    for (pn, pt, _) in params {
                        fscope.insert(pn.clone(), pt.clone().unwrap_or(TypeName::Num));
                    }
                    collect_closures_stmts(body, &mut fscope, struct_defs, enum_defs, user_fn_meta, out);
                }
                Stmt::ExtendDecl { type_name, methods, .. } => {
                    for m in methods {
                        if let Stmt::FuncDecl { params, body, .. } = m {
                            let mut fscope = HashMap::new();
                            fscope.insert("this".to_string(), TypeName::Custom(type_name.clone()));
                            for (pn, pt, _) in params {
                                fscope.insert(pn.clone(), pt.clone().unwrap_or(TypeName::Num));
                            }
                            collect_closures_stmts(body, &mut fscope, struct_defs, enum_defs, user_fn_meta, out);
                        }
                    }
                }
                Stmt::Route { body, .. }
                | Stmt::BeforeHook { body, .. }
                | Stmt::TimerHook { body, .. }
                | Stmt::Loop { body, .. } => {
                    let mut bsc = scope.clone();
                    collect_closures_stmts(body, &mut bsc, struct_defs, enum_defs, user_fn_meta, out);
                }
                Stmt::If { cond, then_body, else_body, .. } => {
                    collect_closures_expr(cond, scope, struct_defs, enum_defs, user_fn_meta, out);
                    let mut tsc = scope.clone();
                    collect_closures_stmts(then_body, &mut tsc, struct_defs, enum_defs, user_fn_meta, out);
                    let mut esc = scope.clone();
                    collect_closures_stmts(else_body, &mut esc, struct_defs, enum_defs, user_fn_meta, out);
                }
                Stmt::Match { subject, arms, .. } => {
                    collect_closures_expr(subject, scope, struct_defs, enum_defs, user_fn_meta, out);
                    for a in arms {
                        let mut asc = scope.clone();
                        collect_closures_stmts(&a.body, &mut asc, struct_defs, enum_defs, user_fn_meta, out);
                    }
                }
                Stmt::ForRange { var, start, end, step, body, .. } => {
                    collect_closures_expr(start, scope, struct_defs, enum_defs, user_fn_meta, out);
                    collect_closures_expr(end, scope, struct_defs, enum_defs, user_fn_meta, out);
                    collect_closures_expr(step, scope, struct_defs, enum_defs, user_fn_meta, out);
                    let mut bsc = scope.clone();
                    bsc.insert(var.clone(), TypeName::Num);
                    collect_closures_stmts(body, &mut bsc, struct_defs, enum_defs, user_fn_meta, out);
                }
                Stmt::ForIn { iter, body, .. } => {
                    collect_closures_expr(iter, scope, struct_defs, enum_defs, user_fn_meta, out);
                    let mut bsc = scope.clone();
                    collect_closures_stmts(body, &mut bsc, struct_defs, enum_defs, user_fn_meta, out);
                }
                Stmt::While { cond, body, .. } => {
                    collect_closures_expr(cond, scope, struct_defs, enum_defs, user_fn_meta, out);
                    let mut bsc = scope.clone();
                    collect_closures_stmts(body, &mut bsc, struct_defs, enum_defs, user_fn_meta, out);
                }
                Stmt::TryCatch { try_body, catch_body, finally_body, .. } => {
                    let mut tsc = scope.clone();
                    collect_closures_stmts(try_body, &mut tsc, struct_defs, enum_defs, user_fn_meta, out);
                    let mut csc = scope.clone();
                    collect_closures_stmts(catch_body, &mut csc, struct_defs, enum_defs, user_fn_meta, out);
                    let mut fsc = scope.clone();
                    collect_closures_stmts(finally_body, &mut fsc, struct_defs, enum_defs, user_fn_meta, out);
                }
                _ => {}
            }
        }
    }

    let mut top_scope = HashMap::new();
    let mut closure_defs: Vec<ClosureDef> = Vec::new();
    collect_closures_stmts(&program.stmts, &mut top_scope, &struct_defs, &enum_defs, &user_fn_meta, &mut closure_defs);
    let mut closure_fn_ids: HashMap<String, FuncId> = HashMap::new();
    let mut closure_meta_map: HashMap<String, ClosureMeta> = HashMap::new();
    for (idx, cdef) in closure_defs.iter().enumerate() {
        let mut ir_param_tys = Vec::with_capacity(1 + cdef.params.len());
        ir_param_tys.push(ptr_ty); // closure env handle
        for (_, pt) in &cdef.params {
            let t = pt.clone().unwrap_or(TypeName::Num);
            ir_param_tys.push(if is_ptr_type(&t) { ptr_ty } else { types::F64 });
        }
        let ir_ret_ty = if is_ptr_type(&cdef.ret_ty) { ptr_ty } else { types::F64 };
        let sig = make_sig(module, &ir_param_tys, Some(ir_ret_ty));
        let fid = module
            .declare_function(&format!("zeng_cl_{idx}"), Linkage::Local, &sig)
            .map_err(|e| format!("Failed to declare closure {idx}: {e}"))?;
        closure_fn_ids.insert(cdef.key.clone(), fid);
        closure_meta_map.insert(
            cdef.key.clone(),
            ClosureMeta {
                captures: cdef.captures.clone(),
            },
        );
    }

    let import_methods = |m: &mut M, func: &mut cranelift_codegen::ir::Function| -> HashMap<(String, String), FuncRef> {
        struct_method_ids
            .iter()
            .map(|(k, &fid)| (k.clone(), m.declare_func_in_func(fid, func)))
            .collect()
    };

    let mut fn_ctx = FunctionBuilderContext::new();
    let mut ctx = module.make_context();

    let import_closures = |m: &mut M, func: &mut cranelift_codegen::ir::Function| -> HashMap<String, FuncRef> {
        closure_fn_ids
            .iter()
            .map(|(k, &fid)| (k.clone(), m.declare_func_in_func(fid, func)))
            .collect()
    };
    let import_tramps = |m: &mut M, func: &mut cranelift_codegen::ir::Function| -> HashMap<String, FuncRef> {
        tramp_fn_ids
            .iter()
            .map(|(k, &fid)| (k.clone(), m.declare_func_in_func(fid, func)))
            .collect()
    };
    let attach_m2_refs = |m: &mut M, func: &mut cranelift_codegen::ir::Function, refs: &mut LocalRefs| {
        refs.closure_fns = import_closures(m, func);
        refs.closure_meta = closure_meta_map.clone();
        refs.tramp_fns = import_tramps(m, func);
        refs.enum_defs = enum_defs.clone();
        refs.source_file = program.source_file.clone();
    };

    // Compile each extend struct method
    for stmt in &program.stmts {
        if let Stmt::ExtendDecl {
            type_name, methods, ..
        } = stmt
        {
            for m in methods {
                if let Stmt::FuncDecl {
                    name, params, body, ..
                } = m
                {
                    let mkey = (type_name.clone(), name.clone());
                    let fid = struct_method_ids[&mkey];
                    let meta = struct_method_meta[&mkey].clone();
                    let ret_is_ptr = meta.ret_ty.as_ref().is_some_and(is_ptr_type);
                    let mut ir_param_tys = Vec::with_capacity(1 + meta.param_tys.len());
                    ir_param_tys.push(ptr_ty);
                    for t in &meta.param_tys {
                        ir_param_tys.push(if is_ptr_type(t) { ptr_ty } else { types::F64 });
                    }
                    ctx.func.signature = make_sig(
                        module,
                        &ir_param_tys,
                        Some(if ret_is_ptr { ptr_ty } else { types::F64 }),
                    );
                    let mut refs = import_local_refs(module, &mut ctx.func, &rt, &user_fn_ids);
                    refs.user_fn_meta = user_fn_meta.clone();
                    refs.struct_methods = import_methods(module, &mut ctx.func);
                    refs.struct_method_meta = struct_method_meta.clone();
                    attach_m2_refs(module, &mut ctx.func, &mut refs);
                    {
                        let mut fb = FunctionBuilder::new(&mut ctx.func, &mut fn_ctx);
                        let entry_blk = fb.create_block();
                        fb.append_block_params_for_function_params(entry_blk);
                        fb.switch_to_block(entry_blk);
                        fb.seal_block(entry_blk);
                        let entry_params: Vec<Value> = fb.block_params(entry_blk).to_vec();
                        let this_var = fb.declare_var(ptr_ty);
                        fb.def_var(this_var, entry_params[0]);
                        let mut struct_vars = HashMap::new();
                        let mut ptr_vars = HashMap::new();
                        let mut var_types = HashMap::new();
                        // Do NOT push this_var into struct_var_list so returning never frees caller's struct
                        struct_vars.insert("this".to_string(), (this_var, type_name.clone()));
                        ptr_vars.insert("this".to_string(), this_var);
                        var_types.insert("this".to_string(), TypeName::Custom(type_name.clone()));
                        let mut vars = HashMap::new();
                        let mut text_vars = HashMap::new();
                        let mut plists = HashMap::new();
                        let mut pmaps = HashMap::new();
                        let mut lists = HashMap::new();
                        let mut text_lists = HashMap::new();
                        let mut maps = HashMap::new();
                        for (((pname, _, _), pty), pval) in params
                            .iter()
                            .zip(meta.param_tys.iter())
                            .zip(entry_params.into_iter().skip(1))
                        {
                            var_types.insert(pname.clone(), pty.clone());
                            if is_ptr_type(pty) {
                                let var = fb.declare_var(ptr_ty);
                                fb.def_var(var, pval);
                                ptr_vars.insert(pname.clone(), var);
                                if matches!(pty, TypeName::Text) || matches!(pty, TypeName::Optional(i) if matches!(i.as_ref(), TypeName::Text)) {
                                    text_vars.insert(pname.clone(), var);
                                } else if let TypeName::Custom(sn) = pty {
                                    if struct_defs.contains_key(sn) {
                                        struct_vars.insert(pname.clone(), (var, sn.clone()));
                                    }
                                } else if let TypeName::List(inner) = pty {
                                    if matches!(inner.as_ref(), TypeName::Text) {
                                        text_lists.insert(pname.clone(), var);
                                    } else if is_f64_list_elem(inner) {
                                        lists.insert(pname.clone(), var);
                                    } else {
                                        plists.insert(pname.clone(), var);
                                    }
                                } else if let TypeName::Map(inner) = pty {
                                    if is_f64_map_val(inner) {
                                        maps.insert(pname.clone(), var);
                                    } else {
                                        pmaps.insert(pname.clone(), var);
                                    }
                                }
                            } else {
                                let var = fb.declare_var(types::F64);
                                fb.def_var(var, pval);
                                vars.insert(pname.clone(), var);
                            }
                        }
                        let mut compiler = FnCompiler {
                            module: &mut *module,
                            builder: fb,
                            ptr_ty,
                            refs,
                            vars,
                            text_vars,
                            text_var_list: Vec::new(),
                            lists,
                            list_vars: Vec::new(),
                            text_lists,
                            plists,
                            pmaps,
                            ptr_vars,
                            weak_vars: Vec::new(),
                            var_types,
                            struct_defs: struct_defs.clone(),
                            struct_vars,
                            struct_var_list: Vec::new(),
                            maps,
                            map_vars: Vec::new(),
                            loop_stack: Vec::new(),
                            catch_target: None,
                            terminated: false,
                            is_main: false,
                            is_route: false,
                            ret_is_text: meta.ret_is_text,
                            ret_is_ptr,
                        };
                        compiler.emit_trace_push(&format!("{type_name}.{name}"), 1, 1)?;
                        for s in body {
                            compiler.emit_stmt(s)?;
                        }
                        if !compiler.terminated {
                            compiler.emit_free_weak_vars();
                            compiler.emit_trace_pop();
                            if meta.ret_is_text {
                                let h = compiler.emit_str_lit_handle("")?;
                                compiler.builder.ins().return_(&[h]);
                            } else if ret_is_ptr {
                                let z = compiler.builder.ins().iconst(ptr_ty, 0);
                                compiler.builder.ins().return_(&[z]);
                            } else {
                                let zero = compiler.builder.ins().f64const(0.0);
                                compiler.builder.ins().return_(&[zero]);
                            }
                        }
                        compiler.builder.finalize(frontend_config);
                    }
                    module
                        .define_function(fid, &mut ctx)
                        .map_err(|e| format!("Failed to compile method '{type_name}.{name}': {e}"))?;
                    module.clear_context(&mut ctx);
                }
            }
        }
    }

    // Compile each closure (ArrowFn + Closure) with env capture loading
    for cdef in &closure_defs {
        let fid = closure_fn_ids[&cdef.key];
        let ret_is_ptr = is_ptr_type(&cdef.ret_ty);
        let ret_is_text = matches!(cdef.ret_ty, TypeName::Text);
        let mut ir_param_tys = Vec::with_capacity(1 + cdef.params.len());
        ir_param_tys.push(ptr_ty);
        for (_, pt) in &cdef.params {
            let t = pt.clone().unwrap_or(TypeName::Num);
            ir_param_tys.push(if is_ptr_type(&t) { ptr_ty } else { types::F64 });
        }
        ctx.func.signature = make_sig(module, &ir_param_tys, Some(if ret_is_ptr { ptr_ty } else { types::F64 }));
        let mut refs = import_local_refs(module, &mut ctx.func, &rt, &user_fn_ids);
        refs.user_fn_meta = user_fn_meta.clone();
        refs.struct_methods = import_methods(module, &mut ctx.func);
        refs.struct_method_meta = struct_method_meta.clone();
        attach_m2_refs(module, &mut ctx.func, &mut refs);
        {
            let mut fb = FunctionBuilder::new(&mut ctx.func, &mut fn_ctx);
            let entry_blk = fb.create_block();
            fb.append_block_params_for_function_params(entry_blk);
            fb.switch_to_block(entry_blk);
            fb.seal_block(entry_blk);
            let entry_params: Vec<Value> = fb.block_params(entry_blk).to_vec();
            let env_h = entry_params[0];
            let mut vars = HashMap::new();
            let mut text_vars = HashMap::new();
            let mut ptr_vars = HashMap::new();
            let mut struct_vars = HashMap::new();
            let mut var_types = HashMap::new();
            let mut plists = HashMap::new();
            let mut pmaps = HashMap::new();
            let mut lists = HashMap::new();
            let mut text_lists = HashMap::new();
            let mut maps = HashMap::new();
            // Load captured variables from closure env
            for (ci, (cname, cty)) in cdef.captures.iter().enumerate() {
                let ci_v = fb.ins().iconst(types::I64, ci as i64);
                var_types.insert(cname.clone(), cty.clone());
                if is_ptr_type(cty) {
                    let gc = fb.ins().call(refs.ext["zeng_rt_closure_env_get_ptr"], &[env_h, ci_v]);
                    let val = fb.inst_results(gc)[0];
                    let var = fb.declare_var(ptr_ty);
                    fb.def_var(var, val);
                    ptr_vars.insert(cname.clone(), var);
                    if matches!(cty, TypeName::Text) || matches!(cty, TypeName::Optional(i) if matches!(i.as_ref(), TypeName::Text)) {
                        text_vars.insert(cname.clone(), var);
                    } else if let TypeName::Custom(sn) = cty {
                        if struct_defs.contains_key(sn) {
                            struct_vars.insert(cname.clone(), (var, sn.clone()));
                        }
                    } else if let TypeName::List(inner) = cty {
                        if matches!(inner.as_ref(), TypeName::Text) {
                            text_lists.insert(cname.clone(), var);
                        } else if is_f64_list_elem(inner) {
                            lists.insert(cname.clone(), var);
                        } else {
                            plists.insert(cname.clone(), var);
                        }
                    } else if let TypeName::Map(inner) = cty {
                        if is_f64_map_val(inner) {
                            maps.insert(cname.clone(), var);
                        } else {
                            pmaps.insert(cname.clone(), var);
                        }
                    }
                } else {
                    let gc = fb.ins().call(refs.ext["zeng_rt_closure_env_get_f64"], &[env_h, ci_v]);
                    let val = fb.inst_results(gc)[0];
                    let var = fb.declare_var(types::F64);
                    fb.def_var(var, val);
                    vars.insert(cname.clone(), var);
                }
            }
            // Bind closure parameters
            for ((pname, pty_opt), pval) in cdef.params.iter().zip(entry_params.into_iter().skip(1)) {
                let pty = pty_opt.clone().unwrap_or(TypeName::Num);
                var_types.insert(pname.clone(), pty.clone());
                if is_ptr_type(&pty) {
                    let var = fb.declare_var(ptr_ty);
                    fb.def_var(var, pval);
                    ptr_vars.insert(pname.clone(), var);
                    if matches!(pty, TypeName::Text) || matches!(&pty, TypeName::Optional(i) if matches!(i.as_ref(), TypeName::Text)) {
                        text_vars.insert(pname.clone(), var);
                    } else if let TypeName::Custom(sn) = &pty {
                        if struct_defs.contains_key(sn) {
                            struct_vars.insert(pname.clone(), (var, sn.clone()));
                        }
                    }
                } else {
                    let var = fb.declare_var(types::F64);
                    fb.def_var(var, pval);
                    vars.insert(pname.clone(), var);
                }
            }
            let mut compiler = FnCompiler {
                module: &mut *module,
                builder: fb,
                ptr_ty,
                refs,
                vars,
                text_vars,
                text_var_list: Vec::new(),
                lists,
                list_vars: Vec::new(),
                text_lists,
                plists,
                pmaps,
                ptr_vars,
                weak_vars: Vec::new(),
                var_types,
                struct_defs: struct_defs.clone(),
                struct_vars,
                struct_var_list: Vec::new(),
                maps,
                map_vars: Vec::new(),
                loop_stack: Vec::new(),
                catch_target: None,
                terminated: false,
                is_main: false,
                is_route: false,
                ret_is_text,
                ret_is_ptr,
            };
            match &cdef.body {
                ClosureBody::Expr(body_expr) => {
                    let v = if ret_is_ptr {
                        compiler.emit_expr_ptr(body_expr)?
                    } else {
                        compiler.emit_expr_f64(body_expr)?
                    };
                    compiler.builder.ins().return_(&[v]);
                }
                ClosureBody::Stmts(stmts) => {
                    for s in stmts {
                        compiler.emit_stmt(s)?;
                    }
                    if !compiler.terminated {
                        if ret_is_text {
                            let h = compiler.emit_str_lit_handle("")?;
                            compiler.builder.ins().return_(&[h]);
                        } else if ret_is_ptr {
                            let z = compiler.builder.ins().iconst(ptr_ty, 0);
                            compiler.builder.ins().return_(&[z]);
                        } else {
                            let z = compiler.builder.ins().f64const(0.0);
                            compiler.builder.ins().return_(&[z]);
                        }
                    }
                }
            }
            compiler.builder.finalize(frontend_config);
        }
        module
            .define_function(fid, &mut ctx)
            .map_err(|e| format!("Failed to compile closure '{}': {e}", cdef.key))?;
        module.clear_context(&mut ctx);
    }

    // Compile each user function and its 0-capture trampoline
    for stmt in &program.stmts {
        if let Stmt::FuncDecl {
            name, params, body, ..
        } = stmt
        {
            let fid = user_fn_ids[name];
            let meta = user_fn_meta[name].clone();
            let ret_is_ptr = meta.ret_ty.as_ref().is_some_and(is_ptr_type);
            let ir_param_tys: Vec<Type> = meta
                .param_tys
                .iter()
                .map(|t| if is_ptr_type(t) { ptr_ty } else { types::F64 })
                .collect();
            let ir_ret_ty = if ret_is_ptr { ptr_ty } else { types::F64 };
            ctx.func.signature = make_sig(module, &ir_param_tys, Some(ir_ret_ty));
            let mut refs = import_local_refs(module, &mut ctx.func, &rt, &user_fn_ids);
            refs.user_fn_meta = user_fn_meta.clone();
            refs.struct_methods = import_methods(module, &mut ctx.func);
            refs.struct_method_meta = struct_method_meta.clone();
            attach_m2_refs(module, &mut ctx.func, &mut refs);

            {
                let mut fb = FunctionBuilder::new(&mut ctx.func, &mut fn_ctx);
                let entry_blk = fb.create_block();
                fb.append_block_params_for_function_params(entry_blk);
                fb.switch_to_block(entry_blk);
                fb.seal_block(entry_blk);

                let mut vars = HashMap::new();
                let mut text_vars = HashMap::new();
                let mut ptr_vars = HashMap::new();
                let mut struct_vars = HashMap::new();
                let mut var_types = HashMap::new();
                let mut plists = HashMap::new();
                let mut pmaps = HashMap::new();
                let mut lists = HashMap::new();
                let mut text_lists = HashMap::new();
                let mut maps = HashMap::new();
                let entry_params: Vec<Value> = fb.block_params(entry_blk).to_vec();
                for (((pname, _, _), pty), pval) in params
                    .iter()
                    .zip(meta.param_tys.iter())
                    .zip(entry_params.into_iter())
                {
                    var_types.insert(pname.clone(), pty.clone());
                    if is_ptr_type(pty) {
                        let var = fb.declare_var(ptr_ty);
                        fb.def_var(var, pval);
                        ptr_vars.insert(pname.clone(), var);
                        if matches!(pty, TypeName::Text) || matches!(pty, TypeName::Optional(i) if matches!(i.as_ref(), TypeName::Text)) {
                            text_vars.insert(pname.clone(), var);
                        } else if let TypeName::Custom(sn) = pty {
                            if struct_defs.contains_key(sn) {
                                struct_vars.insert(pname.clone(), (var, sn.clone()));
                            }
                        } else if let TypeName::List(inner) = pty {
                            if matches!(inner.as_ref(), TypeName::Text) {
                                text_lists.insert(pname.clone(), var);
                            } else if is_f64_list_elem(inner) {
                                lists.insert(pname.clone(), var);
                            } else {
                                plists.insert(pname.clone(), var);
                            }
                        } else if let TypeName::Map(inner) = pty {
                            if is_f64_map_val(inner) {
                                maps.insert(pname.clone(), var);
                            } else {
                                pmaps.insert(pname.clone(), var);
                            }
                        }
                    } else {
                        let var = fb.declare_var(types::F64);
                        fb.def_var(var, pval);
                        vars.insert(pname.clone(), var);
                    }
                }

                let mut compiler = FnCompiler {
                    module: &mut *module,
                    builder: fb,
                    ptr_ty,
                    refs,
                    vars,
                    text_vars,
                    text_var_list: Vec::new(),
                    lists,
                    list_vars: Vec::new(),
                    text_lists,
                    plists,
                    pmaps,
                    ptr_vars,
                    weak_vars: Vec::new(),
                    var_types,
                    struct_defs: struct_defs.clone(),
                    struct_vars,
                    struct_var_list: Vec::new(),
                    maps,
                    map_vars: Vec::new(),
                    loop_stack: Vec::new(),
                    catch_target: None,
                    terminated: false,
                    is_main: false,
                    is_route: false,
                    ret_is_text: meta.ret_is_text,
                    ret_is_ptr,
                };
                compiler.emit_trace_push(name, 1, 1)?;
                for s in body {
                    compiler.emit_stmt(s)?;
                }
                if !compiler.terminated {
                    compiler.emit_free_weak_vars();
                    compiler.emit_trace_pop();
                    if meta.ret_is_text {
                        let h = compiler.emit_str_lit_handle("")?;
                        compiler.builder.ins().return_(&[h]);
                    } else if ret_is_ptr {
                        let z = compiler.builder.ins().iconst(ptr_ty, 0);
                        compiler.builder.ins().return_(&[z]);
                    } else {
                        let zero = compiler.builder.ins().f64const(0.0);
                        compiler.builder.ins().return_(&[zero]);
                    }
                }
                compiler.builder.finalize(frontend_config);
            }

            module
                .define_function(fid, &mut ctx)
                .map_err(|e| format!("Failed to compile func '{name}': {e}"))?;
            module.clear_context(&mut ctx);

            // Compile 0-capture trampoline forwarding (env, args...) -> zeng_fn_{name}(args...)
            let tfid = tramp_fn_ids[name];
            let mut t_param_tys = Vec::with_capacity(1 + ir_param_tys.len());
            t_param_tys.push(ptr_ty);
            t_param_tys.extend(ir_param_tys.iter().copied());
            ctx.func.signature = make_sig(module, &t_param_tys, Some(ir_ret_ty));
            let target_ref = module.declare_func_in_func(fid, &mut ctx.func);
            {
                let mut fb = FunctionBuilder::new(&mut ctx.func, &mut fn_ctx);
                let entry_blk = fb.create_block();
                fb.append_block_params_for_function_params(entry_blk);
                fb.switch_to_block(entry_blk);
                fb.seal_block(entry_blk);
                let fwd_args: Vec<Value> = fb.block_params(entry_blk)[1..].to_vec();
                let c = fb.ins().call(target_ref, &fwd_args);
                let res = fb.inst_results(c)[0];
                fb.ins().return_(&[res]);
                fb.finalize(frontend_config);
            }
            module
                .define_function(tfid, &mut ctx)
                .map_err(|e| format!("Failed to compile trampoline '{name}': {e}"))?;
            module.clear_context(&mut ctx);
        }
    }

    // Compile each Zscript route handler () -> ptr_ty (owned String handle)
    let mut route_ids: Vec<(String, String, FuncId)> = Vec::new();
    for (idx, stmt) in program.stmts.iter().enumerate() {
        if let Stmt::Route {
            method, path, body, ..
        } = stmt
        {
            let sig = make_sig(module, &[], Some(ptr_ty));
            let sym = format!("zeng_route_{idx}");
            let fid = module
                .declare_function(&sym, Linkage::Local, &sig)
                .map_err(|e| format!("Failed to declare route '{method} {path}': {e}"))?;
            ctx.func.signature = sig;
            let mut refs = import_local_refs(module, &mut ctx.func, &rt, &user_fn_ids);
            refs.user_fn_meta = user_fn_meta.clone();
            refs.struct_methods = import_methods(module, &mut ctx.func);
            refs.struct_method_meta = struct_method_meta.clone();
            attach_m2_refs(module, &mut ctx.func, &mut refs);

            {
                let mut fb = FunctionBuilder::new(&mut ctx.func, &mut fn_ctx);
                let entry_blk = fb.create_block();
                fb.switch_to_block(entry_blk);
                fb.seal_block(entry_blk);

                let mut compiler = FnCompiler {
                    module: &mut *module,
                    builder: fb,
                    ptr_ty,
                    refs,
                    vars: HashMap::new(),
                    text_vars: HashMap::new(),
                    text_var_list: Vec::new(),
                    lists: HashMap::new(),
                    list_vars: Vec::new(),
                    text_lists: HashMap::new(),
                    plists: HashMap::new(),
                    pmaps: HashMap::new(),
                    ptr_vars: HashMap::new(),
                    weak_vars: Vec::new(),
                    var_types: HashMap::new(),
                    struct_defs: struct_defs.clone(),
                    struct_vars: HashMap::new(),
                    struct_var_list: Vec::new(),
                    maps: HashMap::new(),
                    map_vars: Vec::new(),
                    loop_stack: Vec::new(),
                    catch_target: None,
                    terminated: false,
                    is_main: false,
                    is_route: true,
                    ret_is_text: true,
                    ret_is_ptr: true,
                };
                for s in body {
                    compiler.emit_stmt(s)?;
                }
                if !compiler.terminated {
                    let (p, l) = compiler.emit_string_ptr("")?;
                    let c = compiler
                        .builder
                        .ins()
                        .call(compiler.refs.str_from_utf8, &[p, l]);
                    let handle = compiler.builder.inst_results(c)[0];
                    compiler.builder.ins().return_(&[handle]);
                }
                compiler.builder.finalize(frontend_config);
            }

            module
                .define_function(fid, &mut ctx)
                .map_err(|e| format!("Failed to compile route '{method} {path}': {e}"))?;
            module.clear_context(&mut ctx);
            route_ids.push((method.clone(), path.clone(), fid));
        }
    }

    // Compile Zscript before: middleware hooks -> ptr_ty (string handle; empty = continue)
    let mut before_ids: Vec<FuncId> = Vec::new();
    if program.doc_type == DocType::Script {
        for (idx, stmt) in program.stmts.iter().enumerate() {
            let Stmt::BeforeHook { body, .. } = stmt else {
                continue;
            };
            let sym = format!("__zeng_before_{idx}");
            let sig = make_sig(module, &[], Some(ptr_ty));
            let fid = module
                .declare_function(&sym, Linkage::Local, &sig)
                .map_err(|e| format!("Failed to declare before hook {idx}: {e}"))?;
            ctx.func.signature = sig;
            let mut refs = import_local_refs(module, &mut ctx.func, &rt, &user_fn_ids);
            refs.user_fn_meta = user_fn_meta.clone();
            refs.struct_methods = import_methods(module, &mut ctx.func);
            refs.struct_method_meta = struct_method_meta.clone();
            attach_m2_refs(module, &mut ctx.func, &mut refs);
            {
                let mut fb = FunctionBuilder::new(&mut ctx.func, &mut fn_ctx);
                let entry_blk = fb.create_block();
                fb.switch_to_block(entry_blk);
                fb.seal_block(entry_blk);
                let mut compiler = FnCompiler {
                    module: &mut *module,
                    builder: fb,
                    ptr_ty,
                    refs,
                    vars: HashMap::new(),
                    text_vars: HashMap::new(),
                    text_var_list: Vec::new(),
                    lists: HashMap::new(),
                    list_vars: Vec::new(),
                    text_lists: HashMap::new(),
                    plists: HashMap::new(),
                    pmaps: HashMap::new(),
                    ptr_vars: HashMap::new(),
                    weak_vars: Vec::new(),
                    var_types: HashMap::new(),
                    struct_defs: struct_defs.clone(),
                    struct_vars: HashMap::new(),
                    struct_var_list: Vec::new(),
                    maps: HashMap::new(),
                    map_vars: Vec::new(),
                    loop_stack: Vec::new(),
                    catch_target: None,
                    terminated: false,
                    is_main: false,
                    is_route: true,
                    ret_is_text: true,
                    ret_is_ptr: true,
                };
                for s in body {
                    compiler.emit_stmt(s)?;
                }
                if !compiler.terminated {
                    let h = compiler.emit_str_lit_handle("")?;
                    compiler.builder.ins().return_(&[h]);
                }
                compiler.builder.finalize(frontend_config);
            }
            module
                .define_function(fid, &mut ctx)
                .map_err(|e| format!("Failed to compile before hook {idx}: {e}"))?;
            module.clear_context(&mut ctx);
            before_ids.push(fid);
        }
    }

    // Compile Zscript timer hooks (after / every) -> f64
    let mut timer_ids: Vec<(bool, Expr, FuncId)> = Vec::new();
    if program.doc_type == DocType::Script {
        for (idx, stmt) in program.stmts.iter().enumerate() {
            let Stmt::TimerHook {
                is_interval,
                delay_ms,
                body,
                ..
            } = stmt
            else {
                continue;
            };
            let sym = format!("__zeng_timer_{idx}");
            let sig = make_sig(module, &[], Some(types::F64));
            let fid = module
                .declare_function(&sym, Linkage::Local, &sig)
                .map_err(|e| format!("Failed to declare timer hook {idx}: {e}"))?;
            ctx.func.signature = sig;
            let mut refs = import_local_refs(module, &mut ctx.func, &rt, &user_fn_ids);
            refs.user_fn_meta = user_fn_meta.clone();
            refs.struct_methods = import_methods(module, &mut ctx.func);
            refs.struct_method_meta = struct_method_meta.clone();
            attach_m2_refs(module, &mut ctx.func, &mut refs);
            {
                let mut fb = FunctionBuilder::new(&mut ctx.func, &mut fn_ctx);
                let entry_blk = fb.create_block();
                fb.switch_to_block(entry_blk);
                fb.seal_block(entry_blk);
                let mut compiler = FnCompiler {
                    module: &mut *module,
                    builder: fb,
                    ptr_ty,
                    refs,
                    vars: HashMap::new(),
                    text_vars: HashMap::new(),
                    text_var_list: Vec::new(),
                    lists: HashMap::new(),
                    list_vars: Vec::new(),
                    text_lists: HashMap::new(),
                    plists: HashMap::new(),
                    pmaps: HashMap::new(),
                    ptr_vars: HashMap::new(),
                    weak_vars: Vec::new(),
                    var_types: HashMap::new(),
                    struct_defs: struct_defs.clone(),
                    struct_vars: HashMap::new(),
                    struct_var_list: Vec::new(),
                    maps: HashMap::new(),
                    map_vars: Vec::new(),
                    loop_stack: Vec::new(),
                    catch_target: None,
                    terminated: false,
                    is_main: false,
                    is_route: false,
                    ret_is_text: false,
                    ret_is_ptr: false,
                };
                for s in body {
                    compiler.emit_stmt(s)?;
                }
                if !compiler.terminated {
                    let z = compiler.builder.ins().f64const(0.0);
                    compiler.builder.ins().return_(&[z]);
                }
                compiler.builder.finalize(frontend_config);
            }
            module
                .define_function(fid, &mut ctx)
                .map_err(|e| format!("Failed to compile timer hook {idx}: {e}"))?;
            module.clear_context(&mut ctx);
            timer_ids.push((*is_interval, delay_ms.clone(), fid));
        }
    }

    // Compile entry function -> i32
    let main_sig = make_sig(module, &[], Some(types::I32));
    let main_id = module
        .declare_function(main_sym, Linkage::Export, &main_sig)
        .map_err(|e| format!("Failed to declare {main_sym}: {e}"))?;
    ctx.func.signature = main_sig;
    let mut main_refs = import_local_refs(module, &mut ctx.func, &rt, &user_fn_ids);
    main_refs.user_fn_meta = user_fn_meta.clone();
    main_refs.struct_methods = import_methods(module, &mut ctx.func);
    main_refs.struct_method_meta = struct_method_meta.clone();
    attach_m2_refs(module, &mut ctx.func, &mut main_refs);
    let main_route_refs: Vec<(String, String, FuncRef)> = route_ids
        .iter()
        .map(|(m, p, fid)| {
            (
                m.clone(),
                p.clone(),
                module.declare_func_in_func(*fid, &mut ctx.func),
            )
        })
        .collect();
    let main_before_refs: Vec<FuncRef> = before_ids
        .iter()
        .map(|fid| module.declare_func_in_func(*fid, &mut ctx.func))
        .collect();
    let main_timer_refs: Vec<(bool, Expr, FuncRef)> = timer_ids
        .iter()
        .map(|(rep, delay, fid)| (*rep, delay.clone(), module.declare_func_in_func(*fid, &mut ctx.func)))
        .collect();

    {
        let mut fb = FunctionBuilder::new(&mut ctx.func, &mut fn_ctx);
        let entry_blk = fb.create_block();
        fb.switch_to_block(entry_blk);
        fb.seal_block(entry_blk);

        let mut compiler = FnCompiler {
            module: &mut *module,
            builder: fb,
            ptr_ty,
            refs: main_refs,
            vars: HashMap::new(),
            text_vars: HashMap::new(),
            text_var_list: Vec::new(),
            lists: HashMap::new(),
            list_vars: Vec::new(),
            text_lists: HashMap::new(),
            plists: HashMap::new(),
            pmaps: HashMap::new(),
            ptr_vars: HashMap::new(),
            weak_vars: Vec::new(),
            var_types: HashMap::new(),
            struct_defs,
            struct_vars: HashMap::new(),
            struct_var_list: Vec::new(),
            maps: HashMap::new(),
            map_vars: Vec::new(),
            loop_stack: Vec::new(),
            catch_target: None,
            terminated: false,
            is_main: true,
            is_route: false,
            ret_is_text: false,
            ret_is_ptr: false,
        };
        compiler.builder.ins().call(compiler.refs.ext["zeng_rt_trace_clear"], &[]);
        compiler.emit_trace_push("<main>", 1, 1)?;
        for s in &program.stmts {
            compiler.emit_stmt(s)?;
        }
        if program.doc_type == DocType::Script
            && !main_route_refs.is_empty()
            && !compiler.terminated
        {
            compiler.builder.ins().call(compiler.refs.http_clear, &[]);
            let mut configured_port: Option<i64> = None;
            for stmt in &program.stmts {
                match stmt {
                    Stmt::ServerConfig { key, value, .. } => {
                        if key == "cors" {
                            let enabled = match value {
                                Expr::Bool(b) => if *b { 1.0 } else { 0.0 },
                                Expr::Number(n, _) => *n,
                                _ => 1.0,
                            };
                            let ev = compiler.builder.ins().f64const(enabled);
                            let fref = compiler.refs.ext["zeng_rt_http_set_cors"];
                            compiler.builder.ins().call(fref, &[ev]);
                        } else if key == "port" {
                            if let Expr::Number(n, _) = value {
                                configured_port = Some(*n as i64);
                            }
                        }
                    }
                    Stmt::StaticMount { prefix, dir, .. } => {
                        let ph = compiler.emit_str_lit_handle(prefix)?;
                        let dh = compiler.emit_str_lit_handle(dir)?;
                        let fref = compiler.refs.ext["zeng_rt_http_add_static"];
                        compiler.builder.ins().call(fref, &[ph, dh]);
                        compiler.emit_print_str(&format!("[Zscript] static {prefix} -> {dir}"))?;
                        compiler.builder.ins().call(compiler.refs.println, &[]);
                    }
                    _ => {}
                }
            }
            for fref in &main_before_refs {
                let addr = compiler.builder.ins().func_addr(ptr_ty, *fref);
                let rf = compiler.refs.ext["zeng_rt_http_add_before"];
                compiler.builder.ins().call(rf, &[addr]);
            }
            for (rep, delay_expr, fref) in &main_timer_refs {
                let rep_v = compiler.builder.ins().f64const(if *rep { 1.0 } else { 0.0 });
                let delay_v = compiler.emit_expr_f64(delay_expr)?;
                let addr = compiler.builder.ins().func_addr(ptr_ty, *fref);
                let tf = compiler.refs.ext["zeng_rt_timer_spawn"];
                compiler.builder.ins().call(tf, &[rep_v, delay_v, addr]);
            }
            for (method, path, fref) in &main_route_refs {
                let (m_ptr, m_len) = compiler.emit_string_ptr(method)?;
                let (p_ptr, p_len) = compiler.emit_string_ptr(path)?;
                let handler_addr = compiler.builder.ins().func_addr(ptr_ty, *fref);
                compiler.builder.ins().call(
                    compiler.refs.http_register,
                    &[m_ptr, m_len, p_ptr, p_len, handler_addr],
                );
                compiler.emit_print_str(&format!("[Zscript] registered {method} {path}"))?;
                compiler.builder.ins().call(compiler.refs.println, &[]);
            }
            let default_port = std::env::var("BRAITER_PORT")
                .ok()
                .and_then(|s| s.parse::<i64>().ok())
                .or(configured_port)
                .unwrap_or(8080);
            let port_val = compiler.builder.ins().iconst(types::I64, default_port);
            compiler
                .builder
                .ins()
                .call(compiler.refs.http_serve, &[port_val]);
        }
        if !compiler.terminated {
            for lv in &compiler.list_vars {
                let handle = compiler.builder.use_var(*lv);
                compiler
                    .builder
                    .ins()
                    .call(compiler.refs.list_free, &[handle]);
            }
            for tv in &compiler.text_var_list {
                let handle = compiler.builder.use_var(*tv);
                compiler
                    .builder
                    .ins()
                    .call(compiler.refs.str_free, &[handle]);
            }
            for sv in &compiler.struct_var_list {
                let handle = compiler.builder.use_var(*sv);
                compiler
                    .builder
                    .ins()
                    .call(compiler.refs.struct_free, &[handle]);
            }
            for mv in &compiler.map_vars {
                let handle = compiler.builder.use_var(*mv);
                compiler
                    .builder
                    .ins()
                    .call(compiler.refs.map_free, &[handle]);
            }
            compiler.emit_free_weak_vars();
            compiler.emit_trace_pop();
            let ec = compiler.builder.ins().call(compiler.refs.ext["zeng_rt_check_uncaught_at_exit"], &[]);
            let exit_code = compiler.builder.inst_results(ec)[0];
            compiler.builder.ins().return_(&[exit_code]);
        }
        compiler.builder.finalize(frontend_config);
    }

    module
        .define_function(main_id, &mut ctx)
        .map_err(|e| format!("Failed to compile {main_sym}: {e}"))?;
    module.clear_context(&mut ctx);
    Ok(main_id)
}

pub fn run_jit(program: &Program) -> Result<i32, String> {
    let mut flag_builder = settings::builder();
    flag_builder
        .set("opt_level", "speed")
        .map_err(|e| format!("Cranelift flag error: {e}"))?;
    flag_builder
        .set("enable_alias_analysis", "true")
        .map_err(|e| format!("Cranelift flag error: {e}"))?;
    flag_builder
        .set("use_colocated_libcalls", "false")
        .map_err(|e| format!("Cranelift flag error: {e}"))?;
    flag_builder
        .set("is_pic", "false")
        .map_err(|e| format!("Cranelift flag error: {e}"))?;
    let isa_builder =
        cranelift_native::builder().map_err(|e| format!("Host ISA not supported: {e}"))?;
    let isa = isa_builder
        .finish(settings::Flags::new(flag_builder))
        .map_err(|e| format!("Failed to finish host ISA: {e}"))?;

    let mut builder = JITBuilder::with_isa(isa, cranelift_module::default_libcall_names());
    builder.symbol("zeng_rt_print_str", runtime::zeng_rt_print_str as *const u8);
    builder.symbol("zeng_rt_print_num", runtime::zeng_rt_print_num as *const u8);
    builder.symbol("zeng_rt_println", runtime::zeng_rt_println as *const u8);
    builder.symbol(
        "zeng_rt_random_range",
        runtime::zeng_rt_random_range as *const u8,
    );
    builder.symbol("zeng_rt_input_num", runtime::zeng_rt_input_num as *const u8);
    builder.symbol("zeng_rt_list_new", runtime::zeng_rt_list_new as *const u8);
    builder.symbol("zeng_rt_list_add", runtime::zeng_rt_list_add as *const u8);
    builder.symbol("zeng_rt_list_len", runtime::zeng_rt_list_len as *const u8);
    builder.symbol("zeng_rt_list_free", runtime::zeng_rt_list_free as *const u8);
    builder.symbol("zeng_rt_list_get", runtime::zeng_rt_list_get as *const u8);
    builder.symbol("zeng_rt_list_set", runtime::zeng_rt_list_set as *const u8);
    builder.symbol(
        "zeng_rt_str_from_utf8",
        runtime::zeng_rt_str_from_utf8 as *const u8,
    );
    builder.symbol(
        "zeng_rt_print_str_handle",
        runtime::zeng_rt_print_str_handle as *const u8,
    );
    builder.symbol("zeng_rt_str_free", runtime::zeng_rt_str_free as *const u8);
    builder.symbol("zeng_rt_str_concat", runtime::zeng_rt_str_concat as *const u8);
    builder.symbol("zeng_rt_str_eq", runtime::zeng_rt_str_eq as *const u8);
    builder.symbol("zeng_rt_str_len", runtime::zeng_rt_str_len as *const u8);
    builder.symbol("zeng_rt_str_upper", runtime::zeng_rt_str_upper as *const u8);
    builder.symbol("zeng_rt_str_lower", runtime::zeng_rt_str_lower as *const u8);
    builder.symbol(
        "zeng_rt_str_contains",
        runtime::zeng_rt_str_contains as *const u8,
    );
    builder.symbol(
        "zeng_rt_http_clear",
        runtime::zeng_rt_http_clear as *const u8,
    );
    builder.symbol(
        "zeng_rt_http_register",
        runtime::zeng_rt_http_register as *const u8,
    );
    builder.symbol(
        "zeng_rt_http_serve",
        runtime::zeng_rt_http_serve as *const u8,
    );
    builder.symbol("zeng_rt_fmod", runtime::zeng_rt_fmod as *const u8);
    builder.symbol("zeng_rt_math_sqrt", runtime::zeng_rt_math_sqrt as *const u8);
    builder.symbol("zeng_rt_math_abs", runtime::zeng_rt_math_abs as *const u8);
    builder.symbol(
        "zeng_rt_math_floor",
        runtime::zeng_rt_math_floor as *const u8,
    );
    builder.symbol("zeng_rt_math_ceil", runtime::zeng_rt_math_ceil as *const u8);
    builder.symbol("zeng_rt_math_pow", runtime::zeng_rt_math_pow as *const u8);
    builder.symbol("zeng_rt_math_max", runtime::zeng_rt_math_max as *const u8);
    builder.symbol("zeng_rt_math_min", runtime::zeng_rt_math_min as *const u8);
    builder.symbol(
        "zeng_rt_fs_write_text",
        runtime::zeng_rt_fs_write_text as *const u8,
    );
    builder.symbol(
        "zeng_rt_fs_read_text",
        runtime::zeng_rt_fs_read_text as *const u8,
    );
    builder.symbol("zeng_rt_time_now", runtime::zeng_rt_time_now as *const u8);
    builder.symbol(
        "zeng_rt_struct_new",
        runtime::zeng_rt_struct_new as *const u8,
    );
    builder.symbol(
        "zeng_rt_struct_get",
        runtime::zeng_rt_struct_get as *const u8,
    );
    builder.symbol(
        "zeng_rt_struct_set",
        runtime::zeng_rt_struct_set as *const u8,
    );
    builder.symbol(
        "zeng_rt_struct_free",
        runtime::zeng_rt_struct_free as *const u8,
    );
    builder.symbol("zeng_rt_map_new", runtime::zeng_rt_map_new as *const u8);
    builder.symbol("zeng_rt_map_set", runtime::zeng_rt_map_set as *const u8);
    builder.symbol("zeng_rt_map_get", runtime::zeng_rt_map_get as *const u8);
    builder.symbol("zeng_rt_map_has", runtime::zeng_rt_map_has as *const u8);
    builder.symbol("zeng_rt_map_remove", runtime::zeng_rt_map_remove as *const u8);
    builder.symbol("zeng_rt_map_len", runtime::zeng_rt_map_len as *const u8);
    builder.symbol("zeng_rt_map_free", runtime::zeng_rt_map_free as *const u8);
    builder.symbol("zeng_rt_list_pop", runtime::zeng_rt_list_pop as *const u8);
    builder.symbol(
        "zeng_rt_list_contains",
        runtime::zeng_rt_list_contains as *const u8,
    );
    builder.symbol(
        "zeng_rt_list_clear",
        runtime::zeng_rt_list_clear as *const u8,
    );
    builder.symbol("zeng_rt_str_trim", runtime::zeng_rt_str_trim as *const u8);
    builder.symbol(
        "zeng_rt_str_replace",
        runtime::zeng_rt_str_replace as *const u8,
    );
    builder.symbol(
        "zeng_rt_str_starts_with",
        runtime::zeng_rt_str_starts_with as *const u8,
    );
    builder.symbol(
        "zeng_rt_str_ends_with",
        runtime::zeng_rt_str_ends_with as *const u8,
    );
    builder.symbol("zeng_rt_math_fact", runtime::zeng_rt_math_fact as *const u8);
    builder.symbol("zeng_rt_math_comb", runtime::zeng_rt_math_comb as *const u8);
    builder.symbol("zeng_rt_math_perm", runtime::zeng_rt_math_perm as *const u8);
    builder.symbol("zeng_rt_math_gcd", runtime::zeng_rt_math_gcd as *const u8);
    builder.symbol("zeng_rt_math_lcm", runtime::zeng_rt_math_lcm as *const u8);
    builder.symbol("zeng_rt_math_clamp", runtime::zeng_rt_math_clamp as *const u8);
    builder.symbol("zeng_rt_math_lerp", runtime::zeng_rt_math_lerp as *const u8);
    builder.symbol("zeng_rt_math_deg", runtime::zeng_rt_math_deg as *const u8);
    builder.symbol("zeng_rt_math_rad", runtime::zeng_rt_math_rad as *const u8);
    builder.symbol("zeng_rt_math_sin", runtime::zeng_rt_math_sin as *const u8);
    builder.symbol("zeng_rt_math_cos", runtime::zeng_rt_math_cos as *const u8);
    builder.symbol("zeng_rt_math_tan", runtime::zeng_rt_math_tan as *const u8);
    builder.symbol("zeng_rt_math_asin", runtime::zeng_rt_math_asin as *const u8);
    builder.symbol("zeng_rt_math_acos", runtime::zeng_rt_math_acos as *const u8);
    builder.symbol("zeng_rt_math_atan", runtime::zeng_rt_math_atan as *const u8);
    builder.symbol("zeng_rt_math_atan2", runtime::zeng_rt_math_atan2 as *const u8);
    builder.symbol("zeng_rt_math_log", runtime::zeng_rt_math_log as *const u8);
    builder.symbol("zeng_rt_math_ln", runtime::zeng_rt_math_ln as *const u8);
    builder.symbol("zeng_rt_math_log2", runtime::zeng_rt_math_log2 as *const u8);
    builder.symbol("zeng_rt_math_exp", runtime::zeng_rt_math_exp as *const u8);
    builder.symbol("zeng_rt_math_round", runtime::zeng_rt_math_round as *const u8);
    builder.symbol("zeng_rt_math_sign", runtime::zeng_rt_math_sign as *const u8);
    builder.symbol("zeng_rt_stat_sum", runtime::zeng_rt_stat_sum as *const u8);
    builder.symbol("zeng_rt_stat_mean", runtime::zeng_rt_stat_mean as *const u8);
    builder.symbol("zeng_rt_stat_median", runtime::zeng_rt_stat_median as *const u8);
    builder.symbol("zeng_rt_stat_mode", runtime::zeng_rt_stat_mode as *const u8);
    builder.symbol("zeng_rt_stat_variance", runtime::zeng_rt_stat_variance as *const u8);
    builder.symbol("zeng_rt_stat_stdev", runtime::zeng_rt_stat_stdev as *const u8);
    builder.symbol("zeng_rt_stat_min", runtime::zeng_rt_stat_min as *const u8);
    builder.symbol("zeng_rt_stat_max", runtime::zeng_rt_stat_max as *const u8);
    builder.symbol("zeng_rt_stat_range", runtime::zeng_rt_stat_range as *const u8);
    builder.symbol("zeng_rt_stat_percentile", runtime::zeng_rt_stat_percentile as *const u8);
    builder.symbol("zeng_rt_calc_diff", runtime::zeng_rt_calc_diff as *const u8);
    builder.symbol("zeng_rt_calc_diff2", runtime::zeng_rt_calc_diff2 as *const u8);
    builder.symbol("zeng_rt_calc_integrate", runtime::zeng_rt_calc_integrate as *const u8);
    builder.symbol("zeng_rt_calc_root", runtime::zeng_rt_calc_root as *const u8);
    builder.symbol("zeng_rt_calc_limit", runtime::zeng_rt_calc_limit as *const u8);
    builder.symbol("zeng_rt_sys_sleep", runtime::zeng_rt_sys_sleep as *const u8);
    builder.symbol("zeng_rt_sys_env", runtime::zeng_rt_sys_env as *const u8);
    builder.symbol("zeng_rt_sys_os", runtime::zeng_rt_sys_os as *const u8);
    builder.symbol("zeng_rt_sys_cwd", runtime::zeng_rt_sys_cwd as *const u8);
    builder.symbol("zeng_rt_fs_exists", runtime::zeng_rt_fs_exists as *const u8);
    builder.symbol("zeng_rt_fs_delete", runtime::zeng_rt_fs_delete as *const u8);
    builder.symbol("zeng_rt_fs_append_text", runtime::zeng_rt_fs_append_text as *const u8);
    builder.symbol("zeng_rt_fs_mkdir", runtime::zeng_rt_fs_mkdir as *const u8);
    builder.symbol("zeng_rt_win_get_num", crate::ext_window::zeng_rt_win_get_num as *const u8);
    builder.symbol("zeng_rt_win_set_num", crate::ext_window::zeng_rt_win_set_num as *const u8);
    builder.symbol("zeng_rt_win_get_text", crate::ext_window::zeng_rt_win_get_text as *const u8);
    builder.symbol("zeng_rt_win_set_text", crate::ext_window::zeng_rt_win_set_text as *const u8);
    builder.symbol("zeng_rt_draw_clear", crate::ext_game::zeng_rt_draw_clear as *const u8);
    builder.symbol("zeng_rt_draw_rect", crate::ext_game::zeng_rt_draw_rect as *const u8);
    builder.symbol("zeng_rt_draw_rect_outline", crate::ext_game::zeng_rt_draw_rect_outline as *const u8);
    builder.symbol("zeng_rt_draw_circle", crate::ext_game::zeng_rt_draw_circle as *const u8);
    builder.symbol("zeng_rt_draw_line", crate::ext_game::zeng_rt_draw_line as *const u8);
    builder.symbol("zeng_rt_draw_triangle", crate::ext_game::zeng_rt_draw_triangle as *const u8);
    builder.symbol("zeng_rt_hit_rect", crate::ext_game::zeng_rt_hit_rect as *const u8);
    builder.symbol("zeng_rt_hit_circle", crate::ext_game::zeng_rt_hit_circle as *const u8);
    builder.symbol("zeng_rt_key_down", crate::ext_game::zeng_rt_key_down as *const u8);
    builder.symbol("zeng_rt_mouse_x", crate::ext_game::zeng_rt_mouse_x as *const u8);
    builder.symbol("zeng_rt_mouse_y", crate::ext_game::zeng_rt_mouse_y as *const u8);
    builder.symbol("zeng_rt_mouse_down", crate::ext_game::zeng_rt_mouse_down as *const u8);
    builder.symbol("zeng_rt_camera_set", crate::ext_game::zeng_rt_camera_set as *const u8);
    builder.symbol("zeng_rt_draw3d_clear", crate::ext_game::zeng_rt_draw3d_clear as *const u8);
    builder.symbol("zeng_rt_draw3d_grid", crate::ext_game::zeng_rt_draw3d_grid as *const u8);
    builder.symbol("zeng_rt_draw3d_cube", crate::ext_game::zeng_rt_draw3d_cube as *const u8);
    builder.symbol("zeng_rt_draw3d_pyramid", crate::ext_game::zeng_rt_draw3d_pyramid as *const u8);
    builder.symbol("zeng_rt_draw3d_sphere", crate::ext_game::zeng_rt_draw3d_sphere as *const u8);
    // v0.9.0 Zscript symbols
    builder.symbol("zeng_rt_num_to_str", runtime::zeng_rt_num_to_str as *const u8);
    builder.symbol("zeng_rt_str_to_num", runtime::zeng_rt_str_to_num as *const u8);
    builder.symbol("zeng_rt_json_quote", runtime::zeng_rt_json_quote as *const u8);
    builder.symbol("zeng_rt_http_set_cors", runtime::zeng_rt_http_set_cors as *const u8);
    builder.symbol("zeng_rt_server_tls", runtime::zeng_rt_server_tls as *const u8);
    builder.symbol("zeng_rt_http_serve_tls", runtime::zeng_rt_http_serve_tls as *const u8);
    builder.symbol("zeng_rt_stage_renderer", crate::ext_game_gpu::zeng_rt_stage_renderer as *const u8);
    builder.symbol("zeng_rt_stage_gpu_active", crate::ext_game_gpu::zeng_rt_stage_gpu_active as *const u8);
    builder.symbol("zeng_rt_stage_gpu_cmd_count", crate::ext_game_gpu::zeng_rt_stage_gpu_cmd_count as *const u8);
    builder.symbol("zeng_rt_http_add_static", runtime::zeng_rt_http_add_static as *const u8);
    builder.symbol("zeng_rt_http_add_before", runtime::zeng_rt_http_add_before as *const u8);
    builder.symbol("zeng_rt_req_method", runtime::zeng_rt_req_method as *const u8);
    builder.symbol("zeng_rt_req_path", runtime::zeng_rt_req_path as *const u8);
    builder.symbol("zeng_rt_req_body", runtime::zeng_rt_req_body as *const u8);
    builder.symbol("zeng_rt_req_param", runtime::zeng_rt_req_param as *const u8);
    builder.symbol("zeng_rt_req_query", runtime::zeng_rt_req_query as *const u8);
    builder.symbol("zeng_rt_req_query_or", runtime::zeng_rt_req_query_or as *const u8);
    builder.symbol("zeng_rt_req_header", runtime::zeng_rt_req_header as *const u8);
    builder.symbol("zeng_rt_req_cookie", runtime::zeng_rt_req_cookie as *const u8);
    builder.symbol("zeng_rt_req_json", runtime::zeng_rt_req_json as *const u8);
    builder.symbol("zeng_rt_req_json_or", runtime::zeng_rt_req_json_or as *const u8);
    builder.symbol("zeng_rt_res_status", runtime::zeng_rt_res_status as *const u8);
    builder.symbol("zeng_rt_res_header", runtime::zeng_rt_res_header as *const u8);
    builder.symbol("zeng_rt_res_cookie", runtime::zeng_rt_res_cookie as *const u8);
    builder.symbol("zeng_rt_res_ok", runtime::zeng_rt_res_ok as *const u8);
    builder.symbol("zeng_rt_res_html", runtime::zeng_rt_res_html as *const u8);
    builder.symbol("zeng_rt_res_json", runtime::zeng_rt_res_json as *const u8);
    builder.symbol("zeng_rt_res_file", runtime::zeng_rt_res_file as *const u8);
    builder.symbol("zeng_rt_res_redirect", runtime::zeng_rt_res_redirect as *const u8);
    builder.symbol("zeng_rt_res_error", runtime::zeng_rt_res_error as *const u8);
    builder.symbol("zeng_rt_store_set", runtime::zeng_rt_store_set as *const u8);
    builder.symbol("zeng_rt_store_get", runtime::zeng_rt_store_get as *const u8);
    builder.symbol("zeng_rt_store_get_or", runtime::zeng_rt_store_get_or as *const u8);
    builder.symbol("zeng_rt_store_has", runtime::zeng_rt_store_has as *const u8);
    builder.symbol("zeng_rt_store_del", runtime::zeng_rt_store_del as *const u8);
    builder.symbol("zeng_rt_store_inc", runtime::zeng_rt_store_inc as *const u8);
    builder.symbol("zeng_rt_store_dec", runtime::zeng_rt_store_dec as *const u8);
    builder.symbol("zeng_rt_store_push", runtime::zeng_rt_store_push as *const u8);
    builder.symbol("zeng_rt_store_all_json", runtime::zeng_rt_store_all_json as *const u8);
    builder.symbol("zeng_rt_store_count", runtime::zeng_rt_store_count as *const u8);
    builder.symbol("zeng_rt_store_remove_at", runtime::zeng_rt_store_remove_at as *const u8);
    builder.symbol("zeng_rt_store_clear", runtime::zeng_rt_store_clear as *const u8);
    builder.symbol("zeng_rt_store_save", runtime::zeng_rt_store_save as *const u8);
    builder.symbol("zeng_rt_store_load", runtime::zeng_rt_store_load as *const u8);
    // v0.10.0 symbols
    builder.symbol("zeng_rt_throw", crate::stdlib_v10::zeng_rt_throw as *const u8);
    builder.symbol("zeng_rt_has_err", crate::stdlib_v10::zeng_rt_has_err as *const u8);
    builder.symbol("zeng_rt_take_err", crate::stdlib_v10::zeng_rt_take_err as *const u8);
    builder.symbol("zeng_rt_clear_err", crate::stdlib_v10::zeng_rt_clear_err as *const u8);
    builder.symbol("zeng_rt_timer_spawn", crate::stdlib_v10::zeng_rt_timer_spawn as *const u8);
    builder.symbol("zeng_rt_req_form", runtime::zeng_rt_req_form as *const u8);
    builder.symbol("zeng_rt_math_cbrt", crate::stdlib_v10::zeng_rt_math_cbrt as *const u8);
    builder.symbol("zeng_rt_math_hypot", crate::stdlib_v10::zeng_rt_math_hypot as *const u8);
    builder.symbol("zeng_rt_math_sinh", crate::stdlib_v10::zeng_rt_math_sinh as *const u8);
    builder.symbol("zeng_rt_math_cosh", crate::stdlib_v10::zeng_rt_math_cosh as *const u8);
    builder.symbol("zeng_rt_math_tanh", crate::stdlib_v10::zeng_rt_math_tanh as *const u8);
    builder.symbol("zeng_rt_math_trunc", crate::stdlib_v10::zeng_rt_math_trunc as *const u8);
    builder.symbol("zeng_rt_str_slice", crate::stdlib_v10::zeng_rt_str_slice as *const u8);
    builder.symbol("zeng_rt_str_index_of", crate::stdlib_v10::zeng_rt_str_index_of as *const u8);
    builder.symbol("zeng_rt_str_last_index_of", crate::stdlib_v10::zeng_rt_str_last_index_of as *const u8);
    builder.symbol("zeng_rt_str_repeat", crate::stdlib_v10::zeng_rt_str_repeat as *const u8);
    builder.symbol("zeng_rt_str_pad_start", crate::stdlib_v10::zeng_rt_str_pad_start as *const u8);
    builder.symbol("zeng_rt_str_pad_end", crate::stdlib_v10::zeng_rt_str_pad_end as *const u8);
    builder.symbol("zeng_rt_str_char_at", crate::stdlib_v10::zeng_rt_str_char_at as *const u8);
    builder.symbol("zeng_rt_str_replace_all", crate::stdlib_v10::zeng_rt_str_replace_all as *const u8);
    builder.symbol("zeng_rt_str_split", crate::stdlib_v10::zeng_rt_str_split as *const u8);
    builder.symbol("zeng_rt_list_sort", crate::stdlib_v10::zeng_rt_list_sort as *const u8);
    builder.symbol("zeng_rt_list_reverse", crate::stdlib_v10::zeng_rt_list_reverse as *const u8);
    builder.symbol("zeng_rt_list_slice", crate::stdlib_v10::zeng_rt_list_slice as *const u8);
    builder.symbol("zeng_rt_list_index_of", crate::stdlib_v10::zeng_rt_list_index_of as *const u8);
    builder.symbol("zeng_rt_list_shift", crate::stdlib_v10::zeng_rt_list_shift as *const u8);
    builder.symbol("zeng_rt_list_unshift", crate::stdlib_v10::zeng_rt_list_unshift as *const u8);
    builder.symbol("zeng_rt_list_reserve", runtime::zeng_rt_list_reserve as *const u8);
    builder.symbol("zeng_rt_list_first", crate::stdlib_v10::zeng_rt_list_first as *const u8);
    builder.symbol("zeng_rt_list_last", crate::stdlib_v10::zeng_rt_list_last as *const u8);
    builder.symbol("zeng_rt_list_join", crate::stdlib_v10::zeng_rt_list_join as *const u8);
    builder.symbol("zeng_rt_list_map", crate::stdlib_v10::zeng_rt_list_map as *const u8);
    builder.symbol("zeng_rt_list_filter", crate::stdlib_v10::zeng_rt_list_filter as *const u8);
    builder.symbol("zeng_rt_list_reduce", crate::stdlib_v10::zeng_rt_list_reduce as *const u8);
    builder.symbol("zeng_rt_list_find", crate::stdlib_v10::zeng_rt_list_find as *const u8);
    builder.symbol("zeng_rt_list_some", crate::stdlib_v10::zeng_rt_list_some as *const u8);
    builder.symbol("zeng_rt_list_every", crate::stdlib_v10::zeng_rt_list_every as *const u8);
    builder.symbol("zeng_rt_slist_new", crate::stdlib_v10::zeng_rt_slist_new as *const u8);
    builder.symbol("zeng_rt_slist_add", crate::stdlib_v10::zeng_rt_slist_add as *const u8);
    builder.symbol("zeng_rt_slist_pop", crate::stdlib_v10::zeng_rt_slist_pop as *const u8);
    builder.symbol("zeng_rt_slist_len", crate::stdlib_v10::zeng_rt_slist_len as *const u8);
    builder.symbol("zeng_rt_slist_get", crate::stdlib_v10::zeng_rt_slist_get as *const u8);
    builder.symbol("zeng_rt_slist_set", crate::stdlib_v10::zeng_rt_slist_set as *const u8);
    builder.symbol("zeng_rt_slist_contains", crate::stdlib_v10::zeng_rt_slist_contains as *const u8);
    builder.symbol("zeng_rt_slist_index_of", crate::stdlib_v10::zeng_rt_slist_index_of as *const u8);
    builder.symbol("zeng_rt_slist_reverse", crate::stdlib_v10::zeng_rt_slist_reverse as *const u8);
    builder.symbol("zeng_rt_slist_sort", crate::stdlib_v10::zeng_rt_slist_sort as *const u8);
    builder.symbol("zeng_rt_slist_join", crate::stdlib_v10::zeng_rt_slist_join as *const u8);
    builder.symbol("zeng_rt_slist_clear", crate::stdlib_v10::zeng_rt_slist_clear as *const u8);
    builder.symbol("zeng_rt_slist_free", crate::stdlib_v10::zeng_rt_slist_free as *const u8);
    builder.symbol("zeng_rt_map_clear", crate::stdlib_v10::zeng_rt_map_clear as *const u8);
    builder.symbol("zeng_rt_regex_test", crate::stdlib_v10::zeng_rt_regex_test as *const u8);
    builder.symbol("zeng_rt_regex_find", crate::stdlib_v10::zeng_rt_regex_find as *const u8);
    builder.symbol("zeng_rt_regex_replace", crate::stdlib_v10::zeng_rt_regex_replace as *const u8);
    builder.symbol("zeng_rt_regex_count", crate::stdlib_v10::zeng_rt_regex_count as *const u8);
    builder.symbol("zeng_rt_crypto_uuid", crate::stdlib_v10::zeng_rt_crypto_uuid as *const u8);
    builder.symbol("zeng_rt_crypto_sha256", crate::stdlib_v10::zeng_rt_crypto_sha256 as *const u8);
    builder.symbol("zeng_rt_crypto_hmac", crate::stdlib_v10::zeng_rt_crypto_hmac as *const u8);
    builder.symbol("zeng_rt_crypto_token", crate::stdlib_v10::zeng_rt_crypto_token as *const u8);
    builder.symbol("zeng_rt_crypto_b64_enc", crate::stdlib_v10::zeng_rt_crypto_b64_enc as *const u8);
    builder.symbol("zeng_rt_crypto_b64_dec", crate::stdlib_v10::zeng_rt_crypto_b64_dec as *const u8);
    builder.symbol("zeng_rt_auth_sign", crate::stdlib_v10::zeng_rt_auth_sign as *const u8);
    builder.symbol("zeng_rt_auth_verify", crate::stdlib_v10::zeng_rt_auth_verify as *const u8);
    builder.symbol("zeng_rt_auth_hash_pw", crate::stdlib_v10::zeng_rt_auth_hash_pw as *const u8);
    builder.symbol("zeng_rt_auth_verify_pw", crate::stdlib_v10::zeng_rt_auth_verify_pw as *const u8);
    builder.symbol("zeng_rt_http_client_req", crate::stdlib_v10::zeng_rt_http_client_req as *const u8);
    builder.symbol("zeng_rt_json_get", crate::stdlib_v10::zeng_rt_json_get as *const u8);
    builder.symbol("zeng_rt_json_has", crate::stdlib_v10::zeng_rt_json_has as *const u8);
    builder.symbol("zeng_rt_json_valid", crate::stdlib_v10::zeng_rt_json_valid as *const u8);
    builder.symbol("zeng_rt_json_pretty", crate::stdlib_v10::zeng_rt_json_pretty as *const u8);
    builder.symbol("zeng_rt_time_ms", crate::stdlib_v10::zeng_rt_time_ms as *const u8);
    builder.symbol("zeng_rt_time_iso", crate::stdlib_v10::zeng_rt_time_iso as *const u8);
    builder.symbol("zeng_rt_time_year", crate::stdlib_v10::zeng_rt_time_year as *const u8);
    builder.symbol("zeng_rt_time_month", crate::stdlib_v10::zeng_rt_time_month as *const u8);
    builder.symbol("zeng_rt_time_day", crate::stdlib_v10::zeng_rt_time_day as *const u8);
    builder.symbol("zeng_rt_time_hour", crate::stdlib_v10::zeng_rt_time_hour as *const u8);
    builder.symbol("zeng_rt_time_minute", crate::stdlib_v10::zeng_rt_time_minute as *const u8);
    builder.symbol("zeng_rt_time_second", crate::stdlib_v10::zeng_rt_time_second as *const u8);
    builder.symbol("zeng_rt_time_format", crate::stdlib_v10::zeng_rt_time_format as *const u8);
    builder.symbol("zeng_rt_url_encode", crate::stdlib_v10::zeng_rt_url_encode as *const u8);
    builder.symbol("zeng_rt_url_decode", crate::stdlib_v10::zeng_rt_url_decode as *const u8);
    builder.symbol("zeng_rt_path_join", crate::stdlib_v10::zeng_rt_path_join as *const u8);
    builder.symbol("zeng_rt_path_ext", crate::stdlib_v10::zeng_rt_path_ext as *const u8);
    builder.symbol("zeng_rt_path_name", crate::stdlib_v10::zeng_rt_path_name as *const u8);
    builder.symbol("zeng_rt_path_dir", crate::stdlib_v10::zeng_rt_path_dir as *const u8);
    builder.symbol("zeng_rt_log_info", crate::stdlib_v10::zeng_rt_log_info as *const u8);
    builder.symbol("zeng_rt_log_warn", crate::stdlib_v10::zeng_rt_log_warn as *const u8);
    builder.symbol("zeng_rt_log_error", crate::stdlib_v10::zeng_rt_log_error as *const u8);
    builder.symbol("zeng_rt_draw3d_line", crate::ext_game::zeng_rt_draw3d_line as *const u8);
    // v0.11.0 app.windows symbols
    builder.symbol("zeng_rt_math_norm_pdf", crate::stdlib_v10::zeng_rt_math_norm_pdf as *const u8);
    builder.symbol("zeng_rt_math_norm_cdf", crate::stdlib_v10::zeng_rt_math_norm_cdf as *const u8);
    builder.symbol("zeng_rt_stat_cov", crate::stdlib_v10::zeng_rt_stat_cov as *const u8);
    builder.symbol("zeng_rt_stat_corr", crate::stdlib_v10::zeng_rt_stat_corr as *const u8);
    builder.symbol("zeng_rt_stat_linreg_slope", crate::stdlib_v10::zeng_rt_stat_linreg_slope as *const u8);
    builder.symbol("zeng_rt_stat_linreg_intercept", crate::stdlib_v10::zeng_rt_stat_linreg_intercept as *const u8);
    builder.symbol("zeng_rt_stat_zscore", crate::stdlib_v10::zeng_rt_stat_zscore as *const u8);
    builder.symbol("zeng_rt_stat_rms", crate::stdlib_v10::zeng_rt_stat_rms as *const u8);
    builder.symbol("zeng_rt_calc_simpson", crate::stdlib_v10::zeng_rt_calc_simpson as *const u8);
    builder.symbol("zeng_rt_calc_bisect", crate::stdlib_v10::zeng_rt_calc_bisect as *const u8);
    builder.symbol("zeng_rt_vec_len2", crate::stdlib_v10::zeng_rt_vec_len2 as *const u8);
    builder.symbol("zeng_rt_vec_len3", crate::stdlib_v10::zeng_rt_vec_len3 as *const u8);
    builder.symbol("zeng_rt_vec_dot2", crate::stdlib_v10::zeng_rt_vec_dot2 as *const u8);
    builder.symbol("zeng_rt_vec_dot3", crate::stdlib_v10::zeng_rt_vec_dot3 as *const u8);
    builder.symbol("zeng_rt_vec_dist2", crate::stdlib_v10::zeng_rt_vec_dist2 as *const u8);
    builder.symbol("zeng_rt_vec_dist3", crate::stdlib_v10::zeng_rt_vec_dist3 as *const u8);
    builder.symbol("zeng_rt_vec_angle2", crate::stdlib_v10::zeng_rt_vec_angle2 as *const u8);
    builder.symbol("zeng_rt_sys_exec", crate::stdlib_v10::zeng_rt_sys_exec as *const u8);
    builder.symbol("zeng_rt_sys_argc", crate::stdlib_v10::zeng_rt_sys_argc as *const u8);
    builder.symbol("zeng_rt_sys_arg", crate::stdlib_v10::zeng_rt_sys_arg as *const u8);
    builder.symbol("zeng_rt_sys_exec_code", crate::stdlib_v10::zeng_rt_sys_exec_code as *const u8);
    builder.symbol("zeng_rt_ffi_open", crate::stdlib_ffi::zeng_rt_ffi_open as *const u8);
    builder.symbol("zeng_rt_ffi_close", crate::stdlib_ffi::zeng_rt_ffi_close as *const u8);
    builder.symbol("zeng_rt_ffi_sym", crate::stdlib_ffi::zeng_rt_ffi_sym as *const u8);
    builder.symbol("zeng_rt_ffi_alloc", crate::stdlib_ffi::zeng_rt_ffi_alloc as *const u8);
    builder.symbol("zeng_rt_ffi_free", crate::stdlib_ffi::zeng_rt_ffi_free as *const u8);
    builder.symbol("zeng_rt_ffi_read_text", crate::stdlib_ffi::zeng_rt_ffi_read_text as *const u8);
    builder.symbol("zeng_rt_ffi_write_text", crate::stdlib_ffi::zeng_rt_ffi_write_text as *const u8);
    builder.symbol("zeng_rt_ffi_call_num", crate::stdlib_ffi::zeng_rt_ffi_call_num as *const u8);
    builder.symbol("zeng_rt_ffi_call_text", crate::stdlib_ffi::zeng_rt_ffi_call_text as *const u8);
    builder.symbol("zeng_rt_fs_list_dir", crate::stdlib_v10::zeng_rt_fs_list_dir as *const u8);
    // M2 runtime symbols
    builder.symbol("zeng_rt_struct_get_ptr", runtime::zeng_rt_struct_get_ptr as *const u8);
    builder.symbol("zeng_rt_struct_set_ptr", runtime::zeng_rt_struct_set_ptr as *const u8);
    builder.symbol("zeng_rt_plist_new", runtime::zeng_rt_plist_new as *const u8);
    builder.symbol("zeng_rt_plist_add", runtime::zeng_rt_plist_add as *const u8);
    builder.symbol("zeng_rt_plist_get", runtime::zeng_rt_plist_get as *const u8);
    builder.symbol("zeng_rt_plist_set", runtime::zeng_rt_plist_set as *const u8);
    builder.symbol("zeng_rt_plist_pop", runtime::zeng_rt_plist_pop as *const u8);
    builder.symbol("zeng_rt_plist_len", runtime::zeng_rt_plist_len as *const u8);
    builder.symbol("zeng_rt_plist_clear", runtime::zeng_rt_plist_clear as *const u8);
    builder.symbol("zeng_rt_plist_free", runtime::zeng_rt_plist_free as *const u8);
    builder.symbol("zeng_rt_pmap_new", runtime::zeng_rt_pmap_new as *const u8);
    builder.symbol("zeng_rt_pmap_set", runtime::zeng_rt_pmap_set as *const u8);
    builder.symbol("zeng_rt_pmap_get", runtime::zeng_rt_pmap_get as *const u8);
    builder.symbol("zeng_rt_pmap_has", runtime::zeng_rt_pmap_has as *const u8);
    builder.symbol("zeng_rt_pmap_remove", runtime::zeng_rt_pmap_remove as *const u8);
    builder.symbol("zeng_rt_pmap_len", runtime::zeng_rt_pmap_len as *const u8);
    builder.symbol("zeng_rt_pmap_clear", runtime::zeng_rt_pmap_clear as *const u8);
    builder.symbol("zeng_rt_pmap_keys", runtime::zeng_rt_pmap_keys as *const u8);
    builder.symbol("zeng_rt_pmap_free", runtime::zeng_rt_pmap_free as *const u8);
    builder.symbol("zeng_rt_map_keys", runtime::zeng_rt_map_keys as *const u8);
    builder.symbol("zeng_rt_enum_new", runtime::zeng_rt_enum_new as *const u8);
    builder.symbol("zeng_rt_enum_tag", runtime::zeng_rt_enum_tag as *const u8);
    builder.symbol("zeng_rt_enum_set_f64", runtime::zeng_rt_enum_set_f64 as *const u8);
    builder.symbol("zeng_rt_enum_get_f64", runtime::zeng_rt_enum_get_f64 as *const u8);
    builder.symbol("zeng_rt_enum_set_ptr", runtime::zeng_rt_enum_set_ptr as *const u8);
    builder.symbol("zeng_rt_enum_get_ptr", runtime::zeng_rt_enum_get_ptr as *const u8);
    builder.symbol("zeng_rt_enum_free", runtime::zeng_rt_enum_free as *const u8);
    builder.symbol("zeng_rt_closure_new", runtime::zeng_rt_closure_new as *const u8);
    builder.symbol("zeng_rt_closure_fn", runtime::zeng_rt_closure_fn as *const u8);
    builder.symbol("zeng_rt_closure_env_set_f64", runtime::zeng_rt_closure_env_set_f64 as *const u8);
    builder.symbol("zeng_rt_closure_env_get_f64", runtime::zeng_rt_closure_env_get_f64 as *const u8);
    builder.symbol("zeng_rt_closure_env_set_ptr", runtime::zeng_rt_closure_env_set_ptr as *const u8);
    builder.symbol("zeng_rt_closure_env_get_ptr", runtime::zeng_rt_closure_env_get_ptr as *const u8);
    builder.symbol("zeng_rt_closure_free", runtime::zeng_rt_closure_free as *const u8);
    builder.symbol("zeng_rt_list_map_cl", crate::stdlib_v10::zeng_rt_list_map_cl as *const u8);
    builder.symbol("zeng_rt_list_filter_cl", crate::stdlib_v10::zeng_rt_list_filter_cl as *const u8);
    builder.symbol("zeng_rt_list_reduce_cl", crate::stdlib_v10::zeng_rt_list_reduce_cl as *const u8);
    builder.symbol("zeng_rt_list_find_cl", crate::stdlib_v10::zeng_rt_list_find_cl as *const u8);
    builder.symbol("zeng_rt_list_some_cl", crate::stdlib_v10::zeng_rt_list_some_cl as *const u8);
    builder.symbol("zeng_rt_list_every_cl", crate::stdlib_v10::zeng_rt_list_every_cl as *const u8);
    builder.symbol("zeng_rt_null_f64", runtime::zeng_rt_null_f64 as *const u8);
    builder.symbol("zeng_rt_is_null_f64", runtime::zeng_rt_is_null_f64 as *const u8);
    // M3 ARC & Stack Trace symbols
    builder.symbol("zeng_rt_arc_retain", crate::arc::zeng_rt_arc_retain as *const u8);
    builder.symbol("zeng_rt_arc_release", crate::arc::zeng_rt_arc_release as *const u8);
    builder.symbol("zeng_rt_weak_new", crate::arc::zeng_rt_weak_new as *const u8);
    builder.symbol("zeng_rt_weak_upgrade", crate::arc::zeng_rt_weak_upgrade as *const u8);
    builder.symbol("zeng_rt_weak_free", crate::arc::zeng_rt_weak_free as *const u8);
    builder.symbol("zeng_rt_arc_strong_count", crate::arc::zeng_rt_arc_strong_count as *const u8);
    builder.symbol("zeng_rt_arc_weak_count", crate::arc::zeng_rt_arc_weak_count as *const u8);
    builder.symbol("zeng_rt_arc_live_count", crate::arc::zeng_rt_arc_live_count as *const u8);
    builder.symbol("zeng_rt_trace_push", crate::arc::zeng_rt_trace_push as *const u8);
    builder.symbol("zeng_rt_trace_set_loc", crate::arc::zeng_rt_trace_set_loc as *const u8);
    builder.symbol("zeng_rt_trace_pop", crate::arc::zeng_rt_trace_pop as *const u8);
    builder.symbol("zeng_rt_trace_clear", crate::arc::zeng_rt_trace_clear as *const u8);
    builder.symbol("zeng_rt_trace_format", crate::arc::zeng_rt_trace_format as *const u8);
    builder.symbol("zeng_rt_runtime_error", crate::arc::zeng_rt_runtime_error as *const u8);
    builder.symbol("zeng_rt_runtime_error_h", crate::arc::zeng_rt_runtime_error_h as *const u8);
    builder.symbol("zeng_rt_checked_div", crate::arc::zeng_rt_checked_div as *const u8);
    builder.symbol("zeng_rt_checked_mod", crate::arc::zeng_rt_checked_mod as *const u8);
    builder.symbol("zeng_rt_check_non_null", crate::arc::zeng_rt_check_non_null as *const u8);
    builder.symbol("zeng_rt_check_uncaught_at_exit", crate::arc::zeng_rt_check_uncaught_at_exit as *const u8);
    // M5 Concurrency & Production Stdlib symbols
    builder.symbol("zeng_rt_task_spawn_f64", crate::concurrency::zeng_rt_task_spawn_f64 as *const u8);
    builder.symbol("zeng_rt_task_spawn_ptr", crate::concurrency::zeng_rt_task_spawn_ptr as *const u8);
    builder.symbol("zeng_rt_task_await_f64", crate::concurrency::zeng_rt_task_await_f64 as *const u8);
    builder.symbol("zeng_rt_task_await_ptr", crate::concurrency::zeng_rt_task_await_ptr as *const u8);
    builder.symbol("zeng_rt_chan_new", crate::concurrency::zeng_rt_chan_new as *const u8);
    builder.symbol("zeng_rt_chan_send_f64", crate::concurrency::zeng_rt_chan_send_f64 as *const u8);
    builder.symbol("zeng_rt_chan_send_ptr", crate::concurrency::zeng_rt_chan_send_ptr as *const u8);
    builder.symbol("zeng_rt_chan_recv_f64", crate::concurrency::zeng_rt_chan_recv_f64 as *const u8);
    builder.symbol("zeng_rt_chan_recv_ptr", crate::concurrency::zeng_rt_chan_recv_ptr as *const u8);
    builder.symbol("zeng_rt_chan_try_recv_f64", crate::concurrency::zeng_rt_chan_try_recv_f64 as *const u8);
    builder.symbol("zeng_rt_chan_try_recv_ptr", crate::concurrency::zeng_rt_chan_try_recv_ptr as *const u8);
    builder.symbol("zeng_rt_chan_close", crate::concurrency::zeng_rt_chan_close as *const u8);
    builder.symbol("zeng_rt_chan_free", crate::concurrency::zeng_rt_chan_free as *const u8);
    builder.symbol("zeng_rt_mutex_new_f64", crate::concurrency::zeng_rt_mutex_new_f64 as *const u8);
    builder.symbol("zeng_rt_mutex_new_ptr", crate::concurrency::zeng_rt_mutex_new_ptr as *const u8);
    builder.symbol("zeng_rt_mutex_get_f64", crate::concurrency::zeng_rt_mutex_get_f64 as *const u8);
    builder.symbol("zeng_rt_mutex_get_ptr", crate::concurrency::zeng_rt_mutex_get_ptr as *const u8);
    builder.symbol("zeng_rt_mutex_set_f64", crate::concurrency::zeng_rt_mutex_set_f64 as *const u8);
    builder.symbol("zeng_rt_mutex_set_ptr", crate::concurrency::zeng_rt_mutex_set_ptr as *const u8);
    builder.symbol("zeng_rt_mutex_update_f64", crate::concurrency::zeng_rt_mutex_update_f64 as *const u8);
    builder.symbol("zeng_rt_mutex_free", crate::concurrency::zeng_rt_mutex_free as *const u8);
    builder.symbol("zeng_rt_http_request", crate::stdlib_m5::zeng_rt_http_request as *const u8);
    builder.symbol("zeng_rt_http_last_status", crate::stdlib_m5::zeng_rt_http_last_status as *const u8);
    builder.symbol("zeng_rt_ws_connect", crate::stdlib_m5::zeng_rt_ws_connect as *const u8);
    builder.symbol("zeng_rt_ws_send", crate::stdlib_m5::zeng_rt_ws_send as *const u8);
    builder.symbol("zeng_rt_ws_recv", crate::stdlib_m5::zeng_rt_ws_recv as *const u8);
    builder.symbol("zeng_rt_ws_close", crate::stdlib_m5::zeng_rt_ws_close as *const u8);
    builder.symbol("zeng_rt_ws_start_echo_server", crate::stdlib_m5::zeng_rt_ws_start_echo_server as *const u8);
    builder.symbol("zeng_rt_db_open", crate::stdlib_m5::zeng_rt_db_open as *const u8);
    builder.symbol("zeng_rt_db_exec", crate::stdlib_m5::zeng_rt_db_exec as *const u8);
    builder.symbol("zeng_rt_db_exec_params", crate::stdlib_m5::zeng_rt_db_exec_params as *const u8);
    builder.symbol("zeng_rt_db_query_json", crate::stdlib_m5::zeng_rt_db_query_json as *const u8);
    builder.symbol("zeng_rt_db_query_params_json", crate::stdlib_m5::zeng_rt_db_query_params_json as *const u8);
    builder.symbol("zeng_rt_db_query_scalar", crate::stdlib_m5::zeng_rt_db_query_scalar as *const u8);
    builder.symbol("zeng_rt_db_query_num", crate::stdlib_m5::zeng_rt_db_query_num as *const u8);
    builder.symbol("zeng_rt_db_begin", crate::stdlib_m5::zeng_rt_db_begin as *const u8);
    builder.symbol("zeng_rt_db_commit", crate::stdlib_m5::zeng_rt_db_commit as *const u8);
    builder.symbol("zeng_rt_db_rollback", crate::stdlib_m5::zeng_rt_db_rollback as *const u8);
    builder.symbol("zeng_rt_db_close", crate::stdlib_m5::zeng_rt_db_close as *const u8);
    builder.symbol("zeng_rt_bytes_new", crate::stdlib_m5::zeng_rt_bytes_new as *const u8);
    builder.symbol("zeng_rt_bytes_from_text", crate::stdlib_m5::zeng_rt_bytes_from_text as *const u8);
    builder.symbol("zeng_rt_bytes_to_text", crate::stdlib_m5::zeng_rt_bytes_to_text as *const u8);
    builder.symbol("zeng_rt_bytes_to_hex", crate::stdlib_m5::zeng_rt_bytes_to_hex as *const u8);
    builder.symbol("zeng_rt_bytes_from_hex", crate::stdlib_m5::zeng_rt_bytes_from_hex as *const u8);
    builder.symbol("zeng_rt_bytes_read_file", crate::stdlib_m5::zeng_rt_bytes_read_file as *const u8);
    builder.symbol("zeng_rt_bytes_write_file", crate::stdlib_m5::zeng_rt_bytes_write_file as *const u8);
    builder.symbol("zeng_rt_bytes_len", crate::stdlib_m5::zeng_rt_bytes_len as *const u8);
    builder.symbol("zeng_rt_bytes_get", crate::stdlib_m5::zeng_rt_bytes_get as *const u8);
    builder.symbol("zeng_rt_bytes_set", crate::stdlib_m5::zeng_rt_bytes_set as *const u8);
    builder.symbol("zeng_rt_bytes_push", crate::stdlib_m5::zeng_rt_bytes_push as *const u8);
    builder.symbol("zeng_rt_bytes_concat", crate::stdlib_m5::zeng_rt_bytes_concat as *const u8);
    builder.symbol("zeng_rt_bytes_slice", crate::stdlib_m5::zeng_rt_bytes_slice as *const u8);
    builder.symbol("zeng_rt_bytes_free", crate::stdlib_m5::zeng_rt_bytes_free as *const u8);
    builder.symbol("zeng_rt_fs_open_read", crate::stdlib_m5::zeng_rt_fs_open_read as *const u8);
    builder.symbol("zeng_rt_fs_open_write", crate::stdlib_m5::zeng_rt_fs_open_write as *const u8);
    builder.symbol("zeng_rt_fs_read_chunk", crate::stdlib_m5::zeng_rt_fs_read_chunk as *const u8);
    builder.symbol("zeng_rt_fs_write_chunk", crate::stdlib_m5::zeng_rt_fs_write_chunk as *const u8);
    builder.symbol("zeng_rt_fs_close", crate::stdlib_m5::zeng_rt_fs_close as *const u8);
    builder.symbol("zeng_rt_csv_parse_json", crate::stdlib_m5::zeng_rt_csv_parse_json as *const u8);
    builder.symbol("zeng_rt_csv_row_count", crate::stdlib_m5::zeng_rt_csv_row_count as *const u8);
    builder.symbol("zeng_rt_csv_read_file_json", crate::stdlib_m5::zeng_rt_csv_read_file_json as *const u8);
    builder.symbol("zeng_rt_toml_get", crate::stdlib_m5::zeng_rt_toml_get as *const u8);
    builder.symbol("zeng_rt_toml_to_json", crate::stdlib_m5::zeng_rt_toml_to_json as *const u8);
    builder.symbol("zeng_rt_zip_create", crate::stdlib_m5::zeng_rt_zip_create as *const u8);
    builder.symbol("zeng_rt_zip_add_text", crate::stdlib_m5::zeng_rt_zip_add_text as *const u8);
    builder.symbol("zeng_rt_zip_read_text", crate::stdlib_m5::zeng_rt_zip_read_text as *const u8);
    builder.symbol("zeng_rt_zip_list", crate::stdlib_m5::zeng_rt_zip_list as *const u8);
    builder.symbol("zeng_rt_process_run", crate::stdlib_m5::zeng_rt_process_run as *const u8);
    builder.symbol("zeng_rt_process_pid", crate::stdlib_m5::zeng_rt_process_pid as *const u8);
    builder.symbol("zeng_rt_process_exit", crate::stdlib_m5::zeng_rt_process_exit as *const u8);
    builder.symbol("zeng_rt_win_set_bool", crate::ext_window::zeng_rt_win_set_bool as *const u8);
    builder.symbol("zeng_rt_win_get_bool", crate::ext_window::zeng_rt_win_get_bool as *const u8);
    builder.symbol("zeng_rt_win_list_push", crate::ext_window::zeng_rt_win_list_push as *const u8);
    builder.symbol("zeng_rt_win_set_slist", crate::ext_window::zeng_rt_win_set_slist as *const u8);
    builder.symbol("zeng_rt_win_slist_push", crate::ext_window::zeng_rt_win_slist_push as *const u8);
    builder.symbol("zeng_rt_win_slist_clear", crate::ext_window::zeng_rt_win_slist_clear as *const u8);
    builder.symbol("zeng_rt_win_slist_len", crate::ext_window::zeng_rt_win_slist_len as *const u8);
    builder.symbol("zeng_rt_dialog_open_file", crate::ext_window::zeng_rt_dialog_open_file as *const u8);
    builder.symbol("zeng_rt_dialog_save_file", crate::ext_window::zeng_rt_dialog_save_file as *const u8);
    builder.symbol("zeng_rt_dialog_message", crate::ext_window::zeng_rt_dialog_message as *const u8);
    builder.symbol("zeng_rt_clipboard_get", crate::ext_window::zeng_rt_clipboard_get as *const u8);
    builder.symbol("zeng_rt_clipboard_set", crate::ext_window::zeng_rt_clipboard_set as *const u8);
    builder.symbol("zeng_rt_texture_load", crate::ext_game_assets::zeng_rt_texture_load as *const u8);
    builder.symbol("zeng_rt_texture_create_checker", crate::ext_game_assets::zeng_rt_texture_create_checker as *const u8);
    builder.symbol("zeng_rt_texture_width", crate::ext_game_assets::zeng_rt_texture_width as *const u8);
    builder.symbol("zeng_rt_texture_height", crate::ext_game_assets::zeng_rt_texture_height as *const u8);
    builder.symbol("zeng_rt_draw_sprite", crate::ext_game_assets::zeng_rt_draw_sprite as *const u8);
    builder.symbol("zeng_rt_draw_sprite_region", crate::ext_game_assets::zeng_rt_draw_sprite_region as *const u8);
    builder.symbol("zeng_rt_audio_play", crate::ext_game_assets::zeng_rt_audio_play as *const u8);
    builder.symbol("zeng_rt_audio_play_bgm", crate::ext_game_assets::zeng_rt_audio_play_bgm as *const u8);
    builder.symbol("zeng_rt_audio_stop", crate::ext_game_assets::zeng_rt_audio_stop as *const u8);
    builder.symbol("zeng_rt_audio_tone", crate::ext_game_assets::zeng_rt_audio_tone as *const u8);
    builder.symbol("zeng_rt_model_load", crate::ext_game_assets::zeng_rt_model_load as *const u8);
    builder.symbol("zeng_rt_model_vertex_count", crate::ext_game_assets::zeng_rt_model_vertex_count as *const u8);
    builder.symbol("zeng_rt_model_triangle_count", crate::ext_game_assets::zeng_rt_model_triangle_count as *const u8);
    builder.symbol("zeng_rt_draw_shadow_enable", crate::ext_game_assets::zeng_rt_draw_shadow_enable as *const u8);
    builder.symbol("zeng_rt_draw_shadow_plane", crate::ext_game_assets::zeng_rt_draw_shadow_plane as *const u8);
    builder.symbol("zeng_rt_stage_culled_count", crate::ext_game_assets::zeng_rt_stage_culled_count as *const u8);
    builder.symbol("zeng_rt_stage_drawn_triangles", crate::ext_game_assets::zeng_rt_stage_drawn_triangles as *const u8);
    builder.symbol("zeng_rt_draw_model", crate::ext_game_assets::zeng_rt_draw_model as *const u8);
    builder.symbol("zeng_rt_draw_model_textured", crate::ext_game_assets::zeng_rt_draw_model_textured as *const u8);
    builder.symbol("zeng_rt_draw_box_textured", crate::ext_game_assets::zeng_rt_draw_box_textured as *const u8);
    builder.symbol("zeng_rt_win_list_clear", crate::ext_window::zeng_rt_win_list_clear as *const u8);
    builder.symbol("zeng_rt_win_list_len", crate::ext_window::zeng_rt_win_list_len as *const u8);
    builder.symbol("zeng_rt_draw_text", crate::ext_game::zeng_rt_draw_text as *const u8);
    builder.symbol("zeng_rt_draw_circle_outline", crate::ext_game::zeng_rt_draw_circle_outline as *const u8);
    builder.symbol("zeng_rt_draw_round_rect", crate::ext_game::zeng_rt_draw_round_rect as *const u8);
    builder.symbol("zeng_rt_draw_ellipse", crate::ext_game::zeng_rt_draw_ellipse as *const u8);
    builder.symbol("zeng_rt_draw_pixel", crate::ext_game::zeng_rt_draw_pixel as *const u8);
    builder.symbol("zeng_rt_key_pressed", crate::ext_game::zeng_rt_key_pressed as *const u8);
    builder.symbol("zeng_rt_key_released", crate::ext_game::zeng_rt_key_released as *const u8);
    builder.symbol("zeng_rt_mouse_clicked", crate::ext_game::zeng_rt_mouse_clicked as *const u8);
    builder.symbol("zeng_rt_mouse_right_down", crate::ext_game::zeng_rt_mouse_right_down as *const u8);
    builder.symbol("zeng_rt_hit_point_rect", crate::ext_game::zeng_rt_hit_point_rect as *const u8);
    builder.symbol("zeng_rt_hit_point_circle", crate::ext_game::zeng_rt_hit_point_circle as *const u8);
    builder.symbol("zeng_rt_stage_width", crate::ext_game::zeng_rt_stage_width as *const u8);
    builder.symbol("zeng_rt_stage_height", crate::ext_game::zeng_rt_stage_height as *const u8);
    builder.symbol("zeng_rt_stage_fps", crate::ext_game::zeng_rt_stage_fps as *const u8);
    builder.symbol("zeng_rt_stage_time", crate::ext_game::zeng_rt_stage_time as *const u8);
    builder.symbol("zeng_rt_draw3d_box", crate::ext_game::zeng_rt_draw3d_box as *const u8);
    builder.symbol("zeng_rt_draw3d_cylinder", crate::ext_game::zeng_rt_draw3d_cylinder as *const u8);
    builder.symbol("zeng_rt_draw3d_cone", crate::ext_game::zeng_rt_draw3d_cone as *const u8);
    builder.symbol("zeng_rt_draw3d_plane", crate::ext_game::zeng_rt_draw3d_plane as *const u8);
    builder.symbol("zeng_rt_camera_look_at", crate::ext_game::zeng_rt_camera_look_at as *const u8);
    builder.symbol("zeng_rt_camera_fov", crate::ext_game::zeng_rt_camera_fov as *const u8);
    builder.symbol("zeng_rt_light_set", crate::ext_game::zeng_rt_light_set as *const u8);
    builder.symbol("zeng_rt_hit3d_box", crate::ext_game::zeng_rt_hit3d_box as *const u8);
    builder.symbol("zeng_rt_hit3d_sphere", crate::ext_game::zeng_rt_hit3d_sphere as *const u8);
    // v0.12.0 2D <-> 3D fusion bridge
    builder.symbol("zeng_rt_camera_project_x", crate::ext_game::zeng_rt_camera_project_x as *const u8);
    builder.symbol("zeng_rt_camera_project_y", crate::ext_game::zeng_rt_camera_project_y as *const u8);
    builder.symbol("zeng_rt_camera_project_visible", crate::ext_game::zeng_rt_camera_project_visible as *const u8);
    builder.symbol("zeng_rt_draw_billboard", crate::ext_game::zeng_rt_draw_billboard as *const u8);
    builder.symbol("zeng_rt_draw_label3d", crate::ext_game::zeng_rt_draw_label3d as *const u8);
    // M1 unified AOT/JIT window & game entrypoints
    builder.symbol("zeng_rt_win_reset", crate::ext_window::zeng_rt_win_reset as *const u8);
    builder.symbol("zeng_rt_win_clear_cbs", crate::ext_window::zeng_rt_win_clear_cbs as *const u8);
    builder.symbol("zeng_rt_win_register_cb", crate::ext_window::zeng_rt_win_register_cb as *const u8);
    builder.symbol("zeng_rt_win_launch_spec", crate::ext_window::zeng_rt_win_launch_spec as *const u8);
    builder.symbol("zeng_rt_game_run", crate::ext_game::zeng_rt_game_run as *const u8);

    let mut module = JITModule::new(builder);
    let main_id = compile_program(&mut module, program, "zeng_main")?;
    module
        .finalize_definitions()
        .map_err(|e| format!("Failed to finalize JIT definitions: {e}"))?;

    let code_ptr = module.get_finalized_function(main_id);
    let main_fn: extern "C" fn() -> i32 = unsafe { mem::transmute(code_ptr) };
    let exit_code = main_fn();
    Ok(exit_code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_and_check;
    use crate::runtime::run_with_io;

    fn run_src(src: &str, mock_stdin: &[&str]) -> (i32, String) {
        let prog = parse_and_check(src).expect("parse & check ok");
        let (res, out) = run_with_io(mock_stdin, || run_jit(&prog));
        (res.expect("jit run ok"), out)
    }

    #[test]
    fn jit_runs_hello_for_loop_and_utf8_print() {
        let src = r#"<!DOCTYPE app.windows>
print("你好，臻！")
for step in 1, 3, 1:
	print("step={step}")
"#;
        let (code, out) = run_src(src, &[]);
        assert_eq!(code, 0);
        assert_eq!(out, "你好，臻！\nstep=1\nstep=2\nstep=3\n");
    }

    #[test]
    fn jit_runs_user_func_and_interpolation() {
        let src = r#"<!DOCTYPE app.windows>
func add(a:num, b:num):num {
	return a + b
}
var res:num = add(3, 4)
print("結果={res}")
"#;
        let (code, out) = run_src(src, &[]);
        assert_eq!(code, 0);
        assert!(out.contains("結果=7"), "unexpected stdout: {out:?}");
    }

    #[test]
    fn jit_runs_guess_number_with_nan_guard_and_list() {
        let src = r#"<!DOCTYPE app.windows>
var rnum:num = 42
list guess:num
var temp:num
loop:
	input(placeholder = "請輸入數字：", bind = temp)
	if temp.NaN {
		print("你輸入的不是數字")
		continue
	}
	guess.add(temp)
	if temp == rnum {
		break
	}
print("答案是{rnum}，你猜了{guess.length()}次")
"#;
        let (code, out) = run_src(src, &["abc", "10", "42"]);
        assert_eq!(code, 0);
        assert!(out.contains("你輸入的不是數字"), "unexpected stdout: {out:?}");
        assert!(
            out.contains("答案是42，你猜了2次"),
            "unexpected stdout: {out:?}"
        );
    }

    #[test]
    fn jit_runs_text_vars_and_string_interpolation() {
        let src = r#"<!DOCTYPE app.windows>
var name:text = "臻"
var score:num = 100
print("歡迎，{name}！分數={score}")
"#;
        let (code, out) = run_src(src, &[]);
        assert_eq!(code, 0);
        assert_eq!(out, "歡迎，臻！分數=100\n");
    }

    #[test]
    fn jit_runs_zscript_real_http_server() {
        use std::io::{Read, Write};
        use std::net::TcpStream;
        use std::sync::mpsc;
        use std::thread;

        let src = r#"<!DOCTYPE script>
get "/api/status" (req) {
	return "ok"
}
post "/api/notes" (req):
	return "created"
"#;
        let prog = parse_and_check(src).expect("parse & check ok");
        let (port_tx, port_rx) = mpsc::channel();

        let server = thread::spawn(move || {
            runtime::with_http_test_config(port_tx, 2, || run_jit(&prog))
        });

        let port = port_rx
            .recv_timeout(std::time::Duration::from_secs(3))
            .expect("server should bind and report ephemeral port");

        let mut s1 = TcpStream::connect(("127.0.0.1", port)).expect("connect 1");
        s1.write_all(b"GET /api/status HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        let mut r1 = String::new();
        s1.read_to_string(&mut r1).unwrap();
        assert!(r1.contains("HTTP/1.1 200 OK"), "r1={r1:?}");
        assert!(r1.ends_with("ok"), "r1={r1:?}");

        let mut s2 = TcpStream::connect(("127.0.0.1", port)).expect("connect 2");
        s2.write_all(b"POST /api/notes HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        let mut r2 = String::new();
        s2.read_to_string(&mut r2).unwrap();
        assert!(r2.contains("HTTP/1.1 200 OK"), "r2={r2:?}");
        assert!(r2.ends_with("created"), "r2={r2:?}");

        let res = server.join().expect("server thread ok");
        assert_eq!(res.expect("jit server exit ok"), 0);
    }

    #[test]
    fn jit_runs_full_zscript_v09_server() {
        use std::io::{Read, Write};
        use std::net::TcpStream;
        use std::sync::mpsc;
        use std::thread;

        runtime::zeng_rt_store_reset();
        let tmp_dir = std::env::temp_dir().join("zheng_zscript_v09_test");
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let static_file = tmp_dir.join("hello.txt");
        std::fs::write(&static_file, "STATIC_OK").unwrap();
        let db_file = tmp_dir.join("store.json");
        let static_dir_s = tmp_dir.to_string_lossy().replace('\\', "/");
        let db_file_s = db_file.to_string_lossy().replace('\\', "/");

        let src = format!(
            r#"<!DOCTYPE script>
cors = true
static "/pub" -> "{static_dir_s}"

before:
	if req.path() == "/blocked" {{
		return res.error(403, "forbidden")
	}}

get "/hello/:name":
	var name:text = req.param("name")
	var role:text = req.queryOr("title", "朋友")
	var v:num = store.inc("v")
	return {{ "ok": true, "msg": "嗨 {{role}} {{name}}", "v": v }}

get "/rawjson":
	return res.json("{{\"raw\":true,\"n\":42}}")

post "/api/notes":
	var txt:text = req.json("text")
	if txt == "" {{
		return res.error(400, "missing text")
	}}
	var cnt:num = store.push("notes", txt)
	store.save("{db_file_s}")
	res.status(201)
	res.header("X-Test", "yes")
	res.cookie("user", "zheng")
	return {{ "count": cnt, "text": txt }}

get "/api/notes":
	return res.json(store.allJson("notes"))

delete "/api/notes/:idx":
	var rem:num = store.removeAt("notes", toNum(req.param("idx")))
	return {{ "remaining": rem }}

get "/me":
	return req.cookie("user")
"#
        );

        let prog = crate::parse_and_check(&src).expect("parse & check ok");
        let (port_tx, port_rx) = mpsc::channel();
        // Expect 10 requests
        let server = thread::spawn(move || {
            runtime::with_http_test_config(port_tx, 10, || run_jit(&prog))
        });

        let port = port_rx
            .recv_timeout(std::time::Duration::from_secs(3))
            .expect("ephemeral port");

        let send = |raw: &str| -> String {
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            s.write_all(raw.as_bytes()).unwrap();
            let mut resp = String::new();
            s.read_to_string(&mut resp).unwrap();
            resp
        };

        // 1. CORS OPTIONS preflight
        let r_opt = send("OPTIONS /api/notes HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
        assert!(r_opt.contains("204 No Content"), "opt={r_opt:?}");
        assert!(r_opt.contains("Access-Control-Allow-Origin: *"), "opt={r_opt:?}");

        // 2. Path param + URL-decoded query + counter + direct JSON object return
        let r_hi = send("GET /hello/Alex?title=Dev%20Pro HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
        assert!(r_hi.contains("200 OK"), "hi={r_hi:?}");
        assert!(r_hi.contains("application/json"), "hi={r_hi:?}");
        assert!(r_hi.contains("\"ok\":true"), "hi={r_hi:?}");
        assert!(r_hi.contains("嗨 Dev Pro Alex"), "hi={r_hi:?}");
        assert!(r_hi.contains("\"v\":1"), "hi={r_hi:?}");

        // 3. Raw JSON string must NOT be corrupted by interpolation
        let r_raw = send("GET /rawjson HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
        assert!(r_raw.contains("{\"raw\":true,\"n\":42}"), "raw={r_raw:?}");

        // 4. POST JSON + status 201 + header + cookie + store.push + store.save
        let body = r#"{"text":"學好 Zscript"}"#;
        let r_post = send(&format!(
            "POST /api/notes HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ));
        assert!(r_post.contains("201 Created"), "post={r_post:?}");
        assert!(r_post.contains("X-Test: yes"), "post={r_post:?}");
        assert!(r_post.contains("Set-Cookie: user=zheng"), "post={r_post:?}");
        assert!(r_post.contains("\"count\":1"), "post={r_post:?}");
        assert!(db_file.exists(), "store.json should be saved");

        // 5. GET notes list JSON
        let r_list = send("GET /api/notes HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
        assert!(r_list.contains("[\"學好 Zscript\"]"), "list={r_list:?}");

        // 6. Cookie read
        let r_me = send("GET /me HTTP/1.1\r\nHost: localhost\r\nCookie: user=zheng\r\nConnection: close\r\n\r\n");
        assert!(r_me.ends_with("zheng"), "me={r_me:?}");

        // 7. DELETE note by :idx
        let r_del = send("DELETE /api/notes/0 HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
        assert!(r_del.contains("\"remaining\":0"), "del={r_del:?}");

        // 8. Middleware before: short-circuit
        let r_blk = send("GET /blocked HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
        assert!(r_blk.contains("403 Forbidden"), "blk={r_blk:?}");
        assert!(r_blk.contains("forbidden"), "blk={r_blk:?}");

        // 9. Static file serving
        let r_st = send("GET /pub/hello.txt HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
        assert!(r_st.contains("200 OK") && r_st.ends_with("STATIC_OK"), "st={r_st:?}");

        // 10. Path traversal protection
        let r_bad = send("GET /pub/../hello.txt HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
        assert!(r_bad.contains("404 Not Found"), "bad={r_bad:?}");

        let res = server.join().expect("server thread ok");
        let _ = std::fs::remove_dir_all(&tmp_dir);
        assert_eq!(res.expect("jit exit ok"), 0);
    }

    #[test]
    fn jit_runs_v10_js_parity_features() {
        let src = r#"<!DOCTYPE app.windows>
ext math
func greet(name:text = "訪客"):text {
	return "嗨，" + name
}
print("{greet()}|{greet('小明')}")

var caught:text = ""
var fin:num = 0
try {
	throw "boom!"
	print("unreachable")
} catch err {
	caught = err
} finally {
	fin = 1
}
print("{caught}|{fin}|{typeof(fin)}|{typeof(caught)}")

# text methods & split + list:text + for-in
var parts = "c,a,b".split(",")
parts.sort()
print("{parts.join('-')}|{parts[0]}|{parts.contains('b')}|{'7'.padStart(3, '0')}|{'ab'.repeat(3)}")

# numeric list higher-order arrow functions
list nums:num = [1, 2, 3, 4, 5]
var pipe = nums.map(x => x * 2).filter(x => x >= 6)
var total:num = pipe.reduce((a, b) => a + b, 0)
var found:num = pipe.find(x => x > 6)
var has10:bool = pipe.some(x => x == 10)
var all6:bool = pipe.every(x => x >= 6)
print("{pipe.join(',')}|{total}|{found}|{has10}|{all6}")

# regex, crypto, auth (JWT + password), json, time, url, path, math
var ok_mail:bool = regex.test("^[^@]+@[^@]+\\.[^@]+$", "hi@zheng.dev")
var sha:text = crypto.sha256("abc")
var b64:text = crypto.base64Encode("hello")
var b64d:text = crypto.base64Decode(b64)
var pw_hash:text = auth.hashPassword("s3cr3t")
var pw_ok:bool = auth.verifyPassword("s3cr3t", pw_hash)
var pw_bad:bool = auth.verifyPassword("wrong", pw_hash)
var tok:text = auth.sign("{\"sub\":\"alex\"}", "k123")
var ver:text = auth.verify(tok, "k123")
var bad_ver:text = auth.verify(tok, "wrong")
var enc:text = url.encode("a b&c")
var dec:text = url.decode(enc)
print("{ok_mail}|{sha.slice(0, 8)}|{b64d}|{pw_ok}|{pw_bad}|{json.get(ver, 'sub')}|{bad_ver == ''}|{dec}|{path.ext('a/b/c.bag')}|{math.cbrt(27)}|{math.hypot(3, 4)}|{time.year() >= 2026}")
"#;
        let (code, out) = run_src(src, &[]);
        assert_eq!(code, 0);
        let lines: Vec<&str> = out.trim().lines().collect();
        assert_eq!(lines[0], "嗨，訪客|嗨，小明", "out={out:?}");
        assert_eq!(lines[1], "boom!|1|num|text", "out={out:?}");
        assert_eq!(lines[2], "a-b-c|a|1|007|ababab", "out={out:?}");
        assert_eq!(lines[3], "6,8,10|24|8|1|1", "out={out:?}");
        assert_eq!(lines[4], "1|ba7816bf|hello|1|0|alex|1|a b&c|bag|3|5|1", "out={out:?}");
    }

    #[test]
    fn jit_runs_v10_zscript_jwt_form_and_http_client() {
        use std::io::{Read, Write};
        use std::net::TcpStream;
        use std::sync::mpsc;
        use std::thread;

        runtime::zeng_rt_store_reset();
        let src = r#"<!DOCTYPE script>
const SEC:text = "jwt-sec"

post "/api/reg":
	var email:text = req.json("email")
	var pw:text = req.json("pw")
	if not regex.test("^[^@]+@[^@]+\\.[^@]+$", email) {
		return res.error(400, "bad email")
	}
	store.set("p:" + email, auth.hashPassword(pw))
	return { "ok": true }

post "/api/login":
	var email:text = req.json("email")
	var pw:text = req.json("pw")
	if not auth.verifyPassword(pw, store.get("p:" + email)) {
		return res.error(401, "nope")
	}
	return { "token": auth.sign({ "sub": email }, SEC) }

get "/api/secret":
	var p:text = auth.verify(req.header("Authorization"), SEC)
	if p == "" {
		return res.error(401, "unauth")
	}
	return { "user": json.get(p, "sub") }

post "/api/form":
	return req.form("msg")

get "/api/ping":
	return "PONG"

get "/api/self":
	var me:text = http.get(req.query("url"))
	return "got:" + me
"#;
        let prog = crate::parse_and_check(src).expect("parse & check ok");
        let (port_tx, port_rx) = mpsc::channel();
        let server = thread::spawn(move || {
            runtime::with_http_test_config(port_tx, 6, || run_jit(&prog))
        });
        let port = port_rx.recv_timeout(std::time::Duration::from_secs(3)).expect("port");
        let send = |raw: &str| -> String {
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            s.write_all(raw.as_bytes()).unwrap();
            let mut resp = String::new();
            s.read_to_string(&mut resp).unwrap();
            resp
        };

        let rb = r#"{"email":"a@b.com","pw":"123456"}"#;
        let r1 = send(&format!("POST /api/reg HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{rb}", rb.len()));
        assert!(r1.contains("\"ok\":true"), "r1={r1:?}");

        let r2 = send(&format!("POST /api/login HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{rb}", rb.len()));
        let body2 = r2.split_once("\r\n\r\n").unwrap().1;
        let token = runtime::json_get_str(body2, "token");
        assert!(token.split('.').count() == 3, "token={token:?}");

        let r3 = send(&format!("GET /api/secret HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"));
        assert!(r3.contains("\"user\":\"a@b.com\""), "r3={r3:?}");

        let fb = "msg=hello+world";
        let r4 = send(&format!("POST /api/form HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{fb}", fb.len()));
        assert!(r4.ends_with("hello world"), "r4={r4:?}");

        // Concurrent self-call via http.get proving multi-threaded server works!
        let r5 = send(&format!("GET /api/self?url=http%3A%2F%2F127.0.0.1%3A{port}%2Fapi%2Fping HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"));
        assert!(r5.ends_with("got:PONG"), "r5={r5:?}");

        let res = server.join().expect("join");
        assert_eq!(res.expect("exit 0"), 0);
    }

    #[test]
    fn jit_runs_modulo_fizzbuzz_and_math() {
        let src = r#"<!DOCTYPE app.windows>
for i in 1, 15, 1:
	if i % 15 == 0 {
		print("FB")
	} else if i % 3 == 0 {
		print("F")
	} else if i % 5 == 0 {
		print("B")
	}
print("{math.sqrt(16)},{math.abs(-7)},{math.floor(3.9)},{math.ceil(3.1)},{math.pow(2, 10)},{math.max(4, 9)},{math.min(4, 9)}")
"#;
        let (code, out) = run_src(src, &[]);
        assert_eq!(code, 0);
        assert!(out.contains("F\nB\nF\nF\nB\nF\nFB\n"), "out={out:?}");
        assert!(out.contains("4,7,3,4,1024,9,4\n"), "out={out:?}");
    }

    #[test]
    fn jit_runs_list_literal_indexing_and_for_in() {
        let src = r#"<!DOCTYPE app.windows>
list nums:num = [10, 20, 30]
nums[1] = 25
var total:num = 0
for n in nums:
	total += n
print("{nums[0]},{nums[1]},{total}")
"#;
        let (code, out) = run_src(src, &[]);
        assert_eq!(code, 0);
        assert_eq!(out, "10,25,65\n");
    }

    #[test]
    fn jit_runs_text_ops_and_methods() {
        let src = r#"<!DOCTYPE app.windows>
var a:text = "Hello"
var b:text = a + " Zheng"
var up:text = b.upper()
var lo:text = b.lower()
if b == "Hello Zheng" and b.contains("Zheng") {
	print("{up}|{lo}|{b.length()}")
}
"#;
        let (code, out) = run_src(src, &[]);
        assert_eq!(code, 0);
        assert_eq!(out, "HELLO ZHENG|hello zheng|11\n");
    }

    #[test]
    fn jit_runs_fs_read_write_and_time() {
        let tmp_path = std::env::temp_dir().join("zheng_v04_fs_test.txt");
        let path_str = tmp_path.to_string_lossy().replace('\\', "/");
        let src = format!(
            r#"<!DOCTYPE app.windows>
var p:text = "{path_str}"
var ok:num = fs.writeText(p, "你好檔案")
var loaded:text = fs.readText(p)
var ts:num = time.now()
if ok == 1 and ts > 1700000000 {{
	print("{{loaded}}")
}}
"#
        );
        let (code, out) = run_src(&src, &[]);
        let _ = std::fs::remove_file(&tmp_path);
        assert_eq!(code, 0);
        assert_eq!(out, "你好檔案\n");
    }

    #[test]
    fn jit_runs_compound_assign_pow_ternary_and_comments() {
        let src = r#"<!DOCTYPE app.windows>
/* 多行註解測試
   支援跨行說明 */
var x:num = 4
x *= 3
x /= 2
x %= 4
var p:num = 2 ** 8
var label:text = x > 0 ? 'pos' : 'neg'
var n:num = x == 2 ? 10 : 20
print("{x},{p},{label},{n}")
"#;
        let (code, out) = run_src(src, &[]);
        assert_eq!(code, 0);
        assert_eq!(out, "2,256,pos,10\n");
    }

    #[test]
    fn jit_runs_match_numeric_and_text() {
        let src = r#"<!DOCTYPE app.windows>
var code:num = 404
match code {
	200 {
		print("OK")
	}
	404 {
		print("NOT_FOUND")
	}
	else {
		print("OTHER")
	}
}
var grade:text = "A"
match grade:
	"A":
		print("優秀")
	"B":
		print("良好")
	else:
		print("普通")
"#;
        let (exit, out) = run_src(src, &[]);
        assert_eq!(exit, 0);
        assert_eq!(out, "NOT_FOUND\n優秀\n");
    }

    #[test]
    fn jit_runs_struct_type_fields_and_mutation() {
        let src = r#"<!DOCTYPE app.windows>
type Point {
	x: num,
	y: num
}
type Box:
	w: num
	h: num
var p:Point = Point(x = 3, y = 4)
p.x = 10
p.y += 6
print("{p.x},{p.y}")
"#;
        let (exit, out) = run_src(src, &[]);
        assert_eq!(exit, 0);
        assert_eq!(out, "10,10\n");
    }

    #[test]
    fn jit_runs_map_dictionary_ops() {
        let src = r#"<!DOCTYPE app.windows>
map ages:num = { "小明": 18, "小華": 20 }
ages["小美"] = 22
if ages.has("小華") {
	ages.remove("小華")
}
print("{ages['小明']},{ages['小美']},{ages.length()}")
"#;
        let (exit, out) = run_src(src, &[]);
        assert_eq!(exit, 0);
        assert_eq!(out, "18,22,2\n");
    }

    #[test]
    fn jit_runs_extended_list_and_text_methods() {
        let src = r#"<!DOCTYPE app.windows>
list xs:num = [1, 2, 3]
var last:num = xs.pop()
var has2:bool = xs.contains(2)
xs.clear()
var raw:text = "  hello world  "
var trimmed:text = raw.trim()
var replaced:text = trimmed.replace("world", "zheng")
if replaced.startsWith("hello") and replaced.endsWith("zheng") {
	print("{last},{has2},{xs.length()},{replaced}")
}
"#;
        let (exit, out) = run_src(src, &[]);
        assert_eq!(exit, 0);
        assert_eq!(out, "3,1,0,hello zheng\n");
    }

    #[test]
    fn jit_runs_complete_math_stat_and_calculus() {
        let src = r#"<!DOCTYPE app.windows>
ext math
var f:num = 5!
var c:num = math.comb(5, 2)
var p:num = math.perm(5, 2)
var g:num = math.gcd(18, 24)
var l:num = math.lcm(6, 8)
var cl:num = math.clamp(15, 0, 10)
var sn:num = math.round(math.sin(math.PI / 2))
var lne:num = math.round(math.ln(math.E))
var lg:num = math.round(math.log(100))

list data:num = [10, 20, 30, 40, 50]
var sm:num = stat.sum(data)
var mn:num = stat.mean(data)
var md:num = stat.median(data)
var rng:num = stat.range(data)
var p50:num = stat.percentile(data, 50)
var sd:num = math.round(stat.stdev(data) * 100) / 100

func square(x:num):num {
	return x ** 2
}
func shift(x:num):num {
	return x ** 2 - 4
}
var d1:num = math.round(calc.diff(square, 3) * 100) / 100
var d2:num = math.round(calc.diff2(square, 3) * 100) / 100
var it:num = math.round(calc.integrate(square, 0, 3) * 100) / 100
var rt:num = math.round(calc.root(shift, 1.5) * 100) / 100
var lm:num = math.round(calc.limit(square, 3) * 100) / 100

print("{f},{c},{p},{g},{l},{cl},{sn},{lne},{lg}")
print("{sm},{mn},{md},{rng},{p50},{sd}")
print("{d1},{d2},{it},{rt},{lm}")
"#;
        let (exit, out) = run_src(src, &[]);
        assert_eq!(exit, 0);
        assert!(out.contains("120,10,20,6,24,10,1,1,2\n"), "out={out:?}");
        assert!(out.contains("150,30,30,40,30,14.14\n"), "out={out:?}");
        assert!(out.contains("6,2,9,2,9\n"), "out={out:?}");
    }

    #[test]
    fn jit_runs_sys_and_extended_fs() {
        let tmp_path = std::env::temp_dir().join("zheng_v07_fs_ext_test.txt");
        let path_str = tmp_path.to_string_lossy().replace('\\', "/");
        let src = format!(
            r#"<!DOCTYPE app.windows>
var p:text = "{path_str}"
var w:num = fs.writeText(p, "A")
var ap:num = fs.appendText(p, "B")
var ex1:bool = fs.exists(p)
var txt:text = fs.readText(p)
var del:num = fs.delete(p)
var ex2:bool = fs.exists(p)
var osn:text = sys.os()
print("{{w}},{{ap}},{{ex1}},{{txt}},{{del}},{{ex2}},{{osn.length() > 0}}")
"#
        );
        let (exit, out) = run_src(&src, &[]);
        let _ = std::fs::remove_file(&tmp_path);
        assert_eq!(exit, 0);
        assert!(out.contains("1,1,1,AB,1,0,1\n"), "out={out:?}");
    }

    #[test]
    fn jit_runs_ext_window_headless() {
        let src = r#"<!DOCTYPE app.windows>
ext window
var name:text = "訪客"
var count:num = 0
window "測試視窗" (480 x 320):
	heading "標題 {name}"
	label "計數：{count}"
	input(placeholder = "名字", bind = name)
	checkbox "啟用" (bind = active)
	slider "音量" (min = 0, max = 100, bind = count)
	progress count
	separator
	row:
		button "+1" -> {
			count += 1
		}
		button "+5" -> {
			count += 5
		}
"#;
        crate::ext_window::set_headless_mode(true);
        let prog = parse_and_check(src).expect("parse & check ok");
        let code = run_jit(&prog).expect("headless window jit ok");
        crate::ext_window::set_headless_mode(false);
        assert_eq!(code, 0);
    }

    #[test]
    fn jit_runs_ext_game_2d_headless() {
        let src = r##"<!DOCTYPE app.windows>
ext game.2d
stage "2D 測試" (320 x 240):
	var x:num = 80
	var y:num = 120
	on start:
		x = 100
	on update(dt):
		x += 60 * dt
	on draw:
		draw.clear("#0b1020")
		draw.rect(x, y, 30, 30, "#38bdf8")
		draw.rectOutline(10, 10, 50, 50, "#ffffff")
		draw.circle(200, 120, 20, "#818cf8")
		draw.line(0, 0, 100, 100, "#34d399")
		draw.triangle(240, 200, 280, 200, 260, 160, "#fbbf24")
"##;
        crate::ext_game::set_headless_frames(Some(2));
        let prog = parse_and_check(src).expect("parse & check ok");
        let code = run_jit(&prog).expect("headless 2d game ok");
        let drawn = crate::ext_game::last_drawn_pixel_count();
        crate::ext_game::set_headless_frames(None);
        assert_eq!(code, 0);
        assert!(drawn > 500, "expected drawn 2D pixels, got {drawn}");
    }

    #[test]
    fn jit_runs_ext_game_3d_headless() {
        let src = r##"<!DOCTYPE app.windows>
ext game.3d
stage "3D 測試" (320 x 240):
	var angle:num = 0
	on start:
		angle = 0.5
	on update(dt):
		angle += dt * 1.5
	on draw:
		camera.set(0, 2.2, -6, 0, 0.2)
		draw3d.clear("#0b1020")
		draw3d.grid(6, 1, "#1e293b")
		draw3d.cube(0, 0.8, 0, 1.5, angle, "#38bdf8")
		draw3d.pyramid(2.5, 0, 1, 1.4, -angle, "#fbbf24")
		draw3d.sphere(-2.5, 1.0, 0.5, 0.8, "#818cf8")
		draw3d.line(-3, 0, 0, 3, 0, 0, "#34d399")
"##;
        crate::ext_game::set_headless_frames(Some(2));
        let prog = parse_and_check(src).expect("parse & check ok");
        let code = run_jit(&prog).expect("headless 3d game ok");
        let drawn = crate::ext_game::last_drawn_pixel_count();
        crate::ext_game::set_headless_frames(None);
        assert_eq!(code, 0);
        assert!(drawn > 500, "expected drawn 3D pixels, got {drawn}");
    }

    #[test]
    fn jit_runs_use_and_extend_struct_methods() {
        let root = std::env::temp_dir().join("zheng_v11_use_extend_test");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("mods")).unwrap();
        std::fs::write(
            root.join("mods/vec2.bag"),
            r#"ext math
type Vec2 {
	x:num
	y:num
}
extend Vec2:
	func len():num {
		return vec.len2(this.x, this.y)
	}
	func dot(ox:num, oy:num):num {
		return vec.dot2(this.x, this.y, ox, oy)
	}
	func tag(prefix:text):text {
		return "{prefix}:({this.x},{this.y})"
	}
func doubleIt(n:num):num {
	return n * 2
}
"#,
        )
        .unwrap();
        let main_src = r#"<!DOCTYPE app.windows>
use "mods/vec2.bag"
var v:Vec2 = Vec2(x = 3, y = 4)
print("{v.len()},{v.dot(2, 5)},{v.tag('V')},{doubleIt(v.len())}")
"#;
        let (prog, _) = crate::parse_and_check_with_base(main_src, Some(&root)).expect("parse with use ok");
        let (res, out) = run_with_io(&[], || run_jit(&prog));
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(res.expect("jit ok"), 0);
        assert_eq!(out, "5,26,V:(3,4),10\n");
    }

    #[test]
    fn jit_runs_v11_math_stat_calc_vec_sys_fs() {
        let src = r#"<!DOCTYPE app.windows>
ext math
list xs:num = [1, 2, 3, 4, 5]
list ys:num = [3, 5, 7, 9, 11]
func sq(x:num):num { return x ** 2 }
func rt(x:num):num { return x ** 2 - 9 }
var pdf:num = math.round(math.normPdf(0, 0, 1) * 1000)
var cdf:num = math.round(math.normCdf(1.96, 0, 1) * 1000)
var cv:num = stat.cov(xs, ys)
var cr:num = math.round(stat.corr(xs, ys) * 100)
var sl:num = stat.linregSlope(xs, ys)
var ic:num = stat.linregIntercept(xs, ys)
var zs:num = math.round(stat.zscore(xs, 5) * 100)
var rm:num = math.round(stat.rms(xs) * 100)
var si:num = math.round(calc.simpson(sq, 0, 3, 100) * 100)
var bi:num = math.round(calc.bisect(rt, 0, 5) * 100)
var vl:num = vec.len3(2, 3, 6)
var vd:num = vec.dot3(1, 2, 3, 4, 5, 6)
var di:num = vec.dist2(0, 0, 3, 4)
var an:num = math.round(math.deg(vec.angle2(1, 1)))
var entries = fs.listDir("examples")
var ec:text = sys.exec("echo ZHENG_OK")
print("{pdf},{cdf},{cv},{cr},{sl},{ic},{zs},{rm},{si},{bi},{vl},{vd},{di},{an},{ec}")
print("{entries.length() > 0}")
"#;
        let (code, out) = run_src(src, &[]);
        assert_eq!(code, 0);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], "399,975,4,100,2,1,141,332,900,300,7,32,5,45,ZHENG_OK");
        assert_eq!(lines[1], "1");
    }

    #[test]
    fn jit_runs_v11_ext_window_full_widgets_headless() {
        let src = r#"<!DOCTYPE app.windows>
ext window
var count:num = 20
var active:bool = true
var mode:text = "均衡"
var tab:text = "主頁"
var themeMode:text = "dark"
var note:text = "hello"
list history:num = [10, 20]
func addTen(v:num):num { return v + 10 }
window "V11 GUI" (600 x 500):
	theme = "dark"
	badge "MODE:{mode}"
	spacer(4)
	tabs(bind = tab):
		tab "主頁":
			card "數值":
				label "count={count}"
				chart "趨勢" (data = history)
				row:
					button "+10" -> {
						count = addTen(count)
						history.add(count)
					}
					button "reset" -> {
						history.clear()
						history.add(count)
					}
			if active:
				code "ON:{count}"
			else:
				badge "OFF"
		tab "設定":
			scroll(height = 120):
				col:
					select "模式" (options = ["省電", "均衡", "效能"], bind = mode)
					radio "深色" (value = "dark", bind = themeMode)
					textarea(placeholder = "note", bind = note)
"#;
        crate::ext_window::set_headless_mode(true);
        let prog = parse_and_check(src).expect("parse v11 window ok");
        let code = run_jit(&prog).expect("run v11 window headless ok");
        crate::ext_window::set_headless_mode(false);
        assert_eq!(code, 0);
    }

    #[test]
    fn jit_runs_v11_ext_game_2d_full_headless() {
        let src = r##"<!DOCTYPE app.windows>
ext game.2d
stage "V11 2D" (320 x 240):
	var score:num = 7
	var pr:num = 0
	var pc:num = 0
	on update(dt):
		pr = hit.pointRect(15, 15, 10, 10, 20, 20)
		pc = hit.pointCircle(10, 10, 12, 12, 5)
		var _kp:num = key.pressed("Space")
		var _kr:num = key.released("Space")
		var _mc:num = mouse.clicked()
		var _mr:num = mouse.rightDown()
	on draw:
		draw.clear("#0b1020")
		draw.roundRect(10, 10, 80, 40, 8, "#38bdf8")
		draw.circleOutline(160, 120, 40, "#fbbf24")
		draw.ellipse(160, 180, 50, 18, "#818cf8")
		draw.pixel(5, 5, "#ffffff")
		draw.text(20, 20, "SCORE: {score} FPS: {math.round(stage.fps())} W:{stage.width()}", 1, "#ffffff")
"##;
        crate::ext_game::set_headless_frames(Some(2));
        let prog = parse_and_check(src).expect("parse v11 2d ok");
        let code = run_jit(&prog).expect("headless v11 2d ok");
        let drawn = crate::ext_game::last_drawn_pixel_count();
        crate::ext_game::set_headless_frames(None);
        assert_eq!(code, 0);
        assert!(drawn > 800, "expected rich 2D frame with text+shapes, got {drawn}");
    }

    #[test]
    fn jit_runs_v11_ext_game_3d_zbuffer_and_hud_headless() {
        let src = r##"<!DOCTYPE app.windows>
ext game.3d
stage "V11 3D" (320 x 240):
	var angle:num = 0.4
	var h1:num = 0
	var h2:num = 0
	on start:
		camera.fov(60)
		light.set(0.5, 0.8, -0.4, 0.25)
	on update(dt):
		angle += dt
		h1 = hit3d.box(0, 0, 0, 2, 2, 2, 1, 0, 0, 2, 2, 2)
		h2 = hit3d.sphere(0, 0, 0, 1, 1.5, 0, 0, 1)
	on draw:
		camera.lookAt(0, 3, -7, 0, 0.8, 0)
		draw3d.clear("#090d1a")
		draw3d.plane(0, 0, 0, 10, 10, "#111827")
		draw3d.box(0, 1, 0, 1.5, 1.5, 1.5, angle * 0.3, angle, 0.1, "#38bdf8")
		draw3d.cylinder(-2.2, 0.8, 1, 0.6, 1.6, "#10b981")
		draw3d.cone(2.2, 0, 1, 0.8, 1.8, "#fbbf24")
		draw3d.sphere(0, 1.2, -1.5, 0.7, "#818cf8")
		draw.text(12, 12, "3D HUD H:{h1}/{h2}", 1, "#e2e8f0")
"##;
        crate::ext_game::set_headless_frames(Some(2));
        let prog = parse_and_check(src).expect("parse v11 3d ok");
        let code = run_jit(&prog).expect("headless v11 3d ok");
        let drawn = crate::ext_game::last_drawn_pixel_count();
        crate::ext_game::set_headless_frames(None);
        assert_eq!(code, 0);
        assert!(drawn > 800, "expected rich 3D Z-buffered + HUD frame, got {drawn}");
    }

    #[test]
    fn jit_runs_v12_unified_2d_3d_ext_game_headless() {
        let src = r##"<!DOCTYPE app.windows>
ext game
stage "V12 Unified 2D+3D" (400 x 300):
	var angle:num = 0.5
	var vis:num = 0
	var hs:num = 0
	var hp:num = 0
	on start:
		camera.fov(60)
		light.set(0.5, 0.8, -0.4, 0.25)
	on update(dt):
		angle += dt
		vis = camera.projectVisible(0, 1, 0)
		hs = hit.sphere(0, 1, 0, 1.0, 0.5, 1, 0, 0.8)
		hp = hit.pointCircle(50, 50, 55, 55, 20)
	on draw:
		camera.lookAt(0, 2.8, -7.5, 0, 0.9, 0)
		draw.clear("#090d1a")
		draw.plane(0, 0, 0, 12, 12, "#111827")
		draw.grid(6, 1, "#1e293b")
		draw.box(0, 1, 0, 1.6, 1.6, 1.6, angle * 0.3, angle, 0.1, "#38bdf8")
		draw.cylinder(-2.6, 0.8, 1.0, 0.6, 1.6, "#10b981")
		draw.cone(2.6, 0, 1.0, 0.8, 1.8, "#fbbf24")
		draw.sphere(0, 1.2, -1.8, 0.65, "#818cf8")
		draw.line(-4, 0.05, 0, 4, 0.05, 0, "#ef4444")
		draw.billboard(0, 2.4, 0, 0.3, "#38bdf8")
		draw.label3d(0, 2.6, 0, "CORE", 1, "#e2e8f0")
		if vis == 1 {
			var sx:num = camera.projectX(0, 1, 0)
			var sy:num = camera.projectY(0, 1, 0)
			draw.circleOutline(sx, sy, 28, "#38bdf8")
		}
		draw.roundRect(10, 10, 200, 32, 6, "#111827")
		draw.text(18, 20, "2D+3D V:{vis} H:{hs}/{hp}", 1, "#e2e8f0")
"##;
        crate::ext_game::set_headless_frames(Some(2));
        let prog = parse_and_check(src).expect("parse v12 unified ext game ok");
        let code = run_jit(&prog).expect("headless v12 unified ext game ok");
        let drawn = crate::ext_game::last_drawn_pixel_count();
        crate::ext_game::set_headless_frames(None);
        assert_eq!(code, 0);
        assert!(drawn > 1000, "expected rich unified 2D+3D frame, got {drawn}");
    }

    #[test]
    fn jit_runs_m2_nested_containers_and_rich_structs() {
        let src = r#"<!DOCTYPE app.windows>
type Cell {
    formula: text
    value: num
}
extend Cell {
    func summary():text {
        return "{this.formula}={this.value}"
    }
}
list<list<num>> matrix = [[1, 2, 3], [4, 5, 6]]
matrix[0][1] = 99
map<text, Cell> sheet = {
    "A1": Cell(formula = "SUM", value = 10),
    "B1": Cell(formula = "AVG", value = 20)
}
var sum: num = 0
var out: text = ""
for k in sheet.keys():
    var c = sheet[k]
    sum += c.value
    out = out + k + ":" + c.summary() + ";"
var ok: num = 0
if matrix[0][1] == 99 and matrix[1][2] == 6 and sum == 30 and out == "A1:SUM=10;B1:AVG=20;" {
    ok = 1
}
fs.writeText("dist/__m2_containers.tmp", "{ok}|{matrix[0][1]}|{sum}|{out}")
"#;
        let prog = parse_and_check(src).expect("parse m2 containers ok");
        let code = run_jit(&prog).expect("run m2 containers ok");
        assert_eq!(code, 0);
        let res = std::fs::read_to_string("dist/__m2_containers.tmp").expect("tmp read");
        let _ = std::fs::remove_file("dist/__m2_containers.tmp");
        assert_eq!(res, "1|99|30|A1:SUM=10;B1:AVG=20;");
    }

    #[test]
    fn jit_runs_m2_generics_and_algebraic_enum_match() {
        let src = r#"<!DOCTYPE app.windows>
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
enum Shape {
    Circle(r: num)
    Rect(w: num, h: num)
    Point
}
func area(s: Shape):num {
    match s {
        Shape.Circle(r) -> return 3 * r * r
        Shape.Rect(w, h) -> return w * h
        Shape.Point -> return 0
    }
}
enum Result<T, E> {
    Ok(val: T)
    Err(msg: E)
}
var nb: Box<num> = Box<num>(item = identity<num>(42))
var tb: Box<text> = Box<text>(item = identity<text>("ok"))
var a1: num = area(Shape.Circle(5))
var a2: num = area(Shape.Rect(4, 6))
var a3: num = area(Shape.Point)
var r1: Result<num, text> = Result.Ok(200)
var r2: Result<num, text> = Result.Err("fail")
var out_r1: num = 0
match r1:
    Result.Ok(v) ->
        out_r1 = v
    Result.Err(m) ->
        out_r1 = -1
var out_r2: text = ""
match r2:
    Result.Ok(v) ->
        out_r2 = "ok"
    Result.Err(m) ->
        out_r2 = m
var opt: num? = null
var c1: num = opt ?? 77
opt = 15
var c2: num = opt ?? 77
var ot: text? = null
var ct: text = ot ?? "def"
fs.writeText("dist/__m2_gen_enum.tmp", "{nb.get()}|{tb.get()}|{a1}|{a2}|{a3}|{out_r1}|{out_r2}|{c1}|{c2}|{ct}")
"#;
        let prog = parse_and_check(src).expect("parse m2 generics/enum ok");
        let code = run_jit(&prog).expect("run m2 generics/enum ok");
        assert_eq!(code, 0);
        let res = std::fs::read_to_string("dist/__m2_gen_enum.tmp").expect("tmp read");
        let _ = std::fs::remove_file("dist/__m2_gen_enum.tmp");
        assert_eq!(res, "42|ok|75|24|0|200|fail|77|15|def");
    }

    #[test]
    fn jit_runs_m2_first_class_closures_and_capture() {
        let src = r#"<!DOCTYPE app.windows>
func makeAdder(base: num): func(num): num {
    return func(x: num): num {
        return base + x
    }
}
func applyTwice(f: func(num): num, x: num): num {
    return f(f(x))
}
func dbl(n: num): num {
    return n * 2
}
var add10 = makeAdder(10)
var v1: num = add10(5)
var v2: num = applyTwice(add10, 5)
var v3: num = applyTwice(dbl, 3)
var factor: num = 3
var offset: num = 1
list<num> nums = [1, 2, 3, 4]
var mapped = nums.map(x => x * factor + offset)
var filtered = nums.filter(x => x >= factor)
var total: num = nums.reduce((acc, x) => acc + x * factor, 0)
fs.writeText("dist/__m2_closures.tmp", "{v1}|{v2}|{v3}|{mapped[0]},{mapped[3]}|{filtered.length()}|{total}")
"#;
        let prog = parse_and_check(src).expect("parse m2 closures ok");
        let code = run_jit(&prog).expect("run m2 closures ok");
        assert_eq!(code, 0);
        let res = std::fs::read_to_string("dist/__m2_closures.tmp").expect("tmp read");
        let _ = std::fs::remove_file("dist/__m2_closures.tmp");
        assert_eq!(res, "15|25|12|4,13|2|30");
    }

    #[test]
    fn jit_runs_m3_arc_weak_cycle_breaking_and_zero_leak() {
        let src = r#"<!DOCTYPE app.windows>
type Node {
    val: num
    parent: weak Node
}
var root: Node = Node(val = 42, parent = null)
var w: weak Node = weak(root)
var sc1: num = arc.strongCount(root)
var wc1: num = arc.weakCount(root)
var up1: Node? = w.upgrade()
var sc2: num = arc.strongCount(root)
var ok_up1: num = 0
if up1 != null {
    ok_up1 = 1
}
arc.release(root)
var sc3: num = arc.strongCount(up1)
arc.release(up1)
var up2: Node? = w.upgrade()
var ok_up2: num = 0
if up2 == null {
    ok_up2 = 1
}
fs.writeText("dist/__m3_arc.tmp", "{sc1}|{wc1}|{sc2}|{sc3}|{ok_up1}|{ok_up2}")
"#;
        let prog = parse_and_check(src).expect("parse m3 arc ok");
        let code = run_jit(&prog).expect("run m3 arc ok");
        assert_eq!(code, 0);
        let res = std::fs::read_to_string("dist/__m3_arc.tmp").expect("tmp read");
        let _ = std::fs::remove_file("dist/__m3_arc.tmp");
        assert_eq!(res, "1|1|2|1|1|1");
    }

    #[test]
    fn jit_runs_m3_runtime_stack_trace_and_traps() {
        let src = r#"<!DOCTYPE app.windows>
func inner(d: num):num {
    return 10 / d
}
func outer(d: num):num {
    return inner(d)
}
var div_err: text = ""
try {
    var x: num = outer(0)
} catch err {
    div_err = err
}
list xs: num = [10, 20, 30]
var idx_err: text = ""
try {
    var y: num = xs[99]
} catch err {
    idx_err = err
}
fs.writeText("dist/__m3_trace.tmp", div_err + "\n---\n" + idx_err)
"#;
        let mut prog = parse_and_check(src).expect("parse m3 trace ok");
        prog.source_file = "trace_test.bag".to_string();
        let code = run_jit(&prog).expect("run m3 trace ok");
        assert_eq!(code, 0);
        let res = std::fs::read_to_string("dist/__m3_trace.tmp").expect("tmp read");
        let _ = std::fs::remove_file("dist/__m3_trace.tmp");
        assert!(res.contains("ZeroDivisionError"), "res={res}");
        assert!(res.contains("at inner (trace_test.bag:"), "res={res}");
        assert!(res.contains("at outer (trace_test.bag:"), "res={res}");
        assert!(res.contains("IndexError"), "res={res}");
    }

    #[test]
    fn jit_runs_m5_async_spawn_channel_and_mutex() {
        let src = r#"<!DOCTYPE app.windows>
async func compute(n: num): num {
    return n * n + 1
}
var t1 = compute(6)
var t2 = spawn {
    return 100 + 23
}
var r1: num = await t1
var r2: num = await t2

var ch: Channel<num> = channel<num>()
var prod = spawn {
    ch.send(10)
    ch.send(20)
    ch.close()
    return 1
}
var a: num = ch.recv()
var b: num = ch.recv()
var _ = await prod

var mtx: Mutex<num> = mutex<num>(5)
mtx.update(x => x * 3 + 2)
var mv: num = mtx.get()
fs.writeText("dist/__m5_conc.tmp", "{r1}|{r2}|{a + b}|{mv}")
"#;
        let prog = parse_and_check(src).expect("parse m5 conc ok");
        let code = run_jit(&prog).expect("run m5 conc ok");
        assert_eq!(code, 0);
        let res = std::fs::read_to_string("dist/__m5_conc.tmp").expect("tmp read");
        let _ = std::fs::remove_file("dist/__m5_conc.tmp");
        assert_eq!(res, "37|123|30|17");
    }

    #[test]
    fn jit_runs_m5_sqlite_bytes_csv_toml_zip_process_and_ws() {
        let src = r#"<!DOCTYPE app.windows>
var conn = db.open(":memory:")
db.exec(conn, "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT, score INTEGER);")
db.begin(conn)
db.execParams(conn, "INSERT INTO users (name, score) VALUES (?1, ?2)", ["Alice", "95"])
db.execParams(conn, "INSERT INTO users (name, score) VALUES (?1, ?2)", ["Bob", "87"])
db.commit(conn)
var total: num = db.queryNum(conn, "SELECT SUM(score) FROM users")
var topName: text = db.queryScalar(conn, "SELECT name FROM users ORDER BY score DESC LIMIT 1")
var rowsJson: text = db.query(conn, "SELECT name, score FROM users ORDER BY id")
db.close(conn)

var buf = bytes.fromText("Hi")
bytes.push(buf, 33)
var btxt: text = bytes.toText(buf)
var bhex: text = bytes.toHex(buf)

var csvRows: text = csv.parse("name,age\nAda,36\nLinus,55")
var ccnt: num = csv.rowCount("name,age\nAda,36\nLinus,55")
var tval: text = toml.get("[pkg]\nname = \"zheng\"", "pkg.name")

var zp: text = "dist/__m5_test.zip"
zip.create(zp)
zip.addText(zp, "hello.txt", "world!")
var ztxt: text = zip.readText(zp, "hello.txt")
var zlist = zip.list(zp)
var zlen: num = zlist.length()

var pr: text = process.run("echo zheng-ok")
var wsPort: num = ws.startEchoServer(0)
var wsCli = ws.connect("ws://127.0.0.1:{wsPort}")
ws.send(wsCli, "ping-ws")
var wsReply: text = ws.recv(wsCli)
ws.close(wsCli)

fs.writeText("dist/__m5_stdlib.tmp", "{total}|{topName}|{btxt}|{bhex}|{ccnt}|{tval}|{ztxt}|{zlen}|{wsReply}|{json.get(pr, 'stdout')}")
"#;
        let prog = parse_and_check(src).expect("parse m5 stdlib ok");
        let code = run_jit(&prog).expect("run m5 stdlib ok");
        assert_eq!(code, 0);
        let res = std::fs::read_to_string("dist/__m5_stdlib.tmp").expect("tmp read");
        let _ = std::fs::remove_file("dist/__m5_stdlib.tmp");
        let _ = std::fs::remove_file("dist/__m5_test.zip");
        assert_eq!(res, "182|Alice|Hi!|486921|2|zheng|world!|1|ping-ws|zheng-ok");
    }

    #[test]
    fn jit_runs_m6_window_pro_headless() {
        let src = r##"<!DOCTYPE app.windows>
ext window
var status: text = "init"
var saved: num = 0
list rows: text = ["1|A|10", "2|B|20"]
list canvasCmds: text = ["rect:10,10,40,30,#38bdf8", "circle:80,30,12,#818cf8"]
window "M6 Pro" (640 x 480):
    menubar:
        menu "File":
            item "Copy" -> {
                clipboard.set("zheng-clip")
                status = clipboard.get()
            }
            separator
            item "Msg" -> {
                dialog.message("Hi", "Body")
                saved += 1
            }
    shortcut "Ctrl+S" -> {
        saved += 10
        rows.add("3|C|30")
    }
    table(headers = ["ID", "Name", "Val"], rows = rows, height = 180)
    canvas(width = 200, height = 100, cmds = canvasCmds)
    contextmenu "Area":
        item "Clear" -> {
            saved += 1
        }
"##;
        crate::ext_window::set_headless_mode(true);
        let prog = parse_and_check(src).expect("parse m6 window ok");
        let code = run_jit(&prog).expect("run m6 window ok");
        crate::ext_window::set_headless_mode(false);
        assert_eq!(code, 0);
        // Verify clipboard mock round-trip and callback invocations (shortcut + menu + contextmenu)
        assert_eq!(crate::ext_window::zeng_rt_win_get_num(Box::into_raw(Box::new("saved".to_string())) as usize), 12.0);
        let rows_len = crate::ext_window::zeng_rt_win_slist_len(Box::into_raw(Box::new("rows".to_string())) as usize);
        assert_eq!(rows_len, 3.0);
        let status_h = crate::ext_window::zeng_rt_win_get_text(Box::into_raw(Box::new("status".to_string())) as usize);
        let status_s = unsafe { (*(status_h as *const String)).clone() };
        assert_eq!(status_s, "zheng-clip");
    }

    #[test]
    fn jit_runs_m6_game_pro_assets_cjk_obj_gltf_cull_shadow_headless() {
        std::fs::create_dir_all("dist").ok();
        // Minimal valid OBJ triangle mesh
        let obj_path = "dist/__m6_tri.obj";
        std::fs::write(
            obj_path,
            "v 0 1 0\nv -1 -1 0\nv 1 -1 0\nvt 0.5 1\nvt 0 0\nvt 1 0\nf 1/1 2/2 3/3\n",
        )
        .expect("write obj");

        // Minimal valid glTF 2.0 with embedded base64 buffer (3 f32 positions = 36 bytes)
        let gltf_path = "dist/__m6_tri.gltf";
        let verts: [f32; 9] = [0.0, 1.0, 0.0, -1.0, -1.0, 0.0, 1.0, -1.0, 0.0];
        let mut raw = Vec::with_capacity(36);
        for v in verts { raw.extend_from_slice(&v.to_le_bytes()); }
        let b64_chars = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut b64 = String::new();
        for ch in raw.chunks(3) {
            let b0 = ch[0] as usize;
            let b1 = *ch.get(1).unwrap_or(&0) as usize;
            let b2 = *ch.get(2).unwrap_or(&0) as usize;
            b64.push(b64_chars[b0 >> 2] as char);
            b64.push(b64_chars[((b0 & 3) << 4) | (b1 >> 4)] as char);
            if ch.len() > 1 { b64.push(b64_chars[((b1 & 15) << 2) | (b2 >> 6)] as char); } else { b64.push('='); }
            if ch.len() > 2 { b64.push(b64_chars[b2 & 63] as char); } else { b64.push('='); }
        }
        let gltf_json = format!(
            r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"uri":"data:application/octet-stream;base64,{b64}","byteLength":36}}],"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}}],"accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}]}}"#
        );
        std::fs::write(gltf_path, gltf_json).expect("write gltf");

        let src = r##"<!DOCTYPE app.windows>
ext game
stage "M6 Game Pro" (480 x 320):
    var tex: num = 0
    var obj: num = 0
    var gltf: num = 0
    var tris: num = 0
    var culled: num = 0
    on start:
        camera.fov(60)
        light.set(0.4, 0.85, -0.35, 0.25)
        draw.shadowEnable(1)
        draw.shadowPlane(0)
        tex = texture.createChecker(32, 32, "#38bdf8", "#0f172a")
        obj = model.load("dist/__m6_tri.obj")
        gltf = model.load("dist/__m6_tri.gltf")
        audio.tone(440, 50)
    on draw:
        camera.lookAt(0, 2.0, -6.0, 0, 0.5, 0)
        draw.clear("#090d1a")
        draw.boxTextured(tex, 0, 0.8, 0, 1.4, 1.4, 1.4, 0.2, 0.4, 0.0)
        draw.modelTextured(obj, tex, 2.0, 0.8, 0, 0.8, 0, 0.3, 0)
        draw.model(gltf, -2.0, 0.8, 0, 0.8, 0, -0.3, 0, "#818cf8")
        # Behind camera -> must be frustum culled
        draw.boxTextured(tex, 0, 0.8, -30.0, 1.0, 1.0, 1.0, 0, 0, 0)
        draw.sprite(tex, 12, 12, 32, 32)
        draw.text(56, 14, "臻 Zheng M6", 2, "#e2e8f0")
        tris = stage.drawnTriangles()
        culled = stage.culledCount()
        fs.writeText("dist/__m6_game.tmp", "{texture.width(tex)}|{model.triangleCount(obj)}|{model.triangleCount(gltf)}|{tris}|{culled}")
"##;
        crate::ext_game::set_headless_frames(Some(2));
        let prog = parse_and_check(src).expect("parse m6 game ok");
        let code = run_jit(&prog).expect("run m6 game ok");
        crate::ext_game::set_headless_frames(None);
        assert_eq!(code, 0);
        let res = std::fs::read_to_string("dist/__m6_game.tmp").expect("tmp read");
        let _ = std::fs::remove_file("dist/__m6_game.tmp");
        let _ = std::fs::remove_file(obj_path);
        let _ = std::fs::remove_file(gltf_path);
        let parts: Vec<&str> = res.split('|').collect();
        assert_eq!(parts[0], "32", "tex width res={res}");
        assert_eq!(parts[1], "1", "obj tris res={res}");
        assert_eq!(parts[2], "1", "gltf tris res={res}");
        assert!(parts[3].parse::<f64>().unwrap_or(0.0) > 5.0, "drawn tris res={res}");
        assert!(parts[4].parse::<f64>().unwrap_or(0.0) >= 1.0, "culled res={res}");
        assert!(crate::ext_game::last_drawn_pixel_count() > 200);
    }

    #[test]
    fn jit_runs_ext_ffi_windows_dlls() {
        let src = std::fs::read_to_string("examples/ffi_demo.bag").expect("read ffi_demo.bag");
        let prog = parse_and_check(&src).expect("parse ffi_demo ok");
        assert_eq!(run_jit(&prog).expect("run ffi_demo ok"), 0);
    }

    #[test]
    fn jit_runs_ext_game_gpu_mode_headless() {
        let src = r##"<!DOCTYPE app.windows>
ext game
stage "GPU Test" (320 x 240):
    var cmds: num = 0
    on start:
        assertEq(stage.renderer("gpu"), 1)
    on draw:
        draw3d.clear("#0f172a")
        camera.lookAt(0, 2, 6, 0, 0, 0)
        light.set(0.4, 0.8, 0.5, 0.3)
        draw3d.cube(0, 0.5, 0, 1.0, 0.4, "#38bdf8")
        draw3d.sphere(2, 0.5, 0, 0.5, "#f472b6")
        cmds = stage.gpuCmdCount()
        assert(cmds >= 3)
        stage.renderer("software")
"##;
        crate::ext_game::set_headless_frames(Some(1));
        let prog = parse_and_check(src).expect("parse gpu demo ok");
        let code = run_jit(&prog).expect("run gpu demo ok");
        crate::ext_game::set_headless_frames(None);
        assert_eq!(code, 0);
        assert!(crate::ext_game_gpu::last_gpu_cmd_count() >= 3);
    }

    #[test]
    fn jit_runs_zscript_real_https_tls_server() {
        use std::process::Command;
        use std::sync::mpsc;
        use std::thread;

        let dir = std::env::temp_dir().join("zheng_tls_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let key_path = dir.join("key.pem");
        let cert_path = dir.join("cert.pem");
        let p12_path = dir.join("server.p12");

        let has_openssl = Command::new("openssl")
            .args([
                "req", "-x509", "-newkey", "rsa:2048",
                "-keyout", key_path.to_str().unwrap(),
                "-out", cert_path.to_str().unwrap(),
                "-days", "1", "-nodes", "-subj", "/CN=localhost",
            ])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !has_openssl {
            eprintln!("[SKIP] openssl not found for HTTPS TLS test");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        let exp_ok = Command::new("openssl")
            .args([
                "pkcs12", "-export",
                "-out", p12_path.to_str().unwrap(),
                "-inkey", key_path.to_str().unwrap(),
                "-in", cert_path.to_str().unwrap(),
                "-passout", "pass:zhengpass",
                "-certpbe", "PBE-SHA1-3DES",
                "-keypbe", "PBE-SHA1-3DES",
                "-macalg", "sha1",
            ])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(exp_ok, "openssl pkcs12 export failed");

        let p12_esc = p12_path.to_string_lossy().replace('\\', "/");
        let src = format!(
            "<!DOCTYPE script>\nvar ok: num = server.tls(\"{p12_esc}\", \"zhengpass\")\nassertEq(ok, 1)\nget \"/ping\" (req) {{\n    return \"HTTPS_PONG\"\n}}\n"
        );
        let prog = parse_and_check(&src).expect("parse tls server ok");
        let (tx, rx) = mpsc::channel::<u16>();
        let srv = thread::spawn(move || {
            runtime::with_http_test_config(tx, 1, || {
                run_jit(&prog).expect("run tls server ok")
            })
        });
        let port = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("wait port");
        let output = Command::new("curl.exe")
            .args(["-sk", "-i", &format!("https://127.0.0.1:{port}/ping")])
            .output()
            .expect("invoke curl.exe");
        let resp = String::from_utf8_lossy(&output.stdout).into_owned();
        assert_eq!(srv.join().expect("join tls srv"), 0);
        assert!(resp.contains("200 OK"), "resp={resp} stderr={}", String::from_utf8_lossy(&output.stderr));
        assert!(resp.contains("HTTPS_PONG"), "resp={resp}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
