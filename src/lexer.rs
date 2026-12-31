use crate::token::{DocType, Span, Token, TokenKind};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexError {
    pub message: String,
    pub span: Span,
}

impl fmt::Display for LexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Lex error at {}:{}: {}",
            self.span.line, self.span.col, self.message
        )
    }
}

impl std::error::Error for LexError {}

struct Lexer<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    line: usize,
    col: usize,
    tokens: Vec<Token>,
    indent_stack: Vec<usize>,
    at_line_start: bool,
    paren_depth: usize,
    brace_depth: usize,
    bracket_depth: usize,
}

impl<'a> Lexer<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
            line: 1,
            col: 1,
            tokens: Vec::new(),
            indent_stack: vec![0],
            at_line_start: true,
            paren_depth: 0,
            brace_depth: 0,
            bracket_depth: 0,
        }
    }

    fn is_eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn peek_byte(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn peek_char(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn advance_char(&mut self) -> Option<char> {
        let ch = self.peek_char()?;
        self.pos += ch.len_utf8();
        if ch == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(ch)
    }

    fn emit(&mut self, kind: TokenKind, line: usize, col: usize) {
        self.tokens.push(Token::new(kind, line, col));
    }

    fn handle_line_indent(&mut self) -> Result<(), LexError> {
        let mut indent_cols = 0usize;
        let start_line = self.line;

        loop {
            match self.peek_byte() {
                Some(b' ') => {
                    self.advance_char();
                    indent_cols += 1;
                }
                Some(b'\t') => {
                    self.advance_char();
                    indent_cols += 4 - (indent_cols % 4);
                }
                Some(b'\r') => {
                    self.advance_char();
                }
                Some(b'\n') => {
                    // Blank line: ignore indentation
                    self.advance_char();
                    indent_cols = 0;
                    continue;
                }
                Some(b'#') => {
                    // Comment-only line: skip to end of line
                    while let Some(c) = self.peek_byte() {
                        if c == b'\n' {
                            break;
                        }
                        self.advance_char();
                    }
                    if self.peek_byte() == Some(b'\n') {
                        self.advance_char();
                    }
                    indent_cols = 0;
                    continue;
                }
                None => {
                    return Ok(());
                }
                Some(_) => break,
            }
        }

        if self.paren_depth == 0 && self.brace_depth == 0 && self.bracket_depth == 0 {
            let current = *self.indent_stack.last().unwrap_or(&0);
            if indent_cols > current {
                self.indent_stack.push(indent_cols);
                self.emit(TokenKind::Indent, start_line, 1);
            } else if indent_cols < current {
                while let Some(&top) = self.indent_stack.last() {
                    if top > indent_cols {
                        self.indent_stack.pop();
                        self.emit(TokenKind::Dedent, start_line, 1);
                    } else {
                        break;
                    }
                }
                if *self.indent_stack.last().unwrap_or(&0) != indent_cols {
                    return Err(LexError {
                        message: format!("Inconsistent indentation ({indent_cols} columns)"),
                        span: Span::new(start_line, 1),
                    });
                }
            }
        }

        self.at_line_start = false;
        Ok(())
    }

    fn scan_doctype(&mut self, line: usize, col: usize) -> Result<TokenKind, LexError> {
        // Consume "<!DOCTYPE"
        let rest = &self.src[self.pos..];
        if !rest.starts_with("<!DOCTYPE") {
            return Err(LexError {
                message: "Expected <!DOCTYPE ...>".to_string(),
                span: Span::new(line, col),
            });
        }
        for _ in 0.."<!DOCTYPE".len() {
            self.advance_char();
        }
        while matches!(self.peek_byte(), Some(b' ' | b'\t')) {
            self.advance_char();
        }
        let target_start = self.pos;
        while let Some(c) = self.peek_char() {
            if c == '>' || c.is_whitespace() {
                break;
            }
            self.advance_char();
        }
        let target = &self.src[target_start..self.pos];
        while matches!(self.peek_byte(), Some(b' ' | b'\t')) {
            self.advance_char();
        }
        if self.peek_byte() != Some(b'>') {
            return Err(LexError {
                message: format!("Unclosed <!DOCTYPE {target}"),
                span: Span::new(line, col),
            });
        }
        self.advance_char(); // '>'

        let dt = match target {
            "web" => DocType::Web,
            "script" | "Zscript" | "Bscript" => DocType::Script,
            "app.windows" => DocType::AppWindows,
            "app.linux" => DocType::AppLinux,
            other => {
                return Err(LexError {
                    message: format!(
                        "Unknown !DOCTYPE '{other}' (expected web, script, app.windows, or app.linux)"
                    ),
                    span: Span::new(line, col),
                });
            }
        };
        Ok(TokenKind::DocType(dt))
    }

    fn scan_string(&mut self, line: usize, col: usize, quote: char) -> Result<String, LexError> {
        self.advance_char(); // opening quote
        let mut out = String::new();
        while let Some(ch) = self.advance_char() {
            if ch == quote {
                return Ok(out);
            }
            match ch {
                '\\' => match self.advance_char() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some('"') => out.push('"'),
                    Some('\'') => out.push('\''),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => {
                        return Err(LexError {
                            message: "Unterminated escape sequence in string".to_string(),
                            span: Span::new(line, col),
                        });
                    }
                },
                '\n' => {
                    return Err(LexError {
                        message: "Unterminated string literal".to_string(),
                        span: Span::new(line, col),
                    });
                }
                other => out.push(other),
            }
        }
        Err(LexError {
            message: "Unterminated string literal".to_string(),
            span: Span::new(line, col),
        })
    }

    fn scan_number(&mut self, line: usize, col: usize) -> Result<TokenKind, LexError> {
        let start = self.pos;
        let mut seen_dot = false;
        while let Some(b) = self.peek_byte() {
            if b.is_ascii_digit() {
                self.advance_char();
            } else if b == b'.' && !seen_dot {
                if self.bytes.get(self.pos + 1).is_some_and(|n| n.is_ascii_digit()) {
                    seen_dot = true;
                    self.advance_char();
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        let raw = &self.src[start..self.pos];
        let val = raw.parse::<f64>().map_err(|_| LexError {
            message: format!("Invalid number literal '{raw}'"),
            span: Span::new(line, col),
        })?;
        Ok(TokenKind::Number(val, raw.to_string()))
    }

    fn is_ident_start(ch: char) -> bool {
        ch.is_ascii_alphabetic() || ch == '_' || ('\u{4E00}'..='\u{9FFF}').contains(&ch)
    }

    fn is_ident_continue(ch: char) -> bool {
        Self::is_ident_start(ch) || ch.is_ascii_digit()
    }

    fn scan_raw_brace_block(
        &mut self,
        label: &str,
        line: usize,
        col: usize,
    ) -> Result<String, LexError> {
        // Consume '{'
        self.advance_char();
        let body_start = self.pos;
        let mut depth = 1usize;

        while let Some(ch) = self.peek_char() {
            match ch {
                '"' | '\'' => {
                    let quote = ch;
                    self.advance_char();
                    while let Some(sc) = self.advance_char() {
                        if sc == '\\' {
                            self.advance_char();
                        } else if sc == quote {
                            break;
                        }
                    }
                }
                '/' if self.bytes.get(self.pos + 1) == Some(&b'/') => {
                    while let Some(c) = self.peek_byte() {
                        if c == b'\n' {
                            break;
                        }
                        self.advance_char();
                    }
                }
                '/' if self.bytes.get(self.pos + 1) == Some(&b'*') => {
                    self.advance_char();
                    self.advance_char();
                    while !self.is_eof() {
                        if self.peek_byte() == Some(b'*')
                            && self.bytes.get(self.pos + 1) == Some(&b'/')
                        {
                            self.advance_char();
                            self.advance_char();
                            break;
                        }
                        self.advance_char();
                    }
                }
                '{' => {
                    depth += 1;
                    self.advance_char();
                }
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        let raw = self.src[body_start..self.pos].to_string();
                        self.advance_char(); // closing '}'
                        return Ok(raw);
                    }
                    self.advance_char();
                }
                _ => {
                    self.advance_char();
                }
            }
        }

        Err(LexError {
            message: format!("Unterminated {label}{{ ... }} block"),
            span: Span::new(line, col),
        })
    }

    fn scan_script_block(&mut self, line: usize, col: usize) -> Result<TokenKind, LexError> {
        let raw = self.scan_raw_brace_block("script", line, col)?;
        let trimmed = raw.trim();
        if trimmed.len() >= 2
            && trimmed.starts_with('"')
            && trimmed.ends_with('"')
            && !trimmed[1..trimmed.len() - 1].contains('"')
        {
            return Ok(TokenKind::ScriptPath(
                trimmed[1..trimmed.len() - 1].to_string(),
            ));
        }
        Ok(TokenKind::ScriptRaw(raw))
    }

    fn keyword_or_ident(word: &str) -> TokenKind {
        match word {
            "var" => TokenKind::Var,
            "const" => TokenKind::Const,
            "list" => TokenKind::List,
            "map" => TokenKind::Map,
            "type" => TokenKind::Type,
            "enum" => TokenKind::Enum,
            "extend" => TokenKind::Extend,
            "func" => TokenKind::Func,
            "return" => TokenKind::Return,
            "if" => TokenKind::If,
            "else" => TokenKind::Else,
            "match" => TokenKind::Match,
            "for" => TokenKind::For,
            "in" => TokenKind::In,
            "while" => TokenKind::While,
            "loop" => TokenKind::Loop,
            "break" => TokenKind::Break,
            "continue" => TokenKind::Continue,
            "and" => TokenKind::And,
            "or" => TokenKind::Or,
            "not" => TokenKind::Not,
            "true" => TokenKind::True,
            "false" => TokenKind::False,
            "null" => TokenKind::Null,
            "undefined" => TokenKind::Undefined,
            "NaN" => TokenKind::NaN,
            "ext" => TokenKind::Ext,
            "use" => TokenKind::Use,
            "pub" => TokenKind::Pub,
            "as" => TokenKind::As,
            "weak" => TokenKind::Weak,
            "async" => TokenKind::Async,
            "await" => TokenKind::Await,
            "spawn" => TokenKind::Spawn,
            _ => TokenKind::Ident(word.to_string()),
        }
    }

    fn run(mut self) -> Result<Vec<Token>, LexError> {
        while !self.is_eof() {
            if self.at_line_start {
                self.handle_line_indent()?;
                if self.is_eof() {
                    break;
                }
            }

            let line = self.line;
            let col = self.col;
            let Some(ch) = self.peek_char() else {
                break;
            };

            match ch {
                ' ' | '\t' | '\r' => {
                    self.advance_char();
                }
                '\n' => {
                    self.advance_char();
                    if self.paren_depth == 0 && self.bracket_depth == 0 {
                        if let Some(last) = self.tokens.last() {
                            if !matches!(
                                last.kind,
                                TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent
                            ) {
                                self.emit(TokenKind::Newline, line, col);
                            }
                        }
                    }
                    self.at_line_start = true;
                }
                '#' => {
                    while let Some(b) = self.peek_byte() {
                        if b == b'\n' {
                            break;
                        }
                        self.advance_char();
                    }
                }
                '<' if self.src[self.pos..].starts_with("<!DOCTYPE") => {
                    let dt = self.scan_doctype(line, col)?;
                    self.emit(dt, line, col);
                }
                '"' => {
                    let s = self.scan_string(line, col, '"')?;
                    self.emit(TokenKind::Str(s), line, col);
                }
                '\'' => {
                    let s = self.scan_string(line, col, '\'')?;
                    self.emit(TokenKind::Str(s), line, col);
                }
                c if c.is_ascii_digit() => {
                    let num = self.scan_number(line, col)?;
                    self.emit(num, line, col);
                }
                ':' => {
                    self.advance_char();
                    self.emit(TokenKind::Colon, line, col);
                }
                ',' => {
                    self.advance_char();
                    self.emit(TokenKind::Comma, line, col);
                }
                '.' => {
                    self.advance_char();
                    self.emit(TokenKind::Dot, line, col);
                }
                ';' => {
                    self.advance_char();
                    self.emit(TokenKind::Semi, line, col);
                }
                '(' => {
                    self.advance_char();
                    self.paren_depth += 1;
                    self.emit(TokenKind::LParen, line, col);
                }
                ')' => {
                    self.advance_char();
                    if self.paren_depth > 0 {
                        self.paren_depth -= 1;
                    }
                    self.emit(TokenKind::RParen, line, col);
                }
                '{' => {
                    self.advance_char();
                    self.brace_depth += 1;
                    self.emit(TokenKind::LBrace, line, col);
                }
                '}' => {
                    self.advance_char();
                    if self.brace_depth > 0 {
                        self.brace_depth -= 1;
                    }
                    self.emit(TokenKind::RBrace, line, col);
                }
                '[' => {
                    self.advance_char();
                    self.bracket_depth += 1;
                    self.emit(TokenKind::LBracket, line, col);
                }
                ']' => {
                    self.advance_char();
                    if self.bracket_depth > 0 {
                        self.bracket_depth -= 1;
                    }
                    self.emit(TokenKind::RBracket, line, col);
                }
                '%' => {
                    self.advance_char();
                    if self.peek_byte() == Some(b'=') {
                        self.advance_char();
                        self.emit(TokenKind::PercentEq, line, col);
                    } else {
                        self.emit(TokenKind::Percent, line, col);
                    }
                }
                '?' => {
                    self.advance_char();
                    if self.peek_byte() == Some(b'?') {
                        self.advance_char();
                        self.emit(TokenKind::QuestionQuestion, line, col);
                    } else {
                        self.emit(TokenKind::Question, line, col);
                    }
                }
                '=' => {
                    self.advance_char();
                    if self.peek_byte() == Some(b'=') {
                        self.advance_char();
                        self.emit(TokenKind::EqEq, line, col);
                    } else if self.peek_byte() == Some(b'>') {
                        self.advance_char();
                        self.emit(TokenKind::FatArrow, line, col);
                    } else {
                        self.emit(TokenKind::Eq, line, col);
                    }
                }
                '!' => {
                    self.advance_char();
                    if self.peek_byte() == Some(b'=') {
                        self.advance_char();
                        self.emit(TokenKind::BangEq, line, col);
                    } else {
                        self.emit(TokenKind::Bang, line, col);
                    }
                }
                '<' => {
                    self.advance_char();
                    if self.peek_byte() == Some(b'=') {
                        self.advance_char();
                        self.emit(TokenKind::LtEq, line, col);
                    } else {
                        self.emit(TokenKind::Lt, line, col);
                    }
                }
                '>' => {
                    self.advance_char();
                    if self.peek_byte() == Some(b'=') {
                        self.advance_char();
                        self.emit(TokenKind::GtEq, line, col);
                    } else {
                        self.emit(TokenKind::Gt, line, col);
                    }
                }
                '+' => {
                    self.advance_char();
                    if self.peek_byte() == Some(b'=') {
                        self.advance_char();
                        self.emit(TokenKind::PlusEq, line, col);
                    } else {
                        self.emit(TokenKind::Plus, line, col);
                    }
                }
                '-' => {
                    self.advance_char();
                    if self.peek_byte() == Some(b'=') {
                        self.advance_char();
                        self.emit(TokenKind::MinusEq, line, col);
                    } else if self.peek_byte() == Some(b'>') {
                        self.advance_char();
                        self.emit(TokenKind::Arrow, line, col);
                    } else {
                        self.emit(TokenKind::Minus, line, col);
                    }
                }
                '*' => {
                    self.advance_char();
                    if self.peek_byte() == Some(b'*') {
                        self.advance_char();
                        self.emit(TokenKind::StarStar, line, col);
                    } else if self.peek_byte() == Some(b'=') {
                        self.advance_char();
                        self.emit(TokenKind::StarEq, line, col);
                    } else {
                        self.emit(TokenKind::Star, line, col);
                    }
                }
                '/' => {
                    if self.bytes.get(self.pos + 1) == Some(&b'*') {
                        self.advance_char(); // '/'
                        self.advance_char(); // '*'
                        let mut closed = false;
                        while !self.is_eof() {
                            if self.peek_byte() == Some(b'*')
                                && self.bytes.get(self.pos + 1) == Some(&b'/')
                            {
                                self.advance_char();
                                self.advance_char();
                                closed = true;
                                break;
                            }
                            self.advance_char();
                        }
                        if !closed {
                            return Err(LexError {
                                message: "Unterminated /* ... */ comment".to_string(),
                                span: Span::new(line, col),
                            });
                        }
                    } else {
                        self.advance_char();
                        if self.peek_byte() == Some(b'=') {
                            self.advance_char();
                            self.emit(TokenKind::SlashEq, line, col);
                        } else {
                            self.emit(TokenKind::Slash, line, col);
                        }
                    }
                }
                c if Self::is_ident_start(c) => {
                    let start = self.pos;
                    self.advance_char();
                    while let Some(nc) = self.peek_char() {
                        if Self::is_ident_continue(nc) {
                            self.advance_char();
                        } else {
                            break;
                        }
                    }
                    let word = &self.src[start..self.pos];
                    if word == "script" || word == "style" {
                        let save_pos = self.pos;
                        let save_line = self.line;
                        let save_col = self.col;
                        while matches!(self.peek_byte(), Some(b' ' | b'\t')) {
                            self.advance_char();
                        }
                        if self.peek_byte() == Some(b'{') {
                            let tok = if word == "script" {
                                self.scan_script_block(line, col)?
                            } else {
                                TokenKind::StyleRaw(self.scan_raw_brace_block("style", line, col)?)
                            };
                            self.emit(tok, line, col);
                            continue;
                        } else if word == "script" && self.peek_byte() == Some(b'(') {
                            let attr_start = self.pos + 1;
                            let mut depth = 0usize;
                            let mut in_str: Option<u8> = None;
                            while let Some(b) = self.peek_byte() {
                                if let Some(q) = in_str {
                                    self.advance_char();
                                    if b == b'\\' {
                                        if self.peek_byte().is_some() {
                                            self.advance_char();
                                        }
                                    } else if b == q {
                                        in_str = None;
                                    }
                                } else {
                                    match b {
                                        b'"' | b'\'' => {
                                            in_str = Some(b);
                                            self.advance_char();
                                        }
                                        b'(' => {
                                            depth += 1;
                                            self.advance_char();
                                        }
                                        b')' => {
                                            depth -= 1;
                                            self.advance_char();
                                            if depth == 0 {
                                                break;
                                            }
                                        }
                                        _ => {
                                            self.advance_char();
                                        }
                                    }
                                }
                            }
                            let attr_end = self.pos.saturating_sub(1);
                            let attrs = self.src[attr_start..attr_end].trim().to_string();
                            while matches!(self.peek_byte(), Some(b' ' | b'\t')) {
                                self.advance_char();
                            }
                            if depth == 0 && self.peek_byte() == Some(b'{') {
                                let body = self.scan_raw_brace_block("script", line, col)?;
                                self.emit(TokenKind::ScriptAttrRaw(attrs, body), line, col);
                                continue;
                            }
                            self.pos = save_pos;
                            self.line = save_line;
                            self.col = save_col;
                        } else {
                            self.pos = save_pos;
                            self.line = save_line;
                            self.col = save_col;
                        }
                    }
                    let kind = Self::keyword_or_ident(word);
                    self.emit(kind, line, col);
                }
                other => {
                    return Err(LexError {
                        message: format!("Unexpected character '{other}'"),
                        span: Span::new(line, col),
                    });
                }
            }
        }

        if let Some(last) = self.tokens.last() {
            if !matches!(
                last.kind,
                TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent
            ) {
                self.emit(TokenKind::Newline, self.line, self.col);
            }
        }
        while self.indent_stack.len() > 1 {
            self.indent_stack.pop();
            self.emit(TokenKind::Dedent, self.line, self.col);
        }
        self.emit(TokenKind::Eof, self.line, self.col);
        Ok(self.tokens)
    }
}

pub fn tokenize(source: &str) -> Result<Vec<Token>, LexError> {
    Lexer::new(source).run()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<TokenKind> {
        tokenize(src)
            .expect("tokenize should succeed")
            .into_iter()
            .map(|t| t.kind)
            .collect()
    }

    #[test]
    fn lex_all_four_doctypes() {
        for (input, expected) in [
            ("<!DOCTYPE web>", DocType::Web),
            ("<!DOCTYPE script>", DocType::Script),
            ("<!DOCTYPE app.windows>", DocType::AppWindows),
            ("<!DOCTYPE app.linux>", DocType::AppLinux),
        ] {
            let ks = kinds(input);
            assert_eq!(ks[0], TokenKind::DocType(expected));
            assert_eq!(*ks.last().unwrap(), TokenKind::Eof);
        }
    }

    #[test]
    fn lex_comments_and_utf8_strings() {
        let src = "<!DOCTYPE app.windows>\n# 這行是註解\nprint(\"你好，臻！\") # 行尾註解\n";
        let ks = kinds(src);
        assert!(ks.contains(&TokenKind::Ident("print".to_string())));
        assert!(ks.contains(&TokenKind::Str("你好，臻！".to_string())));
    }

    #[test]
    fn lex_indent_dedent_and_braces() {
        let src = "<!DOCTYPE app.windows>\nloop:\n\tif temp.NaN {\n\t\tcontinue\n\t}\nprint(\"done\")\n";
        let ks = kinds(src);
        assert!(ks.contains(&TokenKind::Loop));
        assert!(ks.contains(&TokenKind::Colon));
        assert!(ks.contains(&TokenKind::Indent));
        assert!(ks.contains(&TokenKind::Dedent));
        assert!(ks.contains(&TokenKind::LBrace));
        assert!(ks.contains(&TokenKind::RBrace));
        assert!(ks.contains(&TokenKind::NaN));
        assert!(ks.contains(&TokenKind::Continue));
        // Inside braces, indentation must NOT emit spurious Indent/Dedent
        let indent_count = ks.iter().filter(|k| **k == TokenKind::Indent).count();
        let dedent_count = ks.iter().filter(|k| **k == TokenKind::Dedent).count();
        assert_eq!(indent_count, 1);
        assert_eq!(dedent_count, 1);
    }

    #[test]
    fn lex_list_for_and_keywords() {
        let src = "list guess:num\nfor step in 1, 5, 1:\n\tif step == 1 and not false or null != undefined {\n\t\tbreak\n\t}\n";
        let ks = kinds(src);
        assert!(ks.contains(&TokenKind::List));
        assert!(ks.contains(&TokenKind::For));
        assert!(ks.contains(&TokenKind::In));
        assert!(ks.contains(&TokenKind::Comma));
        assert!(ks.contains(&TokenKind::EqEq));
        assert!(ks.contains(&TokenKind::BangEq));
        assert!(ks.contains(&TokenKind::And));
        assert!(ks.contains(&TokenKind::Or));
        assert!(ks.contains(&TokenKind::Not));
        assert!(ks.contains(&TokenKind::Null));
        assert!(ks.contains(&TokenKind::Undefined));
        assert!(ks.contains(&TokenKind::Break));
    }

    #[test]
    fn lex_cjk_identifiers() {
        let src = "var 玩家_v2:num = 10\n";
        let ks = kinds(src);
        assert!(ks.contains(&TokenKind::Ident("玩家_v2".to_string())));
        assert!(ks.contains(&TokenKind::Number(10.0, "10".to_string())));
    }

    #[test]
    fn lex_script_raw_and_path() {
        let raw_src = "script{\n\tconst msg: string = \"hi\";\n\tconsole.log(msg);\n}\n";
        let ks_raw = kinds(raw_src);
        match &ks_raw[0] {
            TokenKind::ScriptRaw(body) => {
                assert!(body.contains("const msg: string = \"hi\";"));
                assert!(body.contains("console.log(msg);"));
            }
            other => panic!("expected ScriptRaw, got {:?}", other),
        }

        let path_src = "script{\"../script/animation.js\"}\n";
        let ks_path = kinds(path_src);
        assert_eq!(
            ks_path[0],
            TokenKind::ScriptPath("../script/animation.js".to_string())
        );
    }

    #[test]
    fn lex_style_raw_block() {
        let src = "<!DOCTYPE web>\nstyle{\n\tbody { color: #333; }\n}\n";
        let ks = kinds(src);
        assert!(ks
            .iter()
            .any(|k| matches!(k, TokenKind::StyleRaw(css) if css.contains("color: #333"))));
    }
}
