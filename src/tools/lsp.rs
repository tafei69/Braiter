use crate::ast::{Expr, Stmt, TypeName};
use crate::token::{Span, TokenKind};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct SymbolInfo {
    pub name: String,
    pub kind: &'static str, // "func" | "type" | "enum" | "var" | "const" | "method"
    pub detail: String,
    pub doc: String,
    pub is_pub: bool,
    pub owner: Option<String>, // struct name for methods, None for top-level
    pub uri: String,
    pub span: Span,
    pub fields: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct DocState {
    pub uri: String,
    pub path: PathBuf,
    pub text: String,
    pub symbols: Vec<SymbolInfo>,
    pub imports: HashMap<String, PathBuf>, // alias -> resolved path
}

pub struct LspServer {
    docs: HashMap<String, DocState>,
    shutdown_requested: bool,
    pub should_exit: bool,
}

impl Default for LspServer {
    fn default() -> Self {
        Self::new()
    }
}

impl LspServer {
    pub fn new() -> Self {
        Self {
            docs: HashMap::new(),
            shutdown_requested: false,
            should_exit: false,
        }
    }

    pub fn uri_to_path(uri: &str) -> PathBuf {
        let stripped = uri
            .strip_prefix("file:///")
            .or_else(|| uri.strip_prefix("file://"))
            .unwrap_or(uri);
        let decoded = percent_decode(stripped);
        let fixed = if cfg!(windows) {
            decoded.replace('/', "\\")
        } else {
            decoded
        };
        PathBuf::from(fixed)
    }

    pub fn path_to_uri(path: &Path) -> String {
        let s = path.to_string_lossy().replace('\\', "/");
        if s.starts_with('/') {
            format!("file://{s}")
        } else {
            format!("file:///{s}")
        }
    }

    fn format_type(ty: &TypeName) -> String {
        match ty {
            TypeName::Num => "num".to_string(),
            TypeName::Int => "int".to_string(),
            TypeName::Text => "text".to_string(),
            TypeName::Bool => "bool".to_string(),
            TypeName::Null => "null".to_string(),
            TypeName::Undefined => "undefined".to_string(),
            TypeName::NaN => "NaN".to_string(),
            TypeName::Any => "any".to_string(),
            TypeName::Custom(n) => n.clone(),
            TypeName::List(i) => format!("list<{}>", Self::format_type(i)),
            TypeName::Map(v) => format!("map<text, {}>", Self::format_type(v)),
            TypeName::Optional(i) => format!("{}?", Self::format_type(i)),
            TypeName::Weak(i) => format!("weak {}", Self::format_type(i)),
            TypeName::Generic(b, args) => {
                let ps: Vec<String> = args.iter().map(Self::format_type).collect();
                format!("{b}<{}>", ps.join(", "))
            }
            TypeName::Func(ps, r) => {
                let pstr: Vec<String> = ps.iter().map(Self::format_type).collect();
                format!("func({}): {}", pstr.join(", "), Self::format_type(r))
            }
        }
    }

    fn infer_simple_type(expr: &Expr) -> String {
        match expr {
            Expr::Number(_, _) => "num".to_string(),
            Expr::Str(_) => "text".to_string(),
            Expr::Bool(_) => "bool".to_string(),
            Expr::Null => "null".to_string(),
            Expr::ListLiteral(items) => {
                let inner = items
                    .first()
                    .map(Self::infer_simple_type)
                    .unwrap_or_else(|| "any".to_string());
                format!("list<{inner}>")
            }
            Expr::Call { callee, .. } => {
                if let Expr::Ident(n) = callee.as_ref() {
                    return n.clone();
                }
                if let Expr::Member { object, name } = callee.as_ref() {
                    if let Expr::Ident(m) = object.as_ref() {
                        return match (m.as_str(), name.as_str()) {
                            ("db", "open") => "Db".to_string(),
                            ("db", "query" | "queryParams" | "queryScalar" | "scalar") => "text".to_string(),
                            ("bytes", "toText" | "toHex") => "text".to_string(),
                            ("bytes", "fromText" | "fromHex" | "new") => "Bytes".to_string(),
                            ("dialog", "openFile" | "saveFile") => "text".to_string(),
                            ("clipboard", "get") => "text".to_string(),
                            ("fs", "readText") => "text".to_string(),
                            _ => "num".to_string(),
                        };
                    }
                }
                "any".to_string()
            }
            _ => "any".to_string(),
        }
    }

    fn extract_doc_comment(lines: &[&str], one_based_line: usize) -> String {
        let mut docs = Vec::new();
        let mut i = one_based_line.saturating_sub(1);
        while i > 0 {
            i -= 1;
            let t = lines.get(i).map(|s| s.trim()).unwrap_or("");
            if let Some(rest) = t.strip_prefix("###") {
                docs.push(rest.trim().to_string());
            } else if t.is_empty() {
                break;
            } else {
                break;
            }
        }
        docs.reverse();
        docs.join("\n")
    }

    fn index_stmts(
        stmts: &[Stmt],
        lines: &[&str],
        uri: &str,
        base_dir: Option<&Path>,
        is_pub: bool,
        owner: Option<&str>,
        symbols: &mut Vec<SymbolInfo>,
        imports: &mut HashMap<String, PathBuf>,
    ) {
        for s in stmts {
            match s {
                Stmt::Pub(inner) => {
                    Self::index_stmts(std::slice::from_ref(inner.as_ref()), lines, uri, base_dir, true, owner, symbols, imports);
                }
                Stmt::Use { path, alias, .. } => {
                    if let Some(dir) = base_dir {
                        let resolved = dir.join(path);
                        let key = alias.clone().unwrap_or_else(|| {
                            Path::new(path)
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or(path)
                                .to_string()
                        });
                        imports.insert(key, resolved);
                    }
                }
                Stmt::FuncDecl { name, params, ret_ty, span, .. } => {
                    let ps: Vec<String> = params
                        .iter()
                        .map(|(pn, pt, _)| match pt {
                            Some(t) => format!("{pn}: {}", Self::format_type(t)),
                            None => pn.clone(),
                        })
                        .collect();
                    let r = ret_ty.as_ref().map(|t| format!(": {}", Self::format_type(t))).unwrap_or_default();
                    let detail = format!("func {}({}){}", name, ps.join(", "), r);
                    symbols.push(SymbolInfo {
                        name: name.clone(),
                        kind: if owner.is_some() { "method" } else { "func" },
                        detail,
                        doc: Self::extract_doc_comment(lines, span.line),
                        is_pub,
                        owner: owner.map(|o| o.to_string()),
                        uri: uri.to_string(),
                        span: *span,
                        fields: Vec::new(),
                    });
                }
                Stmt::TypeDecl { name, fields, span, .. } => {
                    let fs: Vec<(String, String)> = fields
                        .iter()
                        .map(|(fn_, ft)| (fn_.clone(), Self::format_type(ft)))
                        .collect();
                    let fdesc: Vec<String> = fs.iter().map(|(n, t)| format!("{n}: {t}")).collect();
                    symbols.push(SymbolInfo {
                        name: name.clone(),
                        kind: "type",
                        detail: format!("type {} {{ {} }}", name, fdesc.join(", ")),
                        doc: Self::extract_doc_comment(lines, span.line),
                        is_pub,
                        owner: None,
                        uri: uri.to_string(),
                        span: *span,
                        fields: fs,
                    });
                }
                Stmt::EnumDecl { name, variants, span, .. } => {
                    let vs: Vec<String> = variants.iter().map(|v| v.name.clone()).collect();
                    symbols.push(SymbolInfo {
                        name: name.clone(),
                        kind: "enum",
                        detail: format!("enum {} {{ {} }}", name, vs.join(" | ")),
                        doc: Self::extract_doc_comment(lines, span.line),
                        is_pub,
                        owner: None,
                        uri: uri.to_string(),
                        span: *span,
                        fields: Vec::new(),
                    });
                }
                Stmt::ExtendDecl { type_name, methods, .. } => {
                    Self::index_stmts(methods, lines, uri, base_dir, true, Some(type_name), symbols, imports);
                }
                Stmt::VarDecl { is_const, name, ty, init, span } => {
                    let tstr = ty
                        .as_ref()
                        .map(Self::format_type)
                        .or_else(|| init.as_ref().map(Self::infer_simple_type))
                        .unwrap_or_else(|| "any".to_string());
                    let kw = if *is_const { "const" } else { "var" };
                    symbols.push(SymbolInfo {
                        name: name.clone(),
                        kind: if *is_const { "const" } else { "var" },
                        detail: format!("{kw} {name}: {tstr}"),
                        doc: Self::extract_doc_comment(lines, span.line),
                        is_pub,
                        owner: None,
                        uri: uri.to_string(),
                        span: *span,
                        fields: Vec::new(),
                    });
                }
                Stmt::ListDecl { name, elem_ty, span, .. } => {
                    symbols.push(SymbolInfo {
                        name: name.clone(),
                        kind: "var",
                        detail: format!("list {name}: {}", Self::format_type(elem_ty)),
                        doc: Self::extract_doc_comment(lines, span.line),
                        is_pub,
                        owner: None,
                        uri: uri.to_string(),
                        span: *span,
                        fields: Vec::new(),
                    });
                }
                Stmt::MapDecl { name, val_ty, span, .. } => {
                    symbols.push(SymbolInfo {
                        name: name.clone(),
                        kind: "var",
                        detail: format!("map {name}: {}", Self::format_type(val_ty)),
                        doc: Self::extract_doc_comment(lines, span.line),
                        is_pub,
                        owner: None,
                        uri: uri.to_string(),
                        span: *span,
                        fields: Vec::new(),
                    });
                }
                _ => {}
            }
        }
    }

    fn update_doc(&mut self, uri: &str, text: &str) -> Vec<Value> {
        let path = Self::uri_to_path(uri);
        let lines: Vec<&str> = text.lines().collect();
        let mut symbols = Vec::new();
        let mut imports = HashMap::new();
        let mut diagnostics = Vec::new();

        let mut parsed_ok = false;
        if let Ok(tokens) = crate::lexer::tokenize(text) {
            if let Ok(prog) = crate::parser::parse(&tokens) {
                parsed_ok = true;
                Self::index_stmts(
                    &prog.stmts,
                    &lines,
                    uri,
                    path.parent(),
                    false,
                    None,
                    &mut symbols,
                    &mut imports,
                );
            }
        }
        if !parsed_ok {
            if let Some(prev) = self.docs.get(uri) {
                symbols = prev.symbols.clone();
                imports = prev.imports.clone();
            }
        }

        match crate::parse_and_check_with_file(text, &path) {
            Ok((_, warnings)) => {
                for w in warnings {
                    if let Some((line, col, msg)) = parse_diag(&w) {
                        diagnostics.push(json!({
                            "range": {
                                "start": { "line": line, "character": col },
                                "end": { "line": line, "character": col + 1 }
                            },
                            "severity": 2,
                            "source": "braiter",
                            "message": msg
                        }));
                    }
                }
            }
            Err(errs) => {
                for e in errs {
                    if let Some((line, col, msg)) = parse_diag(&e) {
                        diagnostics.push(json!({
                            "range": {
                                "start": { "line": line, "character": col },
                                "end": { "line": line, "character": col + 1 }
                            },
                            "severity": 1,
                            "source": "braiter",
                            "message": msg
                        }));
                    } else {
                        diagnostics.push(json!({
                            "range": {
                                "start": { "line": 0, "character": 0 },
                                "end": { "line": 0, "character": 1 }
                            },
                            "severity": 1,
                            "source": "braiter",
                            "message": e
                        }));
                    }
                }
            }
        }

        self.docs.insert(
            uri.to_string(),
            DocState {
                uri: uri.to_string(),
                path,
                text: text.to_string(),
                symbols,
                imports,
            },
        );

        vec![json!({
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": {
                "uri": uri,
                "diagnostics": diagnostics
            }
        })]
    }

    fn load_imported_symbols(&self, path: &Path) -> Vec<SymbolInfo> {
        let uri = Self::path_to_uri(path);
        if let Some(d) = self.docs.get(&uri) {
            return d.symbols.clone();
        }
        let Ok(text) = std::fs::read_to_string(path) else {
            return Vec::new();
        };
        let Ok(tokens) = crate::lexer::tokenize(&text) else {
            return Vec::new();
        };
        let Ok(prog) = crate::parser::parse(&tokens) else {
            return Vec::new();
        };
        let lines: Vec<&str> = text.lines().collect();
        let mut syms = Vec::new();
        let mut imps = HashMap::new();
        Self::index_stmts(&prog.stmts, &lines, &uri, path.parent(), false, None, &mut syms, &mut imps);
        syms
    }

    fn word_at(text: &str, line: usize, ch: usize) -> Option<(String, Option<String>)> {
        let ln = text.lines().nth(line)?;
        let chars: Vec<char> = ln.chars().collect();
        let is_ident = |c: char| c.is_alphanumeric() || c == '_';
        let pos = ch.min(chars.len());
        let mut start = pos;
        while start > 0 && is_ident(chars[start - 1]) {
            start -= 1;
        }
        let mut end = pos;
        while end < chars.len() && is_ident(chars[end]) {
            end += 1;
        }
        if start == end {
            return None;
        }
        let word: String = chars[start..end].iter().collect();
        let prefix = if start > 0 && chars[start - 1] == '.' {
            let mut pstart = start - 1;
            while pstart > 0 && is_ident(chars[pstart - 1]) {
                pstart -= 1;
            }
            if pstart < start - 1 {
                Some(chars[pstart..start - 1].iter().collect())
            } else {
                None
            }
        } else {
            None
        };
        Some((word, prefix))
    }

    fn find_definition(&self, uri: &str, line: usize, ch: usize) -> Value {
        let Some(doc) = self.docs.get(uri) else {
            return Value::Null;
        };
        let Some((word, prefix)) = Self::word_at(&doc.text, line, ch) else {
            return Value::Null;
        };

        if let Some(pref) = prefix {
            if let Some(imp_path) = doc.imports.get(&pref) {
                for s in self.load_imported_symbols(imp_path) {
                    if s.name == word && s.is_pub {
                        return loc_json(&s.uri, s.span);
                    }
                }
            }
            // Check struct method via owner type
            if let Some(var_sym) = doc.symbols.iter().find(|s| s.name == pref) {
                let owner_ty = var_sym
                    .detail
                    .split(':')
                    .nth(1)
                    .map(|t| t.trim().to_string())
                    .unwrap_or_default();
                for s in &doc.symbols {
                    if s.name == word && s.owner.as_deref() == Some(owner_ty.as_str()) {
                        return loc_json(&s.uri, s.span);
                    }
                }
            }
        }

        for s in &doc.symbols {
            if s.name == word && s.owner.is_none() {
                return loc_json(&s.uri, s.span);
            }
        }
        Value::Null
    }

    fn find_references(&self, uri: &str, line: usize, ch: usize) -> Vec<Value> {
        let Some(doc) = self.docs.get(uri) else {
            return Vec::new();
        };
        let Some((word, _)) = Self::word_at(&doc.text, line, ch) else {
            return Vec::new();
        };
        let mut refs = Vec::new();
        for d in self.docs.values() {
            if let Ok(tokens) = crate::lexer::tokenize(&d.text) {
                for tok in tokens {
                    match tok.kind {
                        TokenKind::Ident(ref n) if n == &word => {
                            refs.push(json!({
                                "uri": d.uri,
                                "range": {
                                    "start": { "line": tok.span.line.saturating_sub(1), "character": tok.span.col.saturating_sub(1) },
                                    "end": { "line": tok.span.line.saturating_sub(1), "character": tok.span.col.saturating_sub(1) + word.chars().count() }
                                }
                            }));
                        }
                        TokenKind::Str(ref s) if s.contains('{') => {
                            // Find identifier occurrences inside {expr} interpolations
                            let base_line = tok.span.line.saturating_sub(1);
                            let base_col = tok.span.col; // after opening quote
                            let mut in_expr = false;
                            let chars: Vec<char> = s.chars().collect();
                            let mut i = 0;
                            while i < chars.len() {
                                if chars[i] == '{' {
                                    in_expr = true;
                                    i += 1;
                                    continue;
                                }
                                if chars[i] == '}' {
                                    in_expr = false;
                                    i += 1;
                                    continue;
                                }
                                if in_expr && (chars[i].is_alphanumeric() || chars[i] == '_') {
                                    let start = i;
                                    while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                                        i += 1;
                                    }
                                    let ident: String = chars[start..i].iter().collect();
                                    if ident == word {
                                        refs.push(json!({
                                            "uri": d.uri,
                                            "range": {
                                                "start": { "line": base_line, "character": base_col + start },
                                                "end": { "line": base_line, "character": base_col + i }
                                            }
                                        }));
                                    }
                                    continue;
                                }
                                i += 1;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        refs
    }

    fn rename_symbol(&self, uri: &str, line: usize, ch: usize, new_name: &str) -> Value {
        let refs = self.find_references(uri, line, ch);
        let mut changes: HashMap<String, Vec<Value>> = HashMap::new();
        for r in refs {
            let u = r["uri"].as_str().unwrap_or(uri).to_string();
            let range = r["range"].clone();
            changes.entry(u).or_default().push(json!({
                "range": range,
                "newText": new_name
            }));
        }
        json!({ "changes": changes })
    }

    fn complete(&self, uri: &str, line: usize, ch: usize) -> Value {
        let mut items = Vec::new();
        let Some(doc) = self.docs.get(uri) else {
            return json!(items);
        };
        let ln = doc.text.lines().nth(line).unwrap_or("");
        let prefix: String = ln.chars().take(ch).collect();

        let trimmed_prefix = prefix.trim_end();
        if trimmed_prefix.ends_with('<') {
            return json!([
                { "label": "!DOCTYPE app.windows>", "kind": 15, "detail": "Windows 原生程式目標" },
                { "label": "!DOCTYPE web>", "kind": 15, "detail": "網頁前端（HTML/CSS/JS）目標" },
                { "label": "!DOCTYPE script>", "kind": 15, "detail": "原生 HTTP 網頁後端目標" },
                { "label": "!DOCTYPE app.linux>", "kind": 15, "detail": "Linux 原生程式目標" }
            ]);
        }

        if trimmed_prefix.ends_with(':') {
            for ty in ["num", "int", "text", "bool", "any", "Task", "Channel", "Mutex", "weak"] {
                items.push(json!({ "label": ty, "kind": 25, "detail": "內建型別" }));
            }
            for s in &doc.symbols {
                if s.owner.is_none() && (s.kind == "type" || s.kind == "enum") {
                    items.push(json!({
                        "label": s.name,
                        "kind": lsp_kind(s.kind),
                        "detail": s.detail,
                        "documentation": s.doc
                    }));
                }
            }
            return json!(items);
        }

        if let Some(idx) = prefix.rfind("input(") {
            let inside = &prefix[idx + 6..];
            if !inside.contains(')') {
                for (lbl, dtl) in [
                    ("type", "輸入型別（如 type: num 或 type = \"number\"）"),
                    ("placeholder", "提示文字（如 placeholder: \"請輸入：\"）"),
                    ("bind", "綁定變數（如 bind: abc，數值須搭配 .NaN 檢查）"),
                ] {
                    items.push(json!({ "label": lbl, "kind": 10, "detail": dtl }));
                }
                return json!(items);
            }
        }

        if let Some(before_dot) = prefix.strip_suffix('.') {
            let receiver: String = before_dot
                .chars()
                .rev()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            // Imported module pub symbols
            if let Some(imp_path) = doc.imports.get(&receiver) {
                for s in self.load_imported_symbols(imp_path) {
                    if s.is_pub && s.owner.is_none() {
                        items.push(json!({
                            "label": s.name,
                            "kind": lsp_kind(s.kind),
                            "detail": s.detail,
                            "documentation": s.doc
                        }));
                    }
                }
                if !items.is_empty() {
                    return json!(items);
                }
            }
            // Struct fields & extend methods
            if let Some(vs) = doc.symbols.iter().find(|s| s.name == receiver) {
                let tname = vs.detail.split(':').nth(1).map(|t| t.trim()).unwrap_or("");
                if let Some(ts) = doc.symbols.iter().find(|s| s.name == tname && s.kind == "type") {
                    for (fn_, ft) in &ts.fields {
                        items.push(json!({
                            "label": fn_,
                            "kind": 5, // Field
                            "detail": format!("{fn_}: {ft}")
                        }));
                    }
                }
                for ms in doc.symbols.iter().filter(|s| s.owner.as_deref() == Some(tname)) {
                    items.push(json!({
                        "label": ms.name,
                        "kind": 2, // Method
                        "detail": ms.detail,
                        "documentation": ms.doc
                    }));
                }
                if !items.is_empty() {
                    return json!(items);
                }
            }
        }

        for s in &doc.symbols {
            if s.owner.is_none() {
                items.push(json!({
                    "label": s.name,
                    "kind": lsp_kind(s.kind),
                    "detail": s.detail,
                    "documentation": s.doc
                }));
            }
        }
        for kw in [
            "var", "const", "list", "map", "func", "type", "enum", "extend", "use", "pub", "as",
            "if", "else", "match", "for", "in", "while", "loop", "return", "try", "catch", "throw",
            "weak", "async", "await", "spawn", "channel", "mutex", "ext", "window", "stage",
            "print", "assert", "assertEq", "assertNe", "db", "bytes", "csv", "toml", "zip",
            "process", "ws", "http", "fs", "dialog", "clipboard", "texture", "model", "audio",
            "draw", "camera", "light", "hit", "math", "stat", "calc", "vec", "arc",
        ] {
            items.push(json!({ "label": kw, "kind": 14 }));
        }
        json!(items)
    }

    fn hover(&self, uri: &str, line: usize, ch: usize) -> Value {
        let Some(doc) = self.docs.get(uri) else {
            return Value::Null;
        };
        let Some((word, prefix)) = Self::word_at(&doc.text, line, ch) else {
            return Value::Null;
        };
        let mut found: Option<SymbolInfo> = None;
        if let Some(pref) = prefix {
            if let Some(imp_path) = doc.imports.get(&pref) {
                found = self
                    .load_imported_symbols(imp_path)
                    .into_iter()
                    .find(|s| s.name == word && s.is_pub);
            }
        }
        if found.is_none() {
            found = doc.symbols.iter().find(|s| s.name == word).cloned();
        }
        let Some(sym) = found else {
            let ln = doc.text.lines().nth(line).unwrap_or("");
            let chars: Vec<char> = ln.chars().collect();
            let mut end = ch.min(chars.len());
            while end < chars.len() && (chars[end].is_alphanumeric() || chars[end] == '_') {
                end += 1;
            }
            let after: String = chars[end..].iter().collect();
            let after_trim = after.trim_start();
            let is_named_key = after_trim.starts_with(':') || after_trim.starts_with('=');
            let builtin_md = match word.as_str() {
                "type" if is_named_key => Some("**type（命名參數／屬性鍵）** — 用於 `input(type: num, bind: x)`、`input(type = \"text\", bind = x)`、`chart(type = \"line\")` 等；在結構宣告 `type Point { ... }` 中則作為關鍵字。"),
                "type" => Some("**type（雙重用法）**\n\n1. **結構體宣告**：`type Point { x: num, y: num }`（支援泛型 `type Box<T>`）\n2. **命名參數／屬性鍵**：`input(type: num, bind: x)`、`chart(type = \"line\")`（`=` 與 `:` 皆可）"),
                "input" => Some("**input(...)（支援 `=` 與 `:`）** — 讀取輸入並綁定變數，例如 `input(type: num, bind: x)` 或 `input(placeholder = \"分數：\", bind = x)`；對數值變數須搭配 `x.NaN` 檢查。"),
                _ => None,
            };
            if let Some(md) = builtin_md {
                return json!({ "contents": { "kind": "markdown", "value": md } });
            }
            return Value::Null;
        };
        let md = if sym.doc.is_empty() {
            format!("```zheng\n{}\n```", sym.detail)
        } else {
            format!("```zheng\n{}\n```\n\n{}", sym.detail, sym.doc)
        };
        json!({ "contents": { "kind": "markdown", "value": md } })
    }

    fn inlay_hints(&self, uri: &str) -> Value {
        let mut hints = Vec::new();
        let Some(doc) = self.docs.get(uri) else {
            return json!(hints);
        };
        let Ok(tokens) = crate::lexer::tokenize(&doc.text) else {
            return json!(hints);
        };
        let Ok(prog) = crate::parser::parse(&tokens) else {
            return json!(hints);
        };
        for s in &prog.stmts {
            if let Stmt::VarDecl { name, ty: None, init: Some(ie), span, .. } = s {
                let inferred = Self::infer_simple_type(ie);
                if inferred != "any" {
                    let col = span.col.saturating_sub(1) + 4 + name.chars().count();
                    hints.push(json!({
                        "position": { "line": span.line.saturating_sub(1), "character": col },
                        "label": format!(": {inferred}"),
                        "kind": 1
                    }));
                }
            }
        }
        json!(hints)
    }

    pub fn handle_message(&mut self, msg: &Value) -> Vec<Value> {
        let method = msg.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);

        match method {
            "initialize" => vec![json!({
                "jsonrpc": "2.0",
                "id": id.unwrap_or(Value::Null),
                "result": {
                    "capabilities": {
                        "textDocumentSync": 1,
                        "definitionProvider": true,
                        "referencesProvider": true,
                        "renameProvider": true,
                        "hoverProvider": true,
                        "inlayHintProvider": true,
                        "completionProvider": { "triggerCharacters": [".", ":"] }
                    },
                    "serverInfo": { "name": "zheng-lsp", "version": env!("CARGO_PKG_VERSION") }
                }
            })],
            "initialized" => Vec::new(),
            "shutdown" => {
                self.shutdown_requested = true;
                vec![json!({ "jsonrpc": "2.0", "id": id.unwrap_or(Value::Null), "result": Value::Null })]
            }
            "exit" => {
                self.should_exit = true;
                Vec::new()
            }
            "textDocument/didOpen" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                let text = params["textDocument"]["text"].as_str().unwrap_or("");
                self.update_doc(uri, text)
            }
            "textDocument/didChange" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                let text = params["contentChanges"][0]["text"].as_str().unwrap_or("");
                self.update_doc(uri, text)
            }
            "textDocument/didSave" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                let text = params["text"]
                    .as_str()
                    .map(|s| s.to_string())
                    .or_else(|| std::fs::read_to_string(Self::uri_to_path(uri)).ok())
                    .unwrap_or_default();
                self.update_doc(uri, &text)
            }
            "textDocument/didClose" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                self.docs.remove(uri);
                Vec::new()
            }
            "textDocument/definition" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                let line = params["position"]["line"].as_u64().unwrap_or(0) as usize;
                let ch = params["position"]["character"].as_u64().unwrap_or(0) as usize;
                let res = self.find_definition(uri, line, ch);
                vec![json!({ "jsonrpc": "2.0", "id": id.unwrap_or(Value::Null), "result": res })]
            }
            "textDocument/references" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                let line = params["position"]["line"].as_u64().unwrap_or(0) as usize;
                let ch = params["position"]["character"].as_u64().unwrap_or(0) as usize;
                let res = self.find_references(uri, line, ch);
                vec![json!({ "jsonrpc": "2.0", "id": id.unwrap_or(Value::Null), "result": res })]
            }
            "textDocument/rename" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                let line = params["position"]["line"].as_u64().unwrap_or(0) as usize;
                let ch = params["position"]["character"].as_u64().unwrap_or(0) as usize;
                let new_name = params["newName"].as_str().unwrap_or("");
                let res = self.rename_symbol(uri, line, ch, new_name);
                vec![json!({ "jsonrpc": "2.0", "id": id.unwrap_or(Value::Null), "result": res })]
            }
            "textDocument/completion" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                let line = params["position"]["line"].as_u64().unwrap_or(0) as usize;
                let ch = params["position"]["character"].as_u64().unwrap_or(0) as usize;
                let res = self.complete(uri, line, ch);
                vec![json!({ "jsonrpc": "2.0", "id": id.unwrap_or(Value::Null), "result": res })]
            }
            "textDocument/hover" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                let line = params["position"]["line"].as_u64().unwrap_or(0) as usize;
                let ch = params["position"]["character"].as_u64().unwrap_or(0) as usize;
                let res = self.hover(uri, line, ch);
                vec![json!({ "jsonrpc": "2.0", "id": id.unwrap_or(Value::Null), "result": res })]
            }
            "textDocument/inlayHint" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                let res = self.inlay_hints(uri);
                vec![json!({ "jsonrpc": "2.0", "id": id.unwrap_or(Value::Null), "result": res })]
            }
            _ => {
                if let Some(req_id) = id {
                    vec![json!({ "jsonrpc": "2.0", "id": req_id, "result": Value::Null })]
                } else {
                    Vec::new()
                }
            }
        }
    }
}

fn lsp_kind(kind: &str) -> u32 {
    match kind {
        "func" => 3,   // Function
        "method" => 2, // Method
        "type" => 23,  // Struct
        "enum" => 13,  // Enum
        "const" => 21, // Constant
        _ => 6,        // Variable
    }
}

fn loc_json(uri: &str, span: Span) -> Value {
    json!({
        "uri": uri,
        "range": {
            "start": { "line": span.line.saturating_sub(1), "character": span.col.saturating_sub(1) },
            "end": { "line": span.line.saturating_sub(1), "character": span.col.saturating_sub(1) + 1 }
        }
    })
}

fn parse_diag(line: &str) -> Option<(usize, usize, String)> {
    let at_pos = line.find(" at ")?;
    let rest = &line[at_pos + 4..];
    let colon_msg = rest.find(": ")?;
    let coords = &rest[..colon_msg];
    let (ls, cs) = coords.split_once(':')?;
    let ln = ls.parse::<usize>().ok()?.saturating_sub(1);
    let col = cs.parse::<usize>().ok()?.saturating_sub(1);
    Some((ln, col, rest[colon_msg + 2..].to_string()))
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn read_rpc_message<R: BufRead>(reader: &mut R) -> io::Result<Option<Value>> {
    let mut content_length: usize = 0;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            return Ok(None);
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some(val) = trimmed
            .strip_prefix("Content-Length:")
            .or_else(|| trimmed.strip_prefix("content-length:"))
        {
            content_length = val.trim().parse::<usize>().unwrap_or(0);
        }
    }
    if content_length == 0 {
        return Ok(None);
    }
    let mut buf = vec![0u8; content_length];
    reader.read_exact(&mut buf)?;
    let val = serde_json::from_slice(&buf)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(Some(val))
}

pub fn write_rpc_message<W: Write>(writer: &mut W, val: &Value) -> io::Result<()> {
    let body = serde_json::to_string(val)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    write!(writer, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
    writer.flush()
}

pub fn run_stdio_lsp() -> Result<(), String> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = io::BufReader::new(stdin.lock());
    let mut writer = stdout.lock();
    let mut server = LspServer::new();
    while let Some(msg) = read_rpc_message(&mut reader).map_err(|e| e.to_string())? {
        let responses = server.handle_message(&msg);
        for resp in responses {
            write_rpc_message(&mut writer, &resp).map_err(|e| e.to_string())?;
        }
        if server.should_exit {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lsp_diagnostics_definition_references_rename_completion_inlay() {
        let mut srv = LspServer::new();
        let init = srv.handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }));
        assert_eq!(init[0]["result"]["capabilities"]["definitionProvider"], true);
        assert_eq!(init[0]["result"]["capabilities"]["inlayHintProvider"], true);

        let uri = "file:///tmp/test_lsp.bag";
        let src = "<!DOCTYPE app.windows>\n### 計算雙倍值\nfunc dbl(x: num): num {\n    return x * 2\n}\ntype Vec2 {\n    x: num\n    y: num\n}\nvar v: Vec2 = Vec2(x = 3, y = 4)\nvar n = 42\nprint(\"{dbl(n)}\")\n";
        let diags = srv.handle_message(&json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": uri, "languageId": "braiter", "version": 1, "text": src } }
        }));
        assert_eq!(diags[0]["method"], "textDocument/publishDiagnostics");
        assert_eq!(diags[0]["params"]["diagnostics"].as_array().unwrap().len(), 0);

        // Definition for dbl call on line 11 (0-indexed: 11)
        let def = srv.handle_message(&json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/definition",
            "params": { "textDocument": { "uri": uri }, "position": { "line": 11, "character": 9 } }
        }));
        assert_eq!(def[0]["result"]["range"]["start"]["line"], 2);

        // References for dbl
        let refs = srv.handle_message(&json!({
            "jsonrpc": "2.0", "id": 3, "method": "textDocument/references",
            "params": { "textDocument": { "uri": uri }, "position": { "line": 2, "character": 6 } }
        }));
        assert!(refs[0]["result"].as_array().unwrap().len() >= 2);

        // Rename dbl -> twice
        let ren = srv.handle_message(&json!({
            "jsonrpc": "2.0", "id": 4, "method": "textDocument/rename",
            "params": { "textDocument": { "uri": uri }, "position": { "line": 2, "character": 6 }, "newName": "twice" }
        }));
        assert!(ren[0]["result"]["changes"][uri].as_array().unwrap().len() >= 2);

        // Hover on dbl shows ### doc comment
        let hov = srv.handle_message(&json!({
            "jsonrpc": "2.0", "id": 5, "method": "textDocument/hover",
            "params": { "textDocument": { "uri": uri }, "position": { "line": 2, "character": 6 } }
        }));
        assert!(hov[0]["result"]["contents"]["value"].as_str().unwrap().contains("計算雙倍值"));

        // Inlay hint for untyped `var n = 42`
        let hints = srv.handle_message(&json!({
            "jsonrpc": "2.0", "id": 6, "method": "textDocument/inlayHint",
            "params": { "textDocument": { "uri": uri } }
        }));
        assert!(hints[0]["result"].as_array().unwrap().iter().any(|h| h["label"] == ": num"));

        // Struct member completion on `v.`
        let src_dot = format!("{src}v.");
        let _ = srv.handle_message(&json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didChange",
            "params": { "textDocument": { "uri": uri, "version": 2 }, "contentChanges": [{ "text": src_dot }] }
        }));
        let comp = srv.handle_message(&json!({
            "jsonrpc": "2.0", "id": 7, "method": "textDocument/completion",
            "params": { "textDocument": { "uri": uri }, "position": { "line": 12, "character": 2 } }
        }));
        let labels: Vec<&str> = comp[0]["result"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|i| i["label"].as_str())
            .collect();
        assert!(labels.contains(&"x") && labels.contains(&"y"), "labels={labels:?}");

        // Flexible named args: input(type : num, bind: abc) with .NaN guard => 0 diagnostics
        let flex_uri = "file:///flex_input.bag";
        let flex_src = "<!DOCTYPE app.windows>\nvar abc: num = 0\ninput(type : num, bind: abc)\nif abc.NaN {\n    print(\"bad\")\n}\n";
        let flex_diags = srv.handle_message(&json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": flex_uri, "languageId": "braiter", "version": 1, "text": flex_src } }
        }));
        assert_eq!(flex_diags[0]["params"]["diagnostics"].as_array().unwrap().len(), 0, "flex diags={flex_diags:?}");

        // Colon triggers type completion
        let colon_src = "<!DOCTYPE app.windows>\nvar n: ";
        let _ = srv.handle_message(&json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": "file:///colon.bag", "languageId": "braiter", "version": 1, "text": colon_src } }
        }));
        let colon_comp = srv.handle_message(&json!({
            "jsonrpc": "2.0", "id": 8, "method": "textDocument/completion",
            "params": { "textDocument": { "uri": "file:///colon.bag" }, "position": { "line": 1, "character": 7 } }
        }));
        let clabels: Vec<&str> = colon_comp[0]["result"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|i| i["label"].as_str())
            .collect();
        assert!(clabels.contains(&"num") && clabels.contains(&"text"), "clabels={clabels:?}");
    }
}
