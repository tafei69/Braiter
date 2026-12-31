use crate::ast::{
    AssignOp, BinOp, CallArg, EnumVariant, Expr, MatchArm, MatchPattern, Program, Stmt, TypeName,
    UnaryOp, WebAttr, WebMeta, WebNode, WindowWidget,
};
use crate::token::{DocType, Span, Token, TokenKind};
use std::collections::HashSet;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub message: String,
    pub span: Span,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Parse error at {}:{}: {}",
            self.span.line, self.span.col, self.message
        )
    }
}

impl std::error::Error for ParseError {}

const MAX_PARSE_DEPTH: usize = 64;

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    doc_type: DocType,
    components: HashSet<String>,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn new(tokens: &'a [Token]) -> Self {
        Self {
            tokens,
            pos: 0,
            doc_type: DocType::AppWindows,
            components: HashSet::new(),
            depth: 0,
        }
    }

    fn enter_depth(&mut self, span: Span) -> Result<(), ParseError> {
        if self.depth >= MAX_PARSE_DEPTH {
            return Err(ParseError {
                message: "Maximum nesting depth exceeded".to_string(),
                span,
            });
        }
        self.depth += 1;
        Ok(())
    }

    fn peek(&self) -> &Token {
        self.tokens
            .get(self.pos)
            .unwrap_or_else(|| self.tokens.last().expect("tokens non-empty"))
    }

    fn peek_kind(&self) -> &TokenKind {
        &self.peek().kind
    }

    fn peek_at(&self, offset: usize) -> &TokenKind {
        self.tokens
            .get(self.pos + offset)
            .map(|t| &t.kind)
            .unwrap_or(&TokenKind::Eof)
    }

    fn advance(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn skip_newlines(&mut self) {
        while matches!(self.peek_kind(), TokenKind::Newline | TokenKind::Semi) {
            self.advance();
        }
    }

    fn expect(&mut self, expected: TokenKind, label: &str) -> Result<Token, ParseError> {
        if *self.peek_kind() == expected {
            Ok(self.advance())
        } else {
            let tok = self.peek();
            Err(ParseError {
                message: format!("Expected {label}, found {:?}", tok.kind),
                span: tok.span,
            })
        }
    }

    fn named_arg_key_name(kind: &TokenKind) -> Option<String> {
        match kind {
            TokenKind::Ident(n) => Some(n.clone()),
            TokenKind::Type => Some("type".to_string()),
            TokenKind::List => Some("list".to_string()),
            TokenKind::Map => Some("map".to_string()),
            TokenKind::For => Some("for".to_string()),
            TokenKind::In => Some("in".to_string()),
            TokenKind::Match => Some("match".to_string()),
            TokenKind::As => Some("as".to_string()),
            TokenKind::Pub => Some("pub".to_string()),
            TokenKind::Weak => Some("weak".to_string()),
            TokenKind::Async => Some("async".to_string()),
            TokenKind::Await => Some("await".to_string()),
            TokenKind::Spawn => Some("spawn".to_string()),
            _ => None,
        }
    }

    fn expect_attr_sep(&mut self) -> Result<Token, ParseError> {
        if matches!(self.peek_kind(), TokenKind::Eq | TokenKind::Colon) {
            Ok(self.advance())
        } else {
            let tok = self.peek();
            Err(ParseError {
                message: format!("Expected '=' or ':', found {:?}", tok.kind),
                span: tok.span,
            })
        }
    }

    fn parse_program(&mut self) -> Result<Program, ParseError> {
        self.skip_newlines();
        let doc_type = match self.peek_kind() {
            TokenKind::DocType(dt) => {
                let dt = *dt;
                self.advance();
                self.doc_type = dt;
                dt
            }
            _ => {
                return Err(ParseError {
                    message: "Program must start with <!DOCTYPE web|script|app.windows|app.linux>"
                        .to_string(),
                    span: self.peek().span,
                });
            }
        };
        self.skip_newlines();

        let mut web_meta = WebMeta::default();
        let mut stmts = Vec::new();
        let mut web_nodes = Vec::new();

        if doc_type == DocType::Web {
            while !matches!(self.peek_kind(), TokenKind::Eof) {
                self.skip_newlines();
                if matches!(self.peek_kind(), TokenKind::Eof) {
                    break;
                }
                if let TokenKind::Ident(name) = self.peek_kind() {
                    if matches!(name.as_str(), "title" | "css" | "lang" | "icon")
                        && *self.peek_at(1) == TokenKind::Eq
                    {
                        let key = name.clone();
                        self.advance();
                        self.advance(); // '='
                        let val = match self.advance() {
                            Token {
                                kind: TokenKind::Str(s),
                                ..
                            } => s,
                            other => {
                                return Err(ParseError {
                                    message: format!("Expected string literal for '{key}'"),
                                    span: other.span,
                                });
                            }
                        };
                        match key.as_str() {
                            "title" => web_meta.title = Some(val),
                            "css" => web_meta.css.push(val),
                            "lang" => web_meta.lang = Some(val),
                            "icon" => web_meta.icon = Some(val),
                            _ => unreachable!(),
                        }
                        self.skip_newlines();
                        continue;
                    }
                    if name == "meta" && *self.peek_at(1) == TokenKind::LParen {
                        self.advance(); // meta
                        self.advance(); // '('
                        let mut pairs = Vec::new();
                        while *self.peek_kind() != TokenKind::RParen {
                            let mut k = match self.advance() {
                                Token {
                                    kind: TokenKind::Ident(s),
                                    ..
                                } => s,
                                other => {
                                    return Err(ParseError {
                                        message: format!("Expected meta attribute name, found {:?}", other.kind),
                                        span: other.span,
                                    });
                                }
                            };
                            while *self.peek_kind() == TokenKind::Minus {
                                self.advance();
                                if let Token {
                                    kind: TokenKind::Ident(part),
                                    ..
                                } = self.advance()
                                {
                                    k.push('-');
                                    k.push_str(&part);
                                }
                            }
                            self.expect(TokenKind::Eq, "'='")?;
                            let v = match self.advance() {
                                Token {
                                    kind: TokenKind::Str(s),
                                    ..
                                } => s,
                                other => {
                                    return Err(ParseError {
                                        message: format!("Expected string value for meta '{k}'"),
                                        span: other.span,
                                    });
                                }
                            };
                            pairs.push((k, v));
                            if *self.peek_kind() == TokenKind::Comma {
                                self.advance();
                            }
                        }
                        self.expect(TokenKind::RParen, "')'")?;
                        web_meta.metas.push(pairs);
                        self.skip_newlines();
                        continue;
                    }
                }
                let is_web_top_stmt = matches!(
                    self.peek_kind(),
                    TokenKind::Var
                        | TokenKind::Const
                        | TokenKind::List
                        | TokenKind::Map
                        | TokenKind::Type
                        | TokenKind::Enum
                        | TokenKind::Func
                        | TokenKind::Ext
                ) || matches!(
                    self.peek_kind(),
                    TokenKind::Ident(s)
                        if matches!(s.as_str(), "component" | "computed" | "watch" | "ws")
                            || (s == "on" && matches!(self.peek_at(1), TokenKind::Ident(m) if m == "mount"))
                );
                if is_web_top_stmt {
                    stmts.push(self.parse_stmt()?);
                    self.skip_newlines();
                    continue;
                }
                web_nodes.push(self.parse_web_node()?);
                self.skip_newlines();
            }
        } else {
            while !matches!(self.peek_kind(), TokenKind::Eof) {
                self.skip_newlines();
                if matches!(self.peek_kind(), TokenKind::Eof) {
                    break;
                }
                stmts.push(self.parse_stmt()?);
                self.skip_newlines();
            }
        }

        Ok(Program {
            doc_type,
            source_file: "<main>.bag".to_string(),
            web_meta,
            stmts,
            web_nodes,
        })
    }

    fn parse_web_block(&mut self) -> Result<Vec<WebNode>, ParseError> {
        let mut children = Vec::new();
        if *self.peek_kind() == TokenKind::Colon {
            self.advance();
            self.skip_newlines();
            if *self.peek_kind() == TokenKind::Indent {
                self.advance();
                while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                    self.skip_newlines();
                    if matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                        break;
                    }
                    children.push(self.parse_web_node()?);
                    self.skip_newlines();
                }
                if *self.peek_kind() == TokenKind::Dedent {
                    self.advance();
                }
            }
        } else if *self.peek_kind() == TokenKind::LBrace {
            self.advance();
            self.skip_newlines();
            while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                self.skip_newlines();
                if matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                    break;
                }
                children.push(self.parse_web_node()?);
                self.skip_newlines();
            }
            self.expect(TokenKind::RBrace, "'}'")?;
        } else {
            return Err(ParseError {
                message: format!("Expected ':' or '{{' web block, found {:?}", self.peek_kind()),
                span: self.peek().span,
            });
        }
        Ok(children)
    }

    fn parse_web_node(&mut self) -> Result<WebNode, ParseError> {
        match self.peek_kind().clone() {
            TokenKind::If => {
                let tok = self.advance();
                let cond = self.parse_expr()?;
                let then_nodes = self.parse_web_block()?;
                let mut else_nodes = Vec::new();
                self.skip_newlines();
                if *self.peek_kind() == TokenKind::Else {
                    self.advance();
                    if *self.peek_kind() == TokenKind::If {
                        else_nodes.push(self.parse_web_node()?);
                    } else {
                        else_nodes = self.parse_web_block()?;
                    }
                }
                Ok(WebNode::If {
                    cond,
                    then_nodes,
                    else_nodes,
                    span: tok.span,
                })
            }
            TokenKind::Match => {
                let tok = self.advance();
                let subject = self.parse_expr()?;
                let use_brace = if *self.peek_kind() == TokenKind::Colon {
                    self.advance();
                    self.skip_newlines();
                    self.expect(TokenKind::Indent, "indented block after match ':'")?;
                    false
                } else if *self.peek_kind() == TokenKind::LBrace {
                    self.advance();
                    self.skip_newlines();
                    true
                } else {
                    return Err(ParseError {
                        message: "Expected ':' or '{' after match subject".to_string(),
                        span: self.peek().span,
                    });
                };
                let mut arms = Vec::new();
                while !matches!(
                    self.peek_kind(),
                    TokenKind::Dedent | TokenKind::RBrace | TokenKind::Eof
                ) {
                    self.skip_newlines();
                    if matches!(
                        self.peek_kind(),
                        TokenKind::Dedent | TokenKind::RBrace | TokenKind::Eof
                    ) {
                        break;
                    }
                    let pattern = if *self.peek_kind() == TokenKind::Else {
                        self.advance();
                        None
                    } else if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "_") {
                        self.advance();
                        None
                    } else {
                        Some(self.parse_expr()?)
                    };
                    let body = self.parse_web_block()?;
                    arms.push((pattern, body));
                    self.skip_newlines();
                }
                if use_brace {
                    self.expect(TokenKind::RBrace, "'}'")?;
                } else if *self.peek_kind() == TokenKind::Dedent {
                    self.advance();
                }
                Ok(WebNode::Match {
                    subject,
                    arms,
                    span: tok.span,
                })
            }
            TokenKind::For => {
                let tok = self.advance();
                let (var, index_var) = if *self.peek_kind() == TokenKind::LParen {
                    self.advance();
                    let v = match self.advance() {
                        Token {
                            kind: TokenKind::Ident(n),
                            ..
                        } => n,
                        other => {
                            return Err(ParseError {
                                message: "Expected loop variable name".to_string(),
                                span: other.span,
                            });
                        }
                    };
                    self.expect(TokenKind::Comma, "',' before loop index variable")?;
                    let idx = match self.advance() {
                        Token {
                            kind: TokenKind::Ident(n),
                            ..
                        } => n,
                        other => {
                            return Err(ParseError {
                                message: "Expected loop index variable name".to_string(),
                                span: other.span,
                            });
                        }
                    };
                    self.expect(TokenKind::RParen, "')'")?;
                    (v, Some(idx))
                } else {
                    let v = match self.advance() {
                        Token {
                            kind: TokenKind::Ident(n),
                            ..
                        } => n,
                        other => {
                            return Err(ParseError {
                                message: "Expected loop variable name".to_string(),
                                span: other.span,
                            });
                        }
                    };
                    (v, None)
                };
                self.expect(TokenKind::In, "'in'")?;
                let first = self.parse_expr()?;
                if *self.peek_kind() == TokenKind::Comma && index_var.is_none() {
                    self.advance();
                    let end = self.parse_expr()?;
                    self.expect(TokenKind::Comma, "',' after range end")?;
                    let step = self.parse_expr()?;
                    let body = self.parse_web_block()?;
                    Ok(WebNode::ForRange {
                        var,
                        start: first,
                        end,
                        step,
                        body,
                        span: tok.span,
                    })
                } else {
                    let body = self.parse_web_block()?;
                    Ok(WebNode::ForIn {
                        var,
                        index_var,
                        iter: first,
                        body,
                        span: tok.span,
                    })
                }
            }
            TokenKind::ScriptRaw(code) => {
                let tok = self.advance();
                Ok(WebNode::ScriptRaw(code, tok.span))
            }
            TokenKind::ScriptAttrRaw(attrs, code) => {
                let tok = self.advance();
                Ok(WebNode::ScriptAttrRaw {
                    attrs,
                    code,
                    span: tok.span,
                })
            }
            TokenKind::ScriptPath(path) => {
                let tok = self.advance();
                Ok(WebNode::ScriptPath(path, tok.span))
            }
            TokenKind::StyleRaw(css) => {
                let tok = self.advance();
                Ok(WebNode::StyleRaw(css, tok.span))
            }
            TokenKind::Ident(tag) if tag == "include" && matches!(self.peek_at(1), TokenKind::Str(_)) => {
                let tok = self.advance();
                let path = match self.advance() {
                    Token {
                        kind: TokenKind::Str(s),
                        ..
                    } => s,
                    _ => unreachable!(),
                };
                Ok(WebNode::Include(path, tok.span))
            }
            TokenKind::Ident(tag) if tag == "raw" && matches!(self.peek_at(1), TokenKind::Str(_)) => {
                let tok = self.advance();
                let html = match self.advance() {
                    Token {
                        kind: TokenKind::Str(s),
                        ..
                    } => s,
                    _ => unreachable!(),
                };
                Ok(WebNode::RawHtml(html, tok.span))
            }
            TokenKind::Ident(tag)
                if tag == "slot"
                    && !matches!(
                        self.peek_at(1),
                        TokenKind::LParen
                            | TokenKind::Dot
                            | TokenKind::Str(_)
                            | TokenKind::Colon
                            | TokenKind::LBrace
                    ) =>
            {
                let tok = self.advance();
                Ok(WebNode::Slot(tok.span))
            }
            TokenKind::Ident(tag)
                if tag == "router"
                    && matches!(self.peek_at(1), TokenKind::Colon | TokenKind::LBrace) =>
            {
                let tok = self.advance();
                let use_brace = if *self.peek_kind() == TokenKind::Colon {
                    self.advance();
                    self.skip_newlines();
                    self.expect(TokenKind::Indent, "indented block after router ':'")?;
                    false
                } else {
                    self.advance();
                    self.skip_newlines();
                    true
                };
                let mut routes = Vec::new();
                while !matches!(
                    self.peek_kind(),
                    TokenKind::Dedent | TokenKind::RBrace | TokenKind::Eof
                ) {
                    self.skip_newlines();
                    if matches!(
                        self.peek_kind(),
                        TokenKind::Dedent | TokenKind::RBrace | TokenKind::Eof
                    ) {
                        break;
                    }
                    let rt_tok = self.advance();
                    if !matches!(&rt_tok.kind, TokenKind::Ident(s) if s == "route") {
                        return Err(ParseError {
                            message: "Only 'route \"<path>\":' blocks are allowed inside 'router:'"
                                .to_string(),
                            span: rt_tok.span,
                        });
                    }
                    let path = match self.advance() {
                        Token {
                            kind: TokenKind::Str(s),
                            ..
                        } => s,
                        other => {
                            return Err(ParseError {
                                message: "Expected route path string after 'route'".to_string(),
                                span: other.span,
                            });
                        }
                    };
                    let body = self.parse_web_block()?;
                    routes.push((path, body));
                    self.skip_newlines();
                }
                if use_brace {
                    self.expect(TokenKind::RBrace, "'}'")?;
                } else if *self.peek_kind() == TokenKind::Dedent {
                    self.advance();
                }
                Ok(WebNode::Router {
                    routes,
                    span: tok.span,
                })
            }
            TokenKind::Ident(tag) if tag == "chart" && *self.peek_at(1) == TokenKind::LParen => {
                let tok = self.advance();
                self.advance(); // '('
                let mut attrs = Vec::new();
                while *self.peek_kind() != TokenKind::RParen {
                    let key_tok = self.advance();
                    let mut key = match key_tok.kind {
                        TokenKind::Ident(k) => k,
                        TokenKind::Type => "type".to_string(),
                        other => {
                            return Err(ParseError {
                                message: format!("Expected chart attribute name, found {other:?}"),
                                span: key_tok.span,
                            });
                        }
                    };
                    while *self.peek_kind() == TokenKind::Minus {
                        self.advance();
                        if let Token {
                            kind: TokenKind::Ident(part),
                            ..
                        } = self.advance()
                        {
                            key.push('-');
                            key.push_str(&part);
                        }
                    }
                    self.expect(TokenKind::Eq, "'='")?;
                    let val = self.parse_expr()?;
                    attrs.push((key, val));
                    if *self.peek_kind() == TokenKind::Comma {
                        self.advance();
                    }
                }
                self.expect(TokenKind::RParen, "')'")?;
                Ok(WebNode::Chart {
                    attrs,
                    span: tok.span,
                })
            }
            TokenKind::Ident(_) | TokenKind::Map => {
                let tok = self.advance();
                let mut tag = match tok.kind {
                    TokenKind::Ident(s) => s,
                    TokenKind::Map => "map".to_string(),
                    _ => unreachable!(),
                };
                // Support hyphenated custom elements (e.g., my-card, user-badge)
                while *self.peek_kind() == TokenKind::Minus {
                    self.advance();
                    let part = match self.advance().kind {
                        TokenKind::Ident(s) => s,
                        TokenKind::Number(_, raw) => raw,
                        TokenKind::List => "list".to_string(),
                        TokenKind::Map => "map".to_string(),
                        TokenKind::Type => "type".to_string(),
                        other => {
                            return Err(ParseError {
                                message: format!("Expected tag segment after '-', found {other:?}"),
                                span: tok.span,
                            });
                        }
                    };
                    tag.push('-');
                    tag.push_str(&part);
                }

                // Component call detection (declared component or PascalCase name)
                let is_component = self.components.contains(&tag)
                    || tag.chars().next().is_some_and(|c| c.is_ascii_uppercase());
                if is_component && !tag.contains('-') {
                    let mut props = Vec::new();
                    let mut events = Vec::new();
                    if *self.peek_kind() == TokenKind::LParen {
                        self.advance();
                        while *self.peek_kind() != TokenKind::RParen {
                            let key_tok = self.advance();
                            let key = match key_tok.kind {
                                TokenKind::Ident(k) => k,
                                TokenKind::Type => "type".to_string(),
                                other => {
                                    return Err(ParseError {
                                        message: format!("Expected component prop name, found {other:?}"),
                                        span: key_tok.span,
                                    });
                                }
                            };
                            self.expect(TokenKind::Eq, "'='")?;
                            if *self.peek_kind() == TokenKind::LBrace {
                                let body = self.parse_block()?;
                                events.push((key, body));
                            } else {
                                let val = self.parse_expr()?;
                                props.push((key, val));
                            }
                            if *self.peek_kind() == TokenKind::Comma {
                                self.advance();
                            }
                        }
                        self.expect(TokenKind::RParen, "')'")?;
                    }
                    let mut children = Vec::new();
                    if matches!(self.peek_kind(), TokenKind::Colon | TokenKind::LBrace) {
                        children = self.parse_web_block()?;
                    }
                    return Ok(WebNode::ComponentCall {
                        name: tag,
                        props,
                        events,
                        children,
                        span: tok.span,
                    });
                }

                let mut classes = Vec::new();
                while *self.peek_kind() == TokenKind::Dot {
                    self.advance();
                    match self.advance() {
                        Token {
                            kind: TokenKind::Ident(mut cls),
                            ..
                        } => {
                            while *self.peek_kind() == TokenKind::Minus {
                                self.advance();
                                let part = match self.advance().kind {
                                    TokenKind::Ident(s) => s,
                                    TokenKind::Number(_, raw) => raw,
                                    TokenKind::List => "list".to_string(),
                                    TokenKind::Map => "map".to_string(),
                                    TokenKind::Type => "type".to_string(),
                                    TokenKind::If => "if".to_string(),
                                    TokenKind::Else => "else".to_string(),
                                    TokenKind::For => "for".to_string(),
                                    TokenKind::In => "in".to_string(),
                                    TokenKind::Match => "match".to_string(),
                                    TokenKind::Loop => "loop".to_string(),
                                    TokenKind::True => "true".to_string(),
                                    TokenKind::False => "false".to_string(),
                                    other => {
                                        return Err(ParseError {
                                            message: format!("Expected class name segment after '-', found {other:?}"),
                                            span: tok.span,
                                        });
                                    }
                                };
                                cls.push('-');
                                cls.push_str(&part);
                            }
                            classes.push(cls);
                        }
                        other => {
                            return Err(ParseError {
                                message: "Expected class name after '.'".to_string(),
                                span: other.span,
                            });
                        }
                    }
                }

                let mut attrs = Vec::new();
                if *self.peek_kind() == TokenKind::LParen {
                    self.advance();
                    while *self.peek_kind() != TokenKind::RParen {
                        let is_dynamic = if *self.peek_kind() == TokenKind::Colon {
                            self.advance();
                            true
                        } else {
                            false
                        };
                        let key_tok = self.advance();
                        let mut key = match key_tok.kind {
                            TokenKind::Ident(k) => k,
                            TokenKind::Type => "type".to_string(),
                            TokenKind::For => "for".to_string(),
                            TokenKind::List => "list".to_string(),
                            TokenKind::Map => "map".to_string(),
                            other => {
                                return Err(ParseError {
                                    message: format!("Expected attribute name, found {other:?}"),
                                    span: key_tok.span,
                                });
                            }
                        };
                        while *self.peek_kind() == TokenKind::Minus {
                            self.advance();
                            let seg = match self.advance().kind {
                                TokenKind::Ident(part) => part,
                                TokenKind::Number(_, raw) => raw,
                                TokenKind::Type => "type".to_string(),
                                TokenKind::For => "for".to_string(),
                                TokenKind::List => "list".to_string(),
                                TokenKind::Map => "map".to_string(),
                                TokenKind::If => "if".to_string(),
                                TokenKind::Else => "else".to_string(),
                                TokenKind::Match => "match".to_string(),
                                TokenKind::Loop => "loop".to_string(),
                                TokenKind::True => "true".to_string(),
                                TokenKind::False => "false".to_string(),
                                TokenKind::In => "in".to_string(),
                                other => {
                                    return Err(ParseError {
                                        message: format!("Expected attribute segment after '-', found {other:?}"),
                                        span: key_tok.span,
                                    });
                                }
                            };
                            key.push('-');
                            key.push_str(&seg);
                        }
                        if is_dynamic {
                            self.expect_attr_sep()?;
                            let expr = self.parse_expr()?;
                            attrs.push(WebAttr::DynamicAttr { key, expr });
                        } else if key == "onclick" && *self.peek_kind() == TokenKind::LParen {
                            self.advance(); // '('
                            let inner_key = self.advance();
                            if !matches!(&inner_key.kind, TokenKind::Ident(s) if s == "href") {
                                return Err(ParseError {
                                    message: "Expected 'href' inside onclick(...)".to_string(),
                                    span: inner_key.span,
                                });
                            }
                            self.expect_attr_sep()?;
                            let url = match self.advance() {
                                Token {
                                    kind: TokenKind::Str(s),
                                    ..
                                } => s,
                                other => {
                                    return Err(ParseError {
                                        message: "Expected URL string in onclick(href = ...)"
                                            .to_string(),
                                        span: other.span,
                                    });
                                }
                            };
                            self.expect(TokenKind::RParen, "')'")?;
                            attrs.push(WebAttr::OnClickHref(url));
                        } else if key == "onclick"
                            && matches!(self.peek_kind(), TokenKind::Eq | TokenKind::Colon)
                            && *self.peek_at(1) == TokenKind::LBrace
                        {
                            self.advance(); // '=' or ':'
                            let body = self.parse_block()?;
                            attrs.push(WebAttr::OnClickStmts(body));
                        } else if key.starts_with("on")
                            && matches!(self.peek_kind(), TokenKind::Eq | TokenKind::Colon)
                            && *self.peek_at(1) == TokenKind::LBrace
                        {
                            self.advance(); // '=' or ':'
                            let body = self.parse_block()?;
                            attrs.push(WebAttr::EventStmts {
                                event: key,
                                stmts: body,
                            });
                        } else if key == "bind" && matches!(self.peek_kind(), TokenKind::Eq | TokenKind::Colon) {
                            self.advance(); // '=' or ':'
                            let target = match self.advance() {
                                Token {
                                    kind: TokenKind::Ident(id),
                                    ..
                                } => id,
                                other => {
                                    return Err(ParseError {
                                        message: format!("Expected variable name for bind, found {:?}", other.kind),
                                        span: other.span,
                                    });
                                }
                            };
                            attrs.push(WebAttr::Bind(target));
                        } else if matches!(self.peek_kind(), TokenKind::Eq | TokenKind::Colon) {
                            self.advance();
                            let value = match self.advance() {
                                Token {
                                    kind: TokenKind::Str(s),
                                    ..
                                } => s,
                                Token {
                                    kind: TokenKind::Ident(id),
                                    ..
                                } => id,
                                Token {
                                    kind: TokenKind::Number(_, raw),
                                    ..
                                } => raw,
                                Token {
                                    kind: TokenKind::True,
                                    ..
                                } => "true".to_string(),
                                Token {
                                    kind: TokenKind::False,
                                    ..
                                } => "false".to_string(),
                                other => {
                                    return Err(ParseError {
                                        message: format!(
                                            "Expected attribute value for '{key}', found {:?}",
                                            other.kind
                                        ),
                                        span: other.span,
                                    });
                                }
                            };
                            attrs.push(WebAttr::KeyValue { key, value });
                        } else {
                            attrs.push(WebAttr::BoolAttr(key));
                        }
                        if *self.peek_kind() == TokenKind::Comma {
                            self.advance();
                        }
                    }
                    self.expect(TokenKind::RParen, "')'")?;
                }

                let text = if let TokenKind::Str(s) = self.peek_kind().clone() {
                    self.advance();
                    Some(s)
                } else {
                    None
                };

                let mut children = Vec::new();
                if *self.peek_kind() == TokenKind::Colon {
                    self.advance();
                    self.skip_newlines();
                    if *self.peek_kind() == TokenKind::Indent {
                        self.advance();
                        while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                            self.skip_newlines();
                            if matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                                break;
                            }
                            children.push(self.parse_web_node()?);
                            self.skip_newlines();
                        }
                        if *self.peek_kind() == TokenKind::Dedent {
                            self.advance();
                        }
                    }
                } else if *self.peek_kind() == TokenKind::LBrace {
                    self.advance();
                    self.skip_newlines();
                    while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                        self.skip_newlines();
                        if matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                            break;
                        }
                        children.push(self.parse_web_node()?);
                        self.skip_newlines();
                    }
                    self.expect(TokenKind::RBrace, "'}'")?;
                }

                Ok(WebNode::Element {
                    tag,
                    classes,
                    attrs,
                    text,
                    children,
                    span: tok.span,
                })
            }
            other => Err(ParseError {
                message: format!("Expected web element or script block, found {other:?}"),
                span: self.peek().span,
            }),
        }
    }

    fn parse_type_params(&mut self) -> Result<Vec<String>, ParseError> {
        let mut tparams = Vec::new();
        if *self.peek_kind() == TokenKind::Lt {
            self.advance();
            while *self.peek_kind() != TokenKind::Gt && *self.peek_kind() != TokenKind::Eof {
                match self.advance() {
                    Token { kind: TokenKind::Ident(n), .. } => tparams.push(n),
                    other => {
                        return Err(ParseError {
                            message: format!("Expected type parameter name, found {:?}", other.kind),
                            span: other.span,
                        });
                    }
                }
                if *self.peek_kind() == TokenKind::Comma {
                    self.advance();
                } else {
                    break;
                }
            }
            self.expect(TokenKind::Gt, "'>' after type parameters")?;
        }
        Ok(tparams)
    }

    fn parse_type_args(&mut self) -> Result<Vec<TypeName>, ParseError> {
        let mut args = Vec::new();
        self.expect(TokenKind::Lt, "'<'")?;
        while *self.peek_kind() != TokenKind::Gt && *self.peek_kind() != TokenKind::Eof {
            args.push(self.parse_type_name()?);
            if *self.peek_kind() == TokenKind::Comma {
                self.advance();
            } else {
                break;
            }
        }
        self.expect(TokenKind::Gt, "'>'")?;
        Ok(args)
    }

    fn parse_type_name(&mut self) -> Result<TypeName, ParseError> {
        let tok = self.advance();
        let base = match tok.kind {
            TokenKind::Weak => {
                let inner = self.parse_type_name()?;
                TypeName::Weak(Box::new(inner))
            }
            TokenKind::List => {
                if *self.peek_kind() == TokenKind::Lt {
                    let args = self.parse_type_args()?;
                    let inner = args.into_iter().next().unwrap_or(TypeName::Any);
                    TypeName::List(Box::new(inner))
                } else {
                    TypeName::List(Box::new(TypeName::Any))
                }
            }
            TokenKind::Map => {
                if *self.peek_kind() == TokenKind::Lt {
                    let args = self.parse_type_args()?;
                    let val = if args.len() >= 2 {
                        args[1].clone()
                    } else {
                        args.into_iter().next().unwrap_or(TypeName::Any)
                    };
                    TypeName::Map(Box::new(val))
                } else {
                    TypeName::Map(Box::new(TypeName::Any))
                }
            }
            TokenKind::Func => {
                self.expect(TokenKind::LParen, "'(' in function type")?;
                let mut params = Vec::new();
                while *self.peek_kind() != TokenKind::RParen && *self.peek_kind() != TokenKind::Eof {
                    params.push(self.parse_type_name()?);
                    if *self.peek_kind() == TokenKind::Comma {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(TokenKind::RParen, "')' in function type")?;
                let ret = if *self.peek_kind() == TokenKind::Colon {
                    self.advance();
                    self.parse_type_name()?
                } else {
                    TypeName::Num
                };
                TypeName::Func(params, Box::new(ret))
            }
            TokenKind::Ident(s) => match s.as_str() {
                "num" => TypeName::Num,
                "int" => TypeName::Int,
                "text" => TypeName::Text,
                "bool" => TypeName::Bool,
                "any" => TypeName::Any,
                _ => {
                    if *self.peek_kind() == TokenKind::Lt {
                        let args = self.parse_type_args()?;
                        TypeName::Generic(s, args)
                    } else if *self.peek_kind() == TokenKind::Dot {
                        self.advance();
                        let sub = match self.advance() {
                            Token { kind: TokenKind::Ident(n), .. } => n,
                            other => {
                                return Err(ParseError {
                                    message: format!("Expected type name after '.', found {:?}", other.kind),
                                    span: other.span,
                                });
                            }
                        };
                        let qual = format!("{s}.{sub}");
                        if *self.peek_kind() == TokenKind::Lt {
                            let args = self.parse_type_args()?;
                            TypeName::Generic(qual, args)
                        } else {
                            TypeName::Custom(qual)
                        }
                    } else {
                        TypeName::Custom(s)
                    }
                }
            },
            TokenKind::Null => TypeName::Null,
            TokenKind::Undefined => TypeName::Undefined,
            TokenKind::NaN => TypeName::NaN,
            other => {
                return Err(ParseError {
                    message: format!("Expected type name, found {other:?}"),
                    span: tok.span,
                });
            }
        };
        if *self.peek_kind() == TokenKind::Question {
            self.advance();
            Ok(TypeName::Optional(Box::new(base)))
        } else {
            Ok(base)
        }
    }

    fn parse_enum_variant(&mut self) -> Result<EnumVariant, ParseError> {
        let vname = match self.advance() {
            Token { kind: TokenKind::Ident(n), .. } => n,
            other => {
                return Err(ParseError {
                    message: format!("Expected enum variant name, found {:?}", other.kind),
                    span: other.span,
                });
            }
        };
        let mut fields = Vec::new();
        if *self.peek_kind() == TokenKind::LParen {
            self.advance();
            let mut idx = 0usize;
            while *self.peek_kind() != TokenKind::RParen && *self.peek_kind() != TokenKind::Eof {
                if matches!(self.peek_kind(), TokenKind::Ident(_)) && *self.peek_at(1) == TokenKind::Colon {
                    let fname = match self.advance().kind {
                        TokenKind::Ident(s) => s,
                        _ => unreachable!(),
                    };
                    self.advance(); // ':'
                    let fty = self.parse_type_name()?;
                    fields.push((fname, fty));
                } else {
                    let fty = self.parse_type_name()?;
                    fields.push((format!("_{idx}"), fty));
                }
                idx += 1;
                if *self.peek_kind() == TokenKind::Comma {
                    self.advance();
                } else {
                    break;
                }
            }
            self.expect(TokenKind::RParen, "')'")?;
        }
        Ok(EnumVariant { name: vname, fields })
    }

    fn parse_match_pattern(&mut self) -> Result<MatchPattern, ParseError> {
        if *self.peek_kind() == TokenKind::Else {
            self.advance();
            return Ok(MatchPattern::Wildcard);
        }
        if matches!(self.peek_kind(), TokenKind::Ident(n) if n == "_") {
            self.advance();
            return Ok(MatchPattern::Wildcard);
        }
        // EnumName.Variant(a, b) or EnumName.Variant
        if let TokenKind::Ident(first) = self.peek_kind().clone() {
            if *self.peek_at(1) == TokenKind::Dot {
                if let TokenKind::Ident(second) = self.peek_at(2).clone() {
                    if second.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                        && matches!(
                            self.peek_at(3),
                            TokenKind::LParen | TokenKind::LBrace | TokenKind::Colon | TokenKind::Arrow
                        )
                    {
                        self.advance(); // EnumName
                        self.advance(); // '.'
                        self.advance(); // Variant
                        let mut bindings = Vec::new();
                        if *self.peek_kind() == TokenKind::LParen {
                            self.advance();
                            while *self.peek_kind() != TokenKind::RParen && *self.peek_kind() != TokenKind::Eof {
                                if let TokenKind::Ident(b) = self.advance().kind {
                                    bindings.push(b);
                                }
                                if *self.peek_kind() == TokenKind::Comma {
                                    self.advance();
                                } else {
                                    break;
                                }
                            }
                            self.expect(TokenKind::RParen, "')'")?;
                        }
                        return Ok(MatchPattern::Variant {
                            enum_name: Some(first),
                            variant: second,
                            bindings,
                        });
                    }
                }
            }
            // Shorthand Variant(a, b) when Variant starts with uppercase
            if first.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                && *self.peek_at(1) == TokenKind::LParen
            {
                self.advance(); // Variant
                self.advance(); // '('
                let mut bindings = Vec::new();
                while *self.peek_kind() != TokenKind::RParen && *self.peek_kind() != TokenKind::Eof {
                    if let TokenKind::Ident(b) = self.advance().kind {
                        bindings.push(b);
                    }
                    if *self.peek_kind() == TokenKind::Comma {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(TokenKind::RParen, "')'")?;
                return Ok(MatchPattern::Variant {
                    enum_name: None,
                    variant: first,
                    bindings,
                });
            }
        }
        Ok(MatchPattern::Expr(self.parse_expr()?))
    }

    fn looks_like_generic_call(&self) -> bool {
        if *self.peek_kind() != TokenKind::Lt {
            return false;
        }
        let mut depth = 0usize;
        let mut off = 0usize;
        loop {
            match self.peek_at(off) {
                TokenKind::Lt => depth += 1,
                TokenKind::Gt => {
                    if depth == 0 { return false; }
                    depth -= 1;
                    if depth == 0 {
                        return *self.peek_at(off + 1) == TokenKind::LParen;
                    }
                }
                TokenKind::Ident(_) | TokenKind::Comma | TokenKind::Question | TokenKind::List | TokenKind::Map | TokenKind::Colon | TokenKind::LParen | TokenKind::RParen | TokenKind::Func => {}
                _ => return false,
            }
            off += 1;
            if off > 64 { return false; }
        }
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, ParseError> {
        if *self.peek_kind() == TokenKind::LBrace {
            self.advance();
            self.skip_newlines();
            let mut body = Vec::new();
            while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                self.skip_newlines();
                if matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                    break;
                }
                body.push(self.parse_stmt()?);
                self.skip_newlines();
            }
            self.expect(TokenKind::RBrace, "'}'")?;
            return Ok(body);
        }

        if *self.peek_kind() == TokenKind::Colon {
            self.advance();
            self.skip_newlines();
            self.expect(TokenKind::Indent, "indented block")?;
            let mut body = Vec::new();
            while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                self.skip_newlines();
                if matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                    break;
                }
                body.push(self.parse_stmt()?);
                self.skip_newlines();
            }
            if *self.peek_kind() == TokenKind::Dedent {
                self.advance();
            }
            return Ok(body);
        }

        Err(ParseError {
            message: format!("Expected '{{' or ':' block, found {:?}", self.peek_kind()),
            span: self.peek().span,
        })
    }

    fn parse_size_pair(&mut self) -> Result<(f64, f64), ParseError> {
        self.expect(TokenKind::LParen, "'(' before window/stage dimensions")?;
        let w = match self.advance() {
            Token {
                kind: TokenKind::Number(v, _),
                ..
            } => v,
            other => {
                return Err(ParseError {
                    message: format!("Expected width number, found {:?}", other.kind),
                    span: other.span,
                });
            }
        };
        match self.advance() {
            Token {
                kind: TokenKind::Ident(s),
                ..
            } if s == "x" || s == "X" => {}
            Token {
                kind: TokenKind::Comma,
                ..
            } => {}
            other => {
                return Err(ParseError {
                    message: format!("Expected 'x' or ',' between width and height, found {:?}", other.kind),
                    span: other.span,
                });
            }
        }
        let h = match self.advance() {
            Token {
                kind: TokenKind::Number(v, _),
                ..
            } => v,
            other => {
                return Err(ParseError {
                    message: format!("Expected height number, found {:?}", other.kind),
                    span: other.span,
                });
            }
        };
        self.expect(TokenKind::RParen, "')'")?;
        Ok((w, h))
    }

    fn parse_window_children(&mut self) -> Result<Vec<WindowWidget>, ParseError> {
        let mut items = Vec::new();
        if *self.peek_kind() == TokenKind::Colon {
            self.advance();
            self.skip_newlines();
            self.expect(TokenKind::Indent, "indented window widgets")?;
            while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                self.skip_newlines();
                if matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                    break;
                }
                items.push(self.parse_window_widget()?);
                self.skip_newlines();
            }
            if *self.peek_kind() == TokenKind::Dedent {
                self.advance();
            }
        } else if *self.peek_kind() == TokenKind::LBrace {
            self.advance();
            self.skip_newlines();
            while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                self.skip_newlines();
                if matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                    break;
                }
                items.push(self.parse_window_widget()?);
                self.skip_newlines();
            }
            self.expect(TokenKind::RBrace, "'}'")?;
        }
        Ok(items)
    }

    fn parse_window_widget(&mut self) -> Result<WindowWidget, ParseError> {
            if *self.peek_kind() == TokenKind::For {
                let ftok = self.advance();
                let var = match self.advance().kind {
                    TokenKind::Ident(s) => s,
                    other => {
                        return Err(ParseError {
                            message: format!("Expected loop variable after 'for' in window, found {other:?}"),
                            span: ftok.span,
                        });
                    }
                };
                self.expect(TokenKind::In, "'in' in window for")?;
                let list = match self.advance().kind {
                    TokenKind::Ident(s) => s,
                    other => {
                        return Err(ParseError {
                            message: format!("Expected list variable after 'in' in window for, found {other:?}"),
                            span: ftok.span,
                        });
                    }
                };
                let body = self.parse_window_children()?;
                return Ok(WindowWidget::For { var, list, body });
            }
            if *self.peek_kind() == TokenKind::If {
            let if_tok = self.advance();
            let var = match self.advance().kind {
                TokenKind::Ident(s) => s,
                other => {
                    return Err(ParseError {
                        message: format!("Expected variable name after 'if' in window, found {other:?}"),
                        span: if_tok.span,
                    });
                }
            };
            let eq = if *self.peek_kind() == TokenKind::EqEq {
                self.advance();
                let val = match self.advance().kind {
                    TokenKind::Str(s) => s,
                    TokenKind::Number(_, raw) => raw,
                    TokenKind::True => "true".to_string(),
                    TokenKind::False => "false".to_string(),
                    TokenKind::Ident(s) => s,
                    other => {
                        return Err(ParseError {
                            message: format!("Expected comparison value after '==' in window if, found {other:?}"),
                            span: if_tok.span,
                        });
                    }
                };
                Some(val)
            } else {
                None
            };
            let then_widgets = self.parse_window_children()?;
            let mut else_widgets = Vec::new();
            let saved = self.pos;
            self.skip_newlines();
            if *self.peek_kind() == TokenKind::Else {
                self.advance();
                else_widgets = self.parse_window_children()?;
            } else {
                self.pos = saved;
            }
            return Ok(WindowWidget::If {
                var,
                eq,
                then_widgets,
                else_widgets,
            });
        }
        let tok = self.advance();
        let kind = match tok.kind {
            TokenKind::Ident(k) => k,
            other => {
                return Err(ParseError {
                    message: format!("Expected widget name inside window, found {other:?}"),
                    span: tok.span,
                });
            }
        };
        match kind.as_str() {
            "theme" => {
                if *self.peek_kind() == TokenKind::Eq {
                    self.advance();
                }
                let mode = match self.advance().kind {
                    TokenKind::Str(s) => s,
                    TokenKind::Ident(s) => s,
                    _ => "dark".to_string(),
                };
                Ok(WindowWidget::Theme(mode))
            }
            "heading" => {
                let text = match self.advance() {
                    Token { kind: TokenKind::Str(s), .. } => s,
                    other => {
                        return Err(ParseError {
                            message: "Expected string literal after 'heading'".to_string(),
                            span: other.span,
                        });
                    }
                };
                Ok(WindowWidget::Heading(text))
            }
            "label" => {
                let text = match self.advance() {
                    Token { kind: TokenKind::Str(s), .. } => s,
                    other => {
                        return Err(ParseError {
                            message: "Expected string literal after 'label'".to_string(),
                            span: other.span,
                        });
                    }
                };
                Ok(WindowWidget::Label(text))
            }
            "badge" => {
                let text = match self.advance() {
                    Token { kind: TokenKind::Str(s), .. } => s,
                    other => {
                        return Err(ParseError {
                            message: "Expected string literal after 'badge'".to_string(),
                            span: other.span,
                        });
                    }
                };
                Ok(WindowWidget::Badge(text))
            }
            "code" => {
                let text = match self.advance() {
                    Token { kind: TokenKind::Str(s), .. } => s,
                    other => {
                        return Err(ParseError {
                            message: "Expected string literal after 'code'".to_string(),
                            span: other.span,
                        });
                    }
                };
                Ok(WindowWidget::Code(text))
            }
            "spacer" => {
                let h = if *self.peek_kind() == TokenKind::LParen {
                    self.advance();
                    let v = match self.advance().kind {
                        TokenKind::Number(n, _) => n,
                        _ => 8.0,
                    };
                    self.expect(TokenKind::RParen, "')'")?;
                    v
                } else if matches!(self.peek_kind(), TokenKind::Number(_, _)) {
                    match self.advance().kind {
                        TokenKind::Number(n, _) => n,
                        _ => 8.0,
                    }
                } else {
                    8.0
                };
                Ok(WindowWidget::Spacer(h))
            }
            "separator" => Ok(WindowWidget::Separator),
            "progress" => {
                let expr = if *self.peek_kind() == TokenKind::LParen {
                    self.advance();
                    let e = self.parse_expr()?;
                    self.expect(TokenKind::RParen, "')'")?;
                    e
                } else {
                    self.parse_expr()?
                };
                Ok(WindowWidget::Progress(expr))
            }
            "chart" => {
                let title = if matches!(self.peek_kind(), TokenKind::Str(_)) {
                    match self.advance().kind {
                        TokenKind::Str(s) => s,
                        _ => String::new(),
                    }
                } else {
                    String::new()
                };
                let mut data = String::new();
                if *self.peek_kind() == TokenKind::LParen {
                    self.advance();
                    while *self.peek_kind() != TokenKind::RParen {
                        if let Some(k) = Self::named_arg_key_name(self.peek_kind()) {
                            self.advance();
                            self.expect_attr_sep()?;
                            if let TokenKind::Ident(v) = self.advance().kind {
                                if k == "data" || k == "bind" {
                                    data = v;
                                }
                            }
                        } else {
                            let _ = self.advance();
                        }
                        if *self.peek_kind() == TokenKind::Comma {
                            self.advance();
                        }
                    }
                    self.expect(TokenKind::RParen, "')'")?;
                }
                Ok(WindowWidget::Chart { title, data })
            }
            "input" | "textarea" => {
                let is_textarea = kind == "textarea";
                let mut placeholder = String::new();
                let mut bind = String::new();
                self.expect(TokenKind::LParen, "'(' after input/textarea")?;
                while *self.peek_kind() != TokenKind::RParen {
                    let k = match Self::named_arg_key_name(self.peek_kind()) {
                        Some(s) => {
                            self.advance();
                            s
                        }
                        None => {
                            let other = self.advance();
                            return Err(ParseError {
                                message: format!("Expected option name, found {:?}", other.kind),
                                span: other.span,
                            });
                        }
                    };
                    self.expect_attr_sep()?;
                    match k.as_str() {
                        "placeholder" => {
                            if let TokenKind::Str(s) = self.advance().kind {
                                placeholder = s;
                            }
                        }
                        "bind" => {
                            if let TokenKind::Ident(s) = self.advance().kind {
                                bind = s;
                            }
                        }
                        _ => {
                            let _ = self.advance();
                        }
                    }
                    if *self.peek_kind() == TokenKind::Comma {
                        self.advance();
                    }
                }
                self.expect(TokenKind::RParen, "')'")?;
                if is_textarea {
                    Ok(WindowWidget::Textarea { placeholder, bind })
                } else {
                    Ok(WindowWidget::Input { placeholder, bind })
                }
            }
            "select" => {
                let label = if matches!(self.peek_kind(), TokenKind::Str(_)) {
                    match self.advance().kind {
                        TokenKind::Str(s) => s,
                        _ => String::new(),
                    }
                } else {
                    String::new()
                };
                let mut options = Vec::new();
                let mut bind = String::new();
                self.expect(TokenKind::LParen, "'(' after select")?;
                while *self.peek_kind() != TokenKind::RParen {
                    if let Some(k) = Self::named_arg_key_name(self.peek_kind()) {
                        self.advance();
                        self.expect_attr_sep()?;
                        match k.as_str() {
                            "options" => {
                                self.expect(TokenKind::LBracket, "'[' for select options")?;
                                while !matches!(self.peek_kind(), TokenKind::RBracket | TokenKind::Eof) {
                                    if let TokenKind::Str(s) = self.advance().kind {
                                        options.push(s);
                                    }
                                    if *self.peek_kind() == TokenKind::Comma {
                                        self.advance();
                                    }
                                }
                                self.expect(TokenKind::RBracket, "']'")?;
                            }
                            "bind" => {
                                if let TokenKind::Ident(s) = self.advance().kind {
                                    bind = s;
                                }
                            }
                            _ => {
                                let _ = self.advance();
                            }
                        }
                    }
                    if *self.peek_kind() == TokenKind::Comma {
                        self.advance();
                    }
                }
                self.expect(TokenKind::RParen, "')'")?;
                Ok(WindowWidget::Select { label, options, bind })
            }
            "radio" => {
                let label = match self.advance().kind {
                    TokenKind::Str(s) => s,
                    _ => String::new(),
                };
                let mut value = String::new();
                let mut bind = String::new();
                self.expect(TokenKind::LParen, "'(' after radio")?;
                while *self.peek_kind() != TokenKind::RParen {
                    if let Some(k) = Self::named_arg_key_name(self.peek_kind()) {
                        self.advance();
                        self.expect_attr_sep()?;
                        match k.as_str() {
                            "value" => {
                                if let TokenKind::Str(s) = self.advance().kind {
                                    value = s;
                                }
                            }
                            "bind" => {
                                if let TokenKind::Ident(s) = self.advance().kind {
                                    bind = s;
                                }
                            }
                            _ => {
                                let _ = self.advance();
                            }
                        }
                    }
                    if *self.peek_kind() == TokenKind::Comma {
                        self.advance();
                    }
                }
                self.expect(TokenKind::RParen, "')'")?;
                Ok(WindowWidget::Radio { label, value, bind })
            }
            "checkbox" => {
                let label = match self.advance().kind {
                    TokenKind::Str(s) => s,
                    _ => String::new(),
                };
                let mut bind = String::new();
                if *self.peek_kind() == TokenKind::LParen {
                    self.advance();
                    while *self.peek_kind() != TokenKind::RParen {
                        if let Some(k) = Self::named_arg_key_name(self.peek_kind()) {
                            self.advance();
                            self.expect_attr_sep()?;
                            if let TokenKind::Ident(v) = self.advance().kind {
                                if k == "bind" {
                                    bind = v;
                                }
                            }
                        } else {
                            let _ = self.advance();
                        }
                        if *self.peek_kind() == TokenKind::Comma {
                            self.advance();
                        }
                    }
                    self.expect(TokenKind::RParen, "')'")?;
                }
                Ok(WindowWidget::Checkbox { label, bind })
            }
            "slider" => {
                let label = match self.advance().kind {
                    TokenKind::Str(s) => s,
                    _ => String::new(),
                };
                let mut min = 0.0;
                let mut max = 100.0;
                let mut bind = String::new();
                self.expect(TokenKind::LParen, "'(' after slider")?;
                while *self.peek_kind() != TokenKind::RParen {
                    if let Some(k) = Self::named_arg_key_name(self.peek_kind()) {
                        self.advance();
                        self.expect_attr_sep()?;
                        match k.as_str() {
                            "min" => {
                                if let TokenKind::Number(v, _) = self.advance().kind {
                                    min = v;
                                }
                            }
                            "max" => {
                                if let TokenKind::Number(v, _) = self.advance().kind {
                                    max = v;
                                }
                            }
                            "bind" => {
                                if let TokenKind::Ident(s) = self.advance().kind {
                                    bind = s;
                                }
                            }
                            _ => {
                                let _ = self.advance();
                            }
                        }
                    }
                    if *self.peek_kind() == TokenKind::Comma {
                        self.advance();
                    }
                }
                self.expect(TokenKind::RParen, "')'")?;
                Ok(WindowWidget::Slider {
                    label,
                    min,
                    max,
                    bind,
                })
            }
            "row" => Ok(WindowWidget::Row(self.parse_window_children()?)),
            "col" => Ok(WindowWidget::Col(self.parse_window_children()?)),
            "card" => {
                let title = if matches!(self.peek_kind(), TokenKind::Str(_)) {
                    match self.advance().kind {
                        TokenKind::Str(s) => s,
                        _ => String::new(),
                    }
                } else {
                    String::new()
                };
                let children = self.parse_window_children()?;
                Ok(WindowWidget::Card { title, children })
            }
            "scroll" => {
                let mut height = 200.0;
                if *self.peek_kind() == TokenKind::LParen {
                    self.advance();
                    while *self.peek_kind() != TokenKind::RParen {
                        if let Some(k) = Self::named_arg_key_name(self.peek_kind()) {
                            self.advance();
                            self.expect_attr_sep()?;
                            if let TokenKind::Number(v, _) = self.advance().kind {
                                if k == "height" {
                                    height = v;
                                }
                            }
                        } else {
                            let _ = self.advance();
                        }
                        if *self.peek_kind() == TokenKind::Comma {
                            self.advance();
                        }
                    }
                    self.expect(TokenKind::RParen, "')'")?;
                }
                let children = self.parse_window_children()?;
                Ok(WindowWidget::Scroll { height, children })
            }
            "tabs" => {
                let mut bind = String::new();
                if *self.peek_kind() == TokenKind::LParen {
                    self.advance();
                    while *self.peek_kind() != TokenKind::RParen {
                        if let Some(k) = Self::named_arg_key_name(self.peek_kind()) {
                            self.advance();
                            self.expect_attr_sep()?;
                            if let TokenKind::Ident(v) = self.advance().kind {
                                if k == "bind" {
                                    bind = v;
                                }
                            }
                        } else {
                            let _ = self.advance();
                        }
                        if *self.peek_kind() == TokenKind::Comma {
                            self.advance();
                        }
                    }
                    self.expect(TokenKind::RParen, "')'")?;
                }
                let mut tabs = Vec::new();
                if *self.peek_kind() == TokenKind::Colon {
                    self.advance();
                    self.skip_newlines();
                    self.expect(TokenKind::Indent, "indented tab blocks")?;
                    while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                        self.skip_newlines();
                        if matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                            break;
                        }
                        let ttok = self.advance();
                        if !matches!(&ttok.kind, TokenKind::Ident(n) if n == "tab") {
                            return Err(ParseError {
                                message: format!("Expected 'tab' inside tabs, found {:?}", ttok.kind),
                                span: ttok.span,
                            });
                        }
                        let tab_title = match self.advance().kind {
                            TokenKind::Str(s) => s,
                            other => {
                                return Err(ParseError {
                                    message: format!("Expected tab title string, found {other:?}"),
                                    span: ttok.span,
                                });
                            }
                        };
                        let children = self.parse_window_children()?;
                        tabs.push((tab_title, children));
                        self.skip_newlines();
                    }
                    if *self.peek_kind() == TokenKind::Dedent {
                        self.advance();
                    }
                }
                Ok(WindowWidget::Tabs { bind, tabs })
            }
            "button" | "item" => {
                let label = match self.advance() {
                    Token { kind: TokenKind::Str(s), .. } => s,
                    other => {
                        return Err(ParseError {
                            message: "Expected button/item text string".to_string(),
                            span: other.span,
                        });
                    }
                };
                self.expect(TokenKind::Arrow, "'->' after button/item label")?;
                let body = if *self.peek_kind() == TokenKind::LBrace {
                    self.parse_block()?
                } else {
                    vec![self.parse_stmt()?]
                };
                Ok(WindowWidget::Button { label, body })
            }
            "menubar" => {
                let mut menus = Vec::new();
                if *self.peek_kind() == TokenKind::Colon {
                    self.advance();
                    self.skip_newlines();
                    self.expect(TokenKind::Indent, "indented menu blocks")?;
                    while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                        self.skip_newlines();
                        if matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                            break;
                        }
                        let mtok = self.advance();
                        if !matches!(&mtok.kind, TokenKind::Ident(n) if n == "menu") {
                            return Err(ParseError {
                                message: format!("Expected 'menu' inside menubar, found {:?}", mtok.kind),
                                span: mtok.span,
                            });
                        }
                        let mtitle = match self.advance().kind {
                            TokenKind::Str(s) => s,
                            other => {
                                return Err(ParseError {
                                    message: format!("Expected menu title string, found {other:?}"),
                                    span: mtok.span,
                                });
                            }
                        };
                        let items = self.parse_window_children()?;
                        menus.push((mtitle, items));
                        self.skip_newlines();
                    }
                    if *self.peek_kind() == TokenKind::Dedent {
                        self.advance();
                    }
                }
                Ok(WindowWidget::MenuBar(menus))
            }
            "contextmenu" => {
                let label = match self.advance().kind {
                    TokenKind::Str(s) => s,
                    _ => "右鍵選單".to_string(),
                };
                let items = self.parse_window_children()?;
                Ok(WindowWidget::ContextMenu { label, items })
            }
            "table" => {
                let mut headers = Vec::new();
                let mut rows_var = String::new();
                let mut height = 240.0;
                if *self.peek_kind() == TokenKind::LParen {
                    self.advance();
                    while *self.peek_kind() != TokenKind::RParen {
                        if let Some(k) = Self::named_arg_key_name(self.peek_kind()) {
                            self.advance();
                            self.expect_attr_sep()?;
                            match k.as_str() {
                                "headers" => {
                                    if *self.peek_kind() == TokenKind::LBracket {
                                        self.advance();
                                        while *self.peek_kind() != TokenKind::RBracket {
                                            if let TokenKind::Str(s) = self.advance().kind {
                                                headers.push(s);
                                            }
                                            if *self.peek_kind() == TokenKind::Comma {
                                                self.advance();
                                            }
                                        }
                                        self.expect(TokenKind::RBracket, "']'")?;
                                    }
                                }
                                "rows" => {
                                    if let TokenKind::Ident(v) = self.advance().kind {
                                        rows_var = v;
                                    }
                                }
                                "height" => {
                                    if let TokenKind::Number(v, _) = self.advance().kind {
                                        height = v;
                                    }
                                }
                                _ => {
                                    let _ = self.advance();
                                }
                            }
                        }
                        if *self.peek_kind() == TokenKind::Comma {
                            self.advance();
                        }
                    }
                    self.expect(TokenKind::RParen, "')'")?;
                }
                Ok(WindowWidget::Table { headers, rows_var, height })
            }
            "canvas" => {
                let mut width = 360.0;
                let mut height = 180.0;
                let mut cmds_var = String::new();
                if *self.peek_kind() == TokenKind::LParen {
                    self.advance();
                    while *self.peek_kind() != TokenKind::RParen {
                        if let Some(k) = Self::named_arg_key_name(self.peek_kind()) {
                            self.advance();
                            self.expect_attr_sep()?;
                            match k.as_str() {
                                "width" => {
                                    if let TokenKind::Number(v, _) = self.advance().kind { width = v; }
                                }
                                "height" => {
                                    if let TokenKind::Number(v, _) = self.advance().kind { height = v; }
                                }
                                "cmds" => {
                                    if let TokenKind::Ident(v) = self.advance().kind { cmds_var = v; }
                                }
                                _ => { let _ = self.advance(); }
                            }
                        }
                        if *self.peek_kind() == TokenKind::Comma {
                            self.advance();
                        }
                    }
                    self.expect(TokenKind::RParen, "')'")?;
                }
                Ok(WindowWidget::Canvas { width, height, cmds_var })
            }
            "shortcut" => {
                let key = match self.advance().kind {
                    TokenKind::Str(s) => s,
                    other => {
                        return Err(ParseError {
                            message: format!("Expected shortcut key string, found {other:?}"),
                            span: tok.span,
                        });
                    }
                };
                self.expect(TokenKind::Arrow, "'->' after shortcut key")?;
                let body = if *self.peek_kind() == TokenKind::LBrace {
                    self.parse_block()?
                } else {
                    vec![self.parse_stmt()?]
                };
                Ok(WindowWidget::Shortcut { key, body })
            }
            other => Err(ParseError {
                message: format!("Unknown window widget '{other}'"),
                span: tok.span,
            }),
        }
    }

    fn parse_stmt(&mut self) -> Result<Stmt, ParseError> {
        let span = self.peek().span;
        self.enter_depth(span)?;
        let res = self.parse_stmt_inner();
        self.depth -= 1;
        res
    }

    fn parse_stmt_inner(&mut self) -> Result<Stmt, ParseError> {
        let span = self.peek().span;
        match self.peek_kind().clone() {
            TokenKind::Ext => {
                self.advance();
                let mut name = match self.advance() {
                    Token {
                        kind: TokenKind::Ident(n),
                        ..
                    } => n,
                    other => {
                        return Err(ParseError {
                            message: "Expected extension name after 'ext'".to_string(),
                            span: other.span,
                        });
                    }
                };
                while *self.peek_kind() == TokenKind::Dot {
                    self.advance();
                    let part = match self.advance() {
                        Token {
                            kind: TokenKind::Ident(n),
                            ..
                        } => n,
                        Token {
                            kind: TokenKind::Number(_, mut raw),
                            span: num_span,
                        } => {
                            let mut end_col = num_span.col + raw.len();
                            while let TokenKind::Ident(suffix) = self.peek_kind().clone() {
                                let next_span = self.peek().span;
                                if next_span.line == num_span.line && next_span.col == end_col {
                                    self.advance();
                                    end_col += suffix.len();
                                    raw.push_str(&suffix);
                                } else {
                                    break;
                                }
                            }
                            raw
                        }
                        other => {
                            return Err(ParseError {
                                message: "Expected extension segment after '.'".to_string(),
                                span: other.span,
                            });
                        }
                    };
                    name.push('.');
                    name.push_str(&part);
                }
                Ok(Stmt::Ext { name, span })
            }
            TokenKind::Var | TokenKind::Const => {
                let is_const = self.advance().kind == TokenKind::Const;
                let name = match self.advance() {
                    Token {
                        kind: TokenKind::Ident(n),
                        ..
                    } => n,
                    other => {
                        return Err(ParseError {
                            message: "Expected variable name".to_string(),
                            span: other.span,
                        });
                    }
                };
                let ty = if *self.peek_kind() == TokenKind::Colon {
                    self.advance();
                    Some(self.parse_type_name()?)
                } else {
                    None
                };
                let init = if *self.peek_kind() == TokenKind::Eq {
                    self.advance();
                    Some(self.parse_expr()?)
                } else {
                    None
                };
                Ok(Stmt::VarDecl {
                    is_const,
                    name,
                    ty,
                    init,
                    span,
                })
            }
            TokenKind::List => {
                self.advance();
                let (name, elem_ty) = if *self.peek_kind() == TokenKind::Lt {
                    self.advance();
                    let ty = self.parse_type_name()?;
                    self.expect(TokenKind::Gt, "'>' after list element type")?;
                    let n = match self.advance() {
                        Token {
                            kind: TokenKind::Ident(n),
                            ..
                        } => n,
                        other => {
                            return Err(ParseError {
                                message: "Expected list name".to_string(),
                                span: other.span,
                            });
                        }
                    };
                    (n, ty)
                } else {
                    let n = match self.advance() {
                        Token {
                            kind: TokenKind::Ident(n),
                            ..
                        } => n,
                        other => {
                            return Err(ParseError {
                                message: "Expected list name".to_string(),
                                span: other.span,
                            });
                        }
                    };
                    self.expect(TokenKind::Colon, "':' before list element type")?;
                    let ty = self.parse_type_name()?;
                    (n, ty)
                };
                let mut init = Vec::new();
                if *self.peek_kind() == TokenKind::Eq {
                    self.advance();
                    self.expect(TokenKind::LBracket, "'[' for list literal")?;
                    while *self.peek_kind() != TokenKind::RBracket {
                        init.push(self.parse_expr()?);
                        if *self.peek_kind() == TokenKind::Comma {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    self.expect(TokenKind::RBracket, "']'")?;
                }
                Ok(Stmt::ListDecl {
                    name,
                    elem_ty,
                    init,
                    span,
                })
            }
            TokenKind::Map => {
                self.advance();
                let (name, val_ty) = if *self.peek_kind() == TokenKind::Lt {
                    self.advance();
                    let first_ty = self.parse_type_name()?;
                    let ty = if *self.peek_kind() == TokenKind::Comma {
                        self.advance();
                        self.parse_type_name()?
                    } else {
                        first_ty
                    };
                    self.expect(TokenKind::Gt, "'>' after map type")?;
                    let n = match self.advance() {
                        Token {
                            kind: TokenKind::Ident(n),
                            ..
                        } => n,
                        other => {
                            return Err(ParseError {
                                message: "Expected map name".to_string(),
                                span: other.span,
                            });
                        }
                    };
                    (n, ty)
                } else {
                    let n = match self.advance() {
                        Token {
                            kind: TokenKind::Ident(n),
                            ..
                        } => n,
                        other => {
                            return Err(ParseError {
                                message: "Expected map name".to_string(),
                                span: other.span,
                            });
                        }
                    };
                    self.expect(TokenKind::Colon, "':' before map value type")?;
                    let ty = self.parse_type_name()?;
                    (n, ty)
                };
                let mut init = Vec::new();
                if *self.peek_kind() == TokenKind::Eq {
                    self.advance();
                    self.expect(TokenKind::LBrace, "'{' for map literal")?;
                    self.skip_newlines();
                    while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                        self.skip_newlines();
                        if matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                            break;
                        }
                        let key = self.parse_expr()?;
                        self.expect(TokenKind::Colon, "':' after map key")?;
                        let val = self.parse_expr()?;
                        init.push((key, val));
                        if *self.peek_kind() == TokenKind::Comma {
                            self.advance();
                        }
                        self.skip_newlines();
                    }
                    self.expect(TokenKind::RBrace, "'}'")?;
                }
                Ok(Stmt::MapDecl {
                    name,
                    val_ty,
                    init,
                    span,
                })
            }
            TokenKind::Pub => {
                self.advance();
                let inner = self.parse_stmt()?;
                Ok(Stmt::Pub(Box::new(inner)))
            }
            TokenKind::Async => {
                self.advance();
                if *self.peek_kind() != TokenKind::Func {
                    return Err(ParseError {
                        message: "Expected 'func' after 'async'".to_string(),
                        span,
                    });
                }
                let inner = self.parse_stmt()?;
                if let Stmt::FuncDecl {
                    name,
                    type_params,
                    params,
                    ret_ty,
                    body,
                    span: fspan,
                } = inner
                {
                    let inner_ret = ret_ty.unwrap_or(TypeName::Num);
                    let wrapped_ret = TypeName::Generic("Task".to_string(), vec![inner_ret.clone()]);
                    let cl = Expr::Closure {
                        params: Vec::new(),
                        ret_ty: Some(inner_ret),
                        body,
                        span: fspan,
                    };
                    let sp = Expr::Spawn(Box::new(cl));
                    return Ok(Stmt::FuncDecl {
                        name,
                        type_params,
                        params,
                        ret_ty: Some(wrapped_ret),
                        body: vec![Stmt::Return(Some(sp), fspan)],
                        span: fspan,
                    });
                }
                Ok(inner)
            }
            TokenKind::Use => {
                self.advance();
                let path = match self.advance() {
                    Token {
                        kind: TokenKind::Str(p),
                        ..
                    } => p,
                    other => {
                        return Err(ParseError {
                            message: format!("Expected module path string after 'use', found {:?}", other.kind),
                            span: other.span,
                        });
                    }
                };
                let alias = if *self.peek_kind() == TokenKind::As {
                    self.advance();
                    match self.advance() {
                        Token { kind: TokenKind::Ident(a), .. } => Some(a),
                        other => {
                            return Err(ParseError {
                                message: format!("Expected alias identifier after 'as', found {:?}", other.kind),
                                span: other.span,
                            });
                        }
                    }
                } else {
                    None
                };
                Ok(Stmt::Use { path, alias, span })
            }
            TokenKind::Extend => {
                self.advance();
                let type_name = match self.advance() {
                    Token {
                        kind: TokenKind::Ident(n),
                        ..
                    } => n,
                    other => {
                        return Err(ParseError {
                            message: format!("Expected type name after 'extend', found {:?}", other.kind),
                            span: other.span,
                        });
                    }
                };
                let type_params = self.parse_type_params()?;
                let methods = self.parse_block()?;
                Ok(Stmt::ExtendDecl {
                    type_name,
                    type_params,
                    methods,
                    span,
                })
            }
            TokenKind::Enum => {
                self.advance();
                let name = match self.advance() {
                    Token { kind: TokenKind::Ident(n), .. } => n,
                    other => {
                        return Err(ParseError {
                            message: "Expected enum name".to_string(),
                            span: other.span,
                        });
                    }
                };
                let type_params = self.parse_type_params()?;
                let mut variants = Vec::new();
                if *self.peek_kind() == TokenKind::LBrace {
                    self.advance();
                    self.skip_newlines();
                    while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                        self.skip_newlines();
                        if matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                            break;
                        }
                        variants.push(self.parse_enum_variant()?);
                        if *self.peek_kind() == TokenKind::Comma {
                            self.advance();
                        }
                        self.skip_newlines();
                    }
                    self.expect(TokenKind::RBrace, "'}'")?;
                } else if *self.peek_kind() == TokenKind::Colon {
                    self.advance();
                    self.skip_newlines();
                    self.expect(TokenKind::Indent, "indented enum variants")?;
                    while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                        self.skip_newlines();
                        if matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                            break;
                        }
                        variants.push(self.parse_enum_variant()?);
                        if *self.peek_kind() == TokenKind::Comma {
                            self.advance();
                        }
                        self.skip_newlines();
                    }
                    if *self.peek_kind() == TokenKind::Dedent {
                        self.advance();
                    }
                } else {
                    return Err(ParseError {
                        message: "Expected '{' or ':' after enum name".to_string(),
                        span: self.peek().span,
                    });
                }
                Ok(Stmt::EnumDecl {
                    name,
                    type_params,
                    variants,
                    span,
                })
            }
            TokenKind::Type => {
                self.advance();
                let name = match self.advance() {
                    Token {
                        kind: TokenKind::Ident(n),
                        ..
                    } => n,
                    other => {
                        return Err(ParseError {
                            message: "Expected struct/type name".to_string(),
                            span: other.span,
                        });
                    }
                };
                let type_params = self.parse_type_params()?;
                let mut fields = Vec::new();
                if *self.peek_kind() == TokenKind::LBrace {
                    self.advance();
                    self.skip_newlines();
                    while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                        self.skip_newlines();
                        if matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                            break;
                        }
                        let fname = match self.advance() {
                            Token {
                                kind: TokenKind::Ident(n),
                                ..
                            } => n,
                            other => {
                                return Err(ParseError {
                                    message: "Expected field name in type declaration".to_string(),
                                    span: other.span,
                                });
                            }
                        };
                        self.expect(TokenKind::Colon, "':' after field name")?;
                        let fty = self.parse_type_name()?;
                        fields.push((fname, fty));
                        if *self.peek_kind() == TokenKind::Comma {
                            self.advance();
                        }
                        self.skip_newlines();
                    }
                    self.expect(TokenKind::RBrace, "'}'")?;
                } else if *self.peek_kind() == TokenKind::Colon {
                    self.advance();
                    self.skip_newlines();
                    self.expect(TokenKind::Indent, "indented type fields")?;
                    while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                        self.skip_newlines();
                        if matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                            break;
                        }
                        let fname = match self.advance() {
                            Token {
                                kind: TokenKind::Ident(n),
                                ..
                            } => n,
                            other => {
                                return Err(ParseError {
                                    message: "Expected field name in type declaration".to_string(),
                                    span: other.span,
                                });
                            }
                        };
                        self.expect(TokenKind::Colon, "':' after field name")?;
                        let fty = self.parse_type_name()?;
                        fields.push((fname, fty));
                        if *self.peek_kind() == TokenKind::Comma {
                            self.advance();
                        }
                        self.skip_newlines();
                    }
                    if *self.peek_kind() == TokenKind::Dedent {
                        self.advance();
                    }
                } else {
                    return Err(ParseError {
                        message: "Expected '{' or ':' after type name".to_string(),
                        span: self.peek().span,
                    });
                }
                Ok(Stmt::TypeDecl { name, type_params, fields, span })
            }
            TokenKind::Func => {
                self.advance();
                let name = match self.advance() {
                    Token {
                        kind: TokenKind::Ident(n),
                        ..
                    } => n,
                    other => {
                        return Err(ParseError {
                            message: "Expected function name".to_string(),
                            span: other.span,
                        });
                    }
                };
                let type_params = self.parse_type_params()?;
                self.expect(TokenKind::LParen, "'('")?;
                let mut params = Vec::new();
                while *self.peek_kind() != TokenKind::RParen {
                    let param_name = match self.advance() {
                        Token {
                            kind: TokenKind::Ident(n),
                            ..
                        } => n,
                        other => {
                            return Err(ParseError {
                                message: "Expected parameter name".to_string(),
                                span: other.span,
                            });
                        }
                    };
                    let param_ty = if *self.peek_kind() == TokenKind::Colon {
                        self.advance();
                        Some(self.parse_type_name()?)
                    } else {
                        None
                    };
                    let default = if *self.peek_kind() == TokenKind::Eq {
                        self.advance();
                        Some(self.parse_expr()?)
                    } else {
                        None
                    };
                    params.push((param_name, param_ty, default));
                    if *self.peek_kind() == TokenKind::Comma {
                        self.advance();
                    }
                }
                self.expect(TokenKind::RParen, "')'")?;
                let ret_ty = if *self.peek_kind() == TokenKind::Colon
                    && !matches!(self.peek_at(1), TokenKind::Newline | TokenKind::Indent | TokenKind::Eof)
                {
                    self.advance();
                    Some(self.parse_type_name()?)
                } else {
                    None
                };
                let body = self.parse_block()?;
                Ok(Stmt::FuncDecl {
                    name,
                    type_params,
                    params,
                    ret_ty,
                    body,
                    span,
                })
            }
            TokenKind::If => {
                self.advance();
                let cond = self.parse_expr()?;
                let then_body = self.parse_block()?;
                let mut else_body = Vec::new();
                self.skip_newlines();
                if *self.peek_kind() == TokenKind::Else {
                    self.advance();
                    if *self.peek_kind() == TokenKind::If {
                        else_body.push(self.parse_stmt()?);
                    } else {
                        else_body = self.parse_block()?;
                    }
                }
                Ok(Stmt::If {
                    cond,
                    then_body,
                    else_body,
                    span,
                })
            }
            TokenKind::Match => {
                self.advance();
                let subject = self.parse_expr()?;
                let mut arms = Vec::new();
                if *self.peek_kind() == TokenKind::LBrace {
                    self.advance();
                    self.skip_newlines();
                    while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                        self.skip_newlines();
                        if matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                            break;
                        }
                        let pattern = self.parse_match_pattern()?;
                        let body = if *self.peek_kind() == TokenKind::Arrow {
                            self.advance();
                            if matches!(self.peek_kind(), TokenKind::LBrace | TokenKind::Colon) {
                                self.parse_block()?
                            } else if *self.peek_kind() == TokenKind::Newline {
                                self.skip_newlines();
                                self.expect(TokenKind::Indent, "indented match arm body")?;
                                let mut stmts = Vec::new();
                                while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                                    self.skip_newlines();
                                    if matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) { break; }
                                    stmts.push(self.parse_stmt()?);
                                    self.skip_newlines();
                                }
                                if *self.peek_kind() == TokenKind::Dedent { self.advance(); }
                                stmts
                            } else {
                                vec![self.parse_stmt()?]
                            }
                        } else {
                            self.parse_block()?
                        };
                        arms.push(MatchArm { pattern, body });
                        self.skip_newlines();
                    }
                    self.expect(TokenKind::RBrace, "'}'")?;
                } else if *self.peek_kind() == TokenKind::Colon {
                    self.advance();
                    self.skip_newlines();
                    self.expect(TokenKind::Indent, "indented match arms")?;
                    while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                        self.skip_newlines();
                        if matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                            break;
                        }
                        let pattern = self.parse_match_pattern()?;
                        let body = if *self.peek_kind() == TokenKind::Arrow {
                            self.advance();
                            if matches!(self.peek_kind(), TokenKind::LBrace | TokenKind::Colon) {
                                self.parse_block()?
                            } else if *self.peek_kind() == TokenKind::Newline {
                                self.skip_newlines();
                                self.expect(TokenKind::Indent, "indented match arm body")?;
                                let mut stmts = Vec::new();
                                while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                                    self.skip_newlines();
                                    if matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) { break; }
                                    stmts.push(self.parse_stmt()?);
                                    self.skip_newlines();
                                }
                                if *self.peek_kind() == TokenKind::Dedent { self.advance(); }
                                stmts
                            } else {
                                vec![self.parse_stmt()?]
                            }
                        } else {
                            self.parse_block()?
                        };
                        arms.push(MatchArm { pattern, body });
                        self.skip_newlines();
                    }
                    if *self.peek_kind() == TokenKind::Dedent {
                        self.advance();
                    }
                } else {
                    return Err(ParseError {
                        message: "Expected '{' or ':' after match subject".to_string(),
                        span: self.peek().span,
                    });
                }
                Ok(Stmt::Match {
                    subject,
                    arms,
                    span,
                })
            }
            TokenKind::For => {
                self.advance();
                let var = match self.advance() {
                    Token {
                        kind: TokenKind::Ident(n),
                        ..
                    } => n,
                    other => {
                        return Err(ParseError {
                            message: "Expected loop variable name".to_string(),
                            span: other.span,
                        });
                    }
                };
                self.expect(TokenKind::In, "'in'")?;
                let first = self.parse_expr()?;
                if *self.peek_kind() == TokenKind::Comma {
                    self.advance();
                    let end = self.parse_expr()?;
                    self.expect(TokenKind::Comma, "',' after range end")?;
                    let step = self.parse_expr()?;
                    let body = self.parse_block()?;
                    Ok(Stmt::ForRange {
                        var,
                        start: first,
                        end,
                        step,
                        body,
                        span,
                    })
                } else {
                    let body = self.parse_block()?;
                    Ok(Stmt::ForIn {
                        var,
                        iter: first,
                        body,
                        span,
                    })
                }
            }
            TokenKind::Loop => {
                self.advance();
                let body = self.parse_block()?;
                Ok(Stmt::Loop { body, span })
            }
            TokenKind::While => {
                self.advance();
                let cond = self.parse_expr()?;
                let body = self.parse_block()?;
                Ok(Stmt::While { cond, body, span })
            }
            TokenKind::Break => {
                self.advance();
                Ok(Stmt::Break(span))
            }
            TokenKind::Continue => {
                self.advance();
                Ok(Stmt::Continue(span))
            }
            TokenKind::Return => {
                self.advance();
                let val = if matches!(
                    self.peek_kind(),
                    TokenKind::Newline | TokenKind::RBrace | TokenKind::Dedent | TokenKind::Eof
                ) {
                    None
                } else {
                    Some(self.parse_expr()?)
                };
                Ok(Stmt::Return(val, span))
            }
            TokenKind::Ident(name) => {
                let next = self.peek_at(1);
                if name == "component" && matches!(next, TokenKind::Ident(_)) {
                    self.advance(); // component
                    let comp_name = match self.advance() {
                        Token {
                            kind: TokenKind::Ident(n),
                            ..
                        } => n,
                        _ => unreachable!(),
                    };
                    self.components.insert(comp_name.clone());
                    let mut params = Vec::new();
                    if *self.peek_kind() == TokenKind::LParen {
                        self.advance();
                        while *self.peek_kind() != TokenKind::RParen {
                            let pname = match self.advance() {
                                Token {
                                    kind: TokenKind::Ident(n),
                                    ..
                                } => n,
                                other => {
                                    return Err(ParseError {
                                        message: "Expected component parameter name".to_string(),
                                        span: other.span,
                                    });
                                }
                            };
                            let ty = if *self.peek_kind() == TokenKind::Colon {
                                self.advance();
                                Some(self.parse_type_name()?)
                            } else {
                                None
                            };
                            let default = if *self.peek_kind() == TokenKind::Eq {
                                self.advance();
                                Some(self.parse_expr()?)
                            } else {
                                None
                            };
                            params.push((pname, ty, default));
                            if *self.peek_kind() == TokenKind::Comma {
                                self.advance();
                            }
                        }
                        self.expect(TokenKind::RParen, "')'")?;
                    }
                    let body = self.parse_web_block()?;
                    Ok(Stmt::ComponentDecl {
                        name: comp_name,
                        params,
                        body,
                        span,
                    })
                } else if name == "computed" && matches!(next, TokenKind::Ident(_)) {
                    self.advance(); // computed
                    let cname = match self.advance() {
                        Token {
                            kind: TokenKind::Ident(n),
                            ..
                        } => n,
                        _ => unreachable!(),
                    };
                    self.expect(TokenKind::Eq, "'=' after computed name")?;
                    let expr = self.parse_expr()?;
                    Ok(Stmt::Computed {
                        name: cname,
                        expr,
                        span,
                    })
                } else if name == "watch" {
                    self.advance(); // watch
                    let expr = self.parse_expr()?;
                    if *self.peek_kind() == TokenKind::Arrow {
                        self.advance();
                    }
                    let body = self.parse_block()?;
                    Ok(Stmt::Watch { expr, body, span })
                } else if name == "on" && matches!(next, TokenKind::Ident(m) if m == "mount") {
                    self.advance(); // on
                    self.advance(); // mount
                    let body = self.parse_block()?;
                    Ok(Stmt::OnMount { body, span })
                } else if name == "ws"
                    && (matches!(next, TokenKind::Str(_))
                        || matches!(next, TokenKind::Ident(_)))
                {
                    self.advance(); // ws
                    let ws_name = if let TokenKind::Ident(n) = self.peek_kind().clone() {
                        self.advance();
                        n
                    } else {
                        "ws".to_string()
                    };
                    let url = self.parse_expr()?;
                    let use_brace = if *self.peek_kind() == TokenKind::Colon {
                        self.advance();
                        self.skip_newlines();
                        self.expect(TokenKind::Indent, "indented block after ws ':'")?;
                        false
                    } else if *self.peek_kind() == TokenKind::LBrace {
                        self.advance();
                        self.skip_newlines();
                        true
                    } else {
                        return Err(ParseError {
                            message: "Expected ':' or '{' after ws URL".to_string(),
                            span: self.peek().span,
                        });
                    };
                    let mut on_open = Vec::new();
                    let mut on_message = None;
                    let mut on_close = Vec::new();
                    let mut on_error = None;
                    while !matches!(
                        self.peek_kind(),
                        TokenKind::Dedent | TokenKind::RBrace | TokenKind::Eof
                    ) {
                        self.skip_newlines();
                        if matches!(
                            self.peek_kind(),
                            TokenKind::Dedent | TokenKind::RBrace | TokenKind::Eof
                        ) {
                            break;
                        }
                        let on_tok = self.advance();
                        if !matches!(&on_tok.kind, TokenKind::Ident(s) if s == "on") {
                            return Err(ParseError {
                                message: "Expected 'on open|message|close|error' inside ws block"
                                    .to_string(),
                                span: on_tok.span,
                            });
                        }
                        let hook = match self.advance() {
                            Token {
                                kind: TokenKind::Ident(h),
                                ..
                            } => h,
                            other => {
                                return Err(ParseError {
                                    message: "Expected WebSocket hook name".to_string(),
                                    span: other.span,
                                });
                            }
                        };
                        let param = if *self.peek_kind() == TokenKind::LParen {
                            self.advance();
                            let p = match self.advance() {
                                Token {
                                    kind: TokenKind::Ident(n),
                                    ..
                                } => n,
                                other => {
                                    return Err(ParseError {
                                        message: "Expected parameter name in ws hook".to_string(),
                                        span: other.span,
                                    });
                                }
                            };
                            self.expect(TokenKind::RParen, "')'")?;
                            Some(p)
                        } else {
                            None
                        };
                        let body = self.parse_block()?;
                        match hook.as_str() {
                            "open" => on_open = body,
                            "message" => {
                                on_message = Some((param.unwrap_or_else(|| "data".to_string()), body))
                            }
                            "close" => on_close = body,
                            "error" => {
                                on_error = Some((param.unwrap_or_else(|| "err".to_string()), body))
                            }
                            other => {
                                return Err(ParseError {
                                    message: format!("Unknown ws hook '{other}'"),
                                    span: on_tok.span,
                                });
                            }
                        }
                        self.skip_newlines();
                    }
                    if use_brace {
                        self.expect(TokenKind::RBrace, "'}'")?;
                    } else if *self.peek_kind() == TokenKind::Dedent {
                        self.advance();
                    }
                    Ok(Stmt::WsDecl {
                        name: ws_name,
                        url,
                        on_open,
                        on_message,
                        on_close,
                        on_error,
                        span,
                    })
                } else if name == "window" && matches!(next, TokenKind::Str(_)) {
                    self.advance(); // window
                    let title = match self.advance().kind {
                        TokenKind::Str(s) => s,
                        _ => unreachable!(),
                    };
                    let (width, height) = self.parse_size_pair()?;
                    let mut widgets = Vec::new();
                    if *self.peek_kind() == TokenKind::Colon {
                        self.advance();
                        self.skip_newlines();
                        self.expect(TokenKind::Indent, "indented window widgets")?;
                        while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                            self.skip_newlines();
                            if matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
                                break;
                            }
                            widgets.push(self.parse_window_widget()?);
                            self.skip_newlines();
                        }
                        if *self.peek_kind() == TokenKind::Dedent {
                            self.advance();
                        }
                    } else if *self.peek_kind() == TokenKind::LBrace {
                        self.advance();
                        self.skip_newlines();
                        while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                            self.skip_newlines();
                            if matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
                                break;
                            }
                            widgets.push(self.parse_window_widget()?);
                            self.skip_newlines();
                        }
                        self.expect(TokenKind::RBrace, "'}'")?;
                    }
                    Ok(Stmt::WindowDecl {
                        title,
                        width,
                        height,
                        widgets,
                        span,
                    })
                } else if name == "stage" && matches!(next, TokenKind::Str(_)) {
                    self.advance(); // stage
                    let title = match self.advance().kind {
                        TokenKind::Str(s) => s,
                        _ => unreachable!(),
                    };
                    let (width, height) = self.parse_size_pair()?;
                    let mut vars = Vec::new();
                    let mut on_start = Vec::new();
                    let mut on_update = None;
                    let mut on_draw = Vec::new();
                    let use_brace = *self.peek_kind() == TokenKind::LBrace;
                    if use_brace {
                        self.advance();
                    } else {
                        self.expect(TokenKind::Colon, "':' or '{' after stage header")?;
                        self.skip_newlines();
                        self.expect(TokenKind::Indent, "indented stage body")?;
                    }
                    self.skip_newlines();
                    while !matches!(
                        self.peek_kind(),
                        TokenKind::RBrace | TokenKind::Dedent | TokenKind::Eof
                    ) {
                        self.skip_newlines();
                        if matches!(
                            self.peek_kind(),
                            TokenKind::RBrace | TokenKind::Dedent | TokenKind::Eof
                        ) {
                            break;
                        }
                        if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "on") {
                            self.advance(); // on
                            let hook = match self.advance().kind {
                                TokenKind::Ident(s) => s,
                                other => {
                                    return Err(ParseError {
                                        message: format!("Expected lifecycle hook after 'on', found {other:?}"),
                                        span: self.peek().span,
                                    });
                                }
                            };
                            match hook.as_str() {
                                "start" => {
                                    on_start = self.parse_block()?;
                                }
                                "update" => {
                                    let mut dt_param = "dt".to_string();
                                    if *self.peek_kind() == TokenKind::LParen {
                                        self.advance();
                                        if let TokenKind::Ident(p) = self.advance().kind {
                                            dt_param = p;
                                        }
                                        self.expect(TokenKind::RParen, "')'")?;
                                    }
                                    let body = self.parse_block()?;
                                    on_update = Some((dt_param, body));
                                }
                                "draw" => {
                                    on_draw = self.parse_block()?;
                                }
                                other => {
                                    return Err(ParseError {
                                        message: format!("Unknown stage hook 'on {other}'"),
                                        span: self.peek().span,
                                    });
                                }
                            }
                        } else {
                            vars.push(self.parse_stmt()?);
                        }
                        self.skip_newlines();
                    }
                    if use_brace {
                        self.expect(TokenKind::RBrace, "'}'")?;
                    } else if *self.peek_kind() == TokenKind::Dedent {
                        self.advance();
                    }
                    Ok(Stmt::StageDecl {
                        title,
                        width,
                        height,
                        vars,
                        on_start,
                        on_update,
                        on_draw,
                        span,
                    })
                } else if name == "try"
                    && matches!(next, TokenKind::Colon | TokenKind::LBrace)
                {
                    self.advance(); // try
                    let try_body = self.parse_block()?;
                    self.skip_newlines();
                    let mut catch_var = None;
                    let mut catch_body = Vec::new();
                    if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "catch") {
                        self.advance(); // catch
                        if *self.peek_kind() == TokenKind::LParen {
                            self.advance();
                            if let Token {
                                kind: TokenKind::Ident(cv),
                                ..
                            } = self.advance()
                            {
                                catch_var = Some(cv);
                            }
                            self.expect(TokenKind::RParen, "')'")?;
                        } else if let TokenKind::Ident(cv) = self.peek_kind().clone() {
                            self.advance();
                            catch_var = Some(cv);
                        }
                        catch_body = self.parse_block()?;
                        self.skip_newlines();
                    }
                    let mut finally_body = Vec::new();
                    if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "finally") {
                        self.advance(); // finally
                        finally_body = self.parse_block()?;
                    }
                    Ok(Stmt::TryCatch {
                        try_body,
                        catch_var,
                        catch_body,
                        finally_body,
                        span,
                    })
                } else if name == "throw"
                    && !matches!(
                        next,
                        TokenKind::Eq
                            | TokenKind::LParen
                            | TokenKind::Dot
                            | TokenKind::Newline
                            | TokenKind::Eof
                    )
                {
                    self.advance(); // throw
                    let value = self.parse_expr()?;
                    Ok(Stmt::Throw { value, span })
                } else if self.doc_type == DocType::Script
                    && (name == "after" || name == "every")
                {
                    let is_interval = name == "every";
                    self.advance(); // after | every
                    let delay_ms = self.parse_expr()?;
                    let body = self.parse_block()?;
                    Ok(Stmt::TimerHook {
                        is_interval,
                        delay_ms,
                        body,
                        span,
                    })
                } else if self.doc_type == DocType::Script
                    && (name == "port" || name == "cors")
                    && *next == TokenKind::Eq
                {
                    self.advance(); // port | cors
                    self.advance(); // '='
                    let value = self.parse_expr()?;
                    Ok(Stmt::ServerConfig {
                        key: name,
                        value,
                        span,
                    })
                } else if self.doc_type == DocType::Script
                    && name == "static"
                    && matches!(next, TokenKind::Str(_))
                {
                    self.advance(); // static
                    let prefix = match self.advance() {
                        Token {
                            kind: TokenKind::Str(s),
                            ..
                        } => s,
                        _ => unreachable!(),
                    };
                    self.expect(TokenKind::Arrow, "'->' in static mount")?;
                    let dir = match self.advance() {
                        Token {
                            kind: TokenKind::Str(s),
                            ..
                        } => s,
                        other => {
                            return Err(ParseError {
                                message: "Expected directory path string after '->'".to_string(),
                                span: other.span,
                            });
                        }
                    };
                    Ok(Stmt::StaticMount { prefix, dir, span })
                } else if self.doc_type == DocType::Script
                    && name == "before"
                    && matches!(
                        next,
                        TokenKind::Colon | TokenKind::LBrace | TokenKind::LParen
                    )
                {
                    self.advance(); // before
                    let req_param = if *self.peek_kind() == TokenKind::LParen {
                        self.advance();
                        let p = match self.advance() {
                            Token {
                                kind: TokenKind::Ident(n),
                                ..
                            } => n,
                            other => {
                                return Err(ParseError {
                                    message: "Expected request parameter name in before(...)"
                                        .to_string(),
                                    span: other.span,
                                });
                            }
                        };
                        self.expect(TokenKind::RParen, "')'")?;
                        p
                    } else {
                        "req".to_string()
                    };
                    let body = self.parse_block()?;
                    Ok(Stmt::BeforeHook {
                        req_param,
                        body,
                        span,
                    })
                } else if matches!(
                    name.as_str(),
                    "get" | "post" | "put" | "patch" | "delete" | "any"
                ) && matches!(next, TokenKind::Str(_))
                {
                    self.advance(); // get | post | put | patch | delete | any
                    let method = name.to_uppercase();
                    let path = match self.advance() {
                        Token {
                            kind: TokenKind::Str(s),
                            ..
                        } => s,
                        _ => unreachable!(),
                    };
                    let req_param = if *self.peek_kind() == TokenKind::LParen {
                        self.advance();
                        let p = match self.advance() {
                            Token {
                                kind: TokenKind::Ident(n),
                                ..
                            } => n,
                            other => {
                                return Err(ParseError {
                                    message: "Expected request parameter name".to_string(),
                                    span: other.span,
                                });
                            }
                        };
                        self.expect(TokenKind::RParen, "')'")?;
                        p
                    } else {
                        "req".to_string()
                    };
                    let body = self.parse_block()?;
                    Ok(Stmt::Route {
                        method,
                        path,
                        req_param,
                        body,
                        span,
                    })
                } else if matches!(
                    next,
                    TokenKind::Eq
                        | TokenKind::PlusEq
                        | TokenKind::MinusEq
                        | TokenKind::StarEq
                        | TokenKind::SlashEq
                        | TokenKind::PercentEq
                ) {
                    self.advance();
                    let op = match self.advance().kind {
                        TokenKind::Eq => AssignOp::Assign,
                        TokenKind::PlusEq => AssignOp::AddAssign,
                        TokenKind::MinusEq => AssignOp::SubAssign,
                        TokenKind::StarEq => AssignOp::MulAssign,
                        TokenKind::SlashEq => AssignOp::DivAssign,
                        TokenKind::PercentEq => AssignOp::ModAssign,
                        _ => unreachable!(),
                    };
                    let value = self.parse_expr()?;
                    Ok(Stmt::Assign {
                        name,
                        op,
                        value,
                        span,
                    })
                } else {
                    let expr = self.parse_expr()?;
                    if let Expr::Member { object, name: field } = expr {
                        if let Expr::Ident(obj_name) = *object {
                            let op = match self.peek_kind() {
                                TokenKind::Eq => Some(AssignOp::Assign),
                                TokenKind::PlusEq => Some(AssignOp::AddAssign),
                                TokenKind::MinusEq => Some(AssignOp::SubAssign),
                                TokenKind::StarEq => Some(AssignOp::MulAssign),
                                TokenKind::SlashEq => Some(AssignOp::DivAssign),
                                TokenKind::PercentEq => Some(AssignOp::ModAssign),
                                _ => None,
                            };
                            if let Some(op) = op {
                                self.advance();
                                let value = self.parse_expr()?;
                                return Ok(Stmt::FieldAssign {
                                    object: obj_name,
                                    field,
                                    op,
                                    value,
                                    span,
                                });
                            }
                            return Ok(Stmt::Expr(
                                Expr::Member {
                                    object: Box::new(Expr::Ident(obj_name)),
                                    name: field,
                                },
                                span,
                            ));
                        }
                        let op = match self.peek_kind() {
                            TokenKind::Eq => Some(AssignOp::Assign),
                            TokenKind::PlusEq => Some(AssignOp::AddAssign),
                            TokenKind::MinusEq => Some(AssignOp::SubAssign),
                            TokenKind::StarEq => Some(AssignOp::MulAssign),
                            TokenKind::SlashEq => Some(AssignOp::DivAssign),
                            TokenKind::PercentEq => Some(AssignOp::ModAssign),
                            _ => None,
                        };
                        if let Some(op) = op {
                            self.advance();
                            let value = self.parse_expr()?;
                            return Ok(Stmt::ChainFieldAssign {
                                target: *object,
                                field,
                                op,
                                value,
                                span,
                            });
                        }
                        return Ok(Stmt::Expr(
                            Expr::Member {
                                object,
                                name: field,
                            },
                            span,
                        ));
                    }
                    if let Expr::Index { object, index } = expr {
                        if let Expr::Ident(obj_name) = *object {
                            if *self.peek_kind() == TokenKind::Eq {
                                self.advance();
                                let value = self.parse_expr()?;
                                return Ok(Stmt::IndexAssign {
                                    name: obj_name,
                                    index: *index,
                                    value,
                                    span,
                                });
                            }
                            return Ok(Stmt::Expr(
                                Expr::Index {
                                    object: Box::new(Expr::Ident(obj_name)),
                                    index,
                                },
                                span,
                            ));
                        }
                        if *self.peek_kind() == TokenKind::Eq {
                            self.advance();
                            let value = self.parse_expr()?;
                            return Ok(Stmt::ChainIndexAssign {
                                target: *object,
                                index: *index,
                                value,
                                span,
                            });
                        }
                        return Ok(Stmt::Expr(Expr::Index { object, index }, span));
                    }
                    Ok(Stmt::Expr(expr, span))
                }
            }
            _ => {
                let expr = self.parse_expr()?;
                Ok(Stmt::Expr(expr, span))
            }
        }
    }

    fn parse_expr(&mut self) -> Result<Expr, ParseError> {
        let span = self.peek().span;
        self.enter_depth(span)?;
        let res = self.parse_expr_inner();
        self.depth -= 1;
        res
    }

    fn parse_expr_inner(&mut self) -> Result<Expr, ParseError> {
        let span = self.peek().span;
        // Single-param arrow: x => expr
        if let TokenKind::Ident(p) = self.peek_kind().clone() {
            if *self.peek_at(1) == TokenKind::FatArrow {
                self.advance();
                self.advance();
                let body = self.parse_expr()?;
                return Ok(Expr::ArrowFn {
                    params: vec![p],
                    body: Box::new(body),
                    span,
                });
            }
        }
        // Multi-param arrow: (a, b) => expr
        if *self.peek_kind() == TokenKind::LParen {
            let save_pos = self.pos;
            self.advance();
            let mut params = Vec::new();
            let mut ok = true;
            while *self.peek_kind() != TokenKind::RParen {
                match self.peek_kind().clone() {
                    TokenKind::Ident(p) => {
                        self.advance();
                        params.push(p);
                        if *self.peek_kind() == TokenKind::Comma {
                            self.advance();
                        } else if *self.peek_kind() != TokenKind::RParen {
                            ok = false;
                            break;
                        }
                    }
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok && *self.peek_kind() == TokenKind::RParen {
                self.advance();
                if *self.peek_kind() == TokenKind::FatArrow {
                    self.advance();
                    let body = self.parse_expr()?;
                    return Ok(Expr::ArrowFn {
                        params,
                        body: Box::new(body),
                        span,
                    });
                }
            }
            self.pos = save_pos;
        }
        let cond = self.parse_coalesce()?;
        if *self.peek_kind() == TokenKind::Question {
            self.advance();
            let then_expr = self.parse_expr()?;
            self.expect(TokenKind::Colon, "':' in ternary expression")?;
            let else_expr = self.parse_expr()?;
            return Ok(Expr::Ternary {
                cond: Box::new(cond),
                then_expr: Box::new(then_expr),
                else_expr: Box::new(else_expr),
            });
        }
        Ok(cond)
    }

    fn parse_coalesce(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_or()?;
        while *self.peek_kind() == TokenKind::QuestionQuestion {
            self.advance();
            let right = self.parse_or()?;
            left = Expr::Binary {
                left: Box::new(left),
                op: BinOp::Coalesce,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_or(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_and()?;
        while *self.peek_kind() == TokenKind::Or {
            self.advance();
            let right = self.parse_and()?;
            left = Expr::Binary {
                left: Box::new(left),
                op: BinOp::Or,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_equality()?;
        while *self.peek_kind() == TokenKind::And {
            self.advance();
            let right = self.parse_equality()?;
            left = Expr::Binary {
                left: Box::new(left),
                op: BinOp::And,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_equality(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_comparison()?;
        loop {
            let op = match self.peek_kind() {
                TokenKind::EqEq => BinOp::Eq,
                TokenKind::BangEq => BinOp::NotEq,
                _ => break,
            };
            self.advance();
            let right = self.parse_comparison()?;
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_comparison(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_term()?;
        loop {
            let op = match self.peek_kind() {
                TokenKind::Lt => BinOp::Lt,
                TokenKind::LtEq => BinOp::LtEq,
                TokenKind::Gt => BinOp::Gt,
                TokenKind::GtEq => BinOp::GtEq,
                _ => break,
            };
            self.advance();
            let right = self.parse_term()?;
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_term(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_factor()?;
        loop {
            let op = match self.peek_kind() {
                TokenKind::Plus => BinOp::Add,
                TokenKind::Minus => BinOp::Sub,
                _ => break,
            };
            self.advance();
            let right = self.parse_factor()?;
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_factor(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_power()?;
        loop {
            let op = match self.peek_kind() {
                TokenKind::Star => BinOp::Mul,
                TokenKind::Slash => BinOp::Div,
                TokenKind::Percent => BinOp::Mod,
                _ => break,
            };
            self.advance();
            let right = self.parse_power()?;
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_power(&mut self) -> Result<Expr, ParseError> {
        let base = self.parse_unary()?;
        if *self.peek_kind() == TokenKind::StarStar {
            self.advance();
            let exp = self.parse_power()?;
            return Ok(Expr::Binary {
                left: Box::new(base),
                op: BinOp::Pow,
                right: Box::new(exp),
            });
        }
        Ok(base)
    }

    fn parse_unary(&mut self) -> Result<Expr, ParseError> {
        match self.peek_kind() {
            TokenKind::Not | TokenKind::Bang => {
                self.advance();
                let operand = self.parse_unary()?;
                Ok(Expr::Unary {
                    op: UnaryOp::Not,
                    operand: Box::new(operand),
                })
            }
            TokenKind::Minus => {
                self.advance();
                let operand = self.parse_unary()?;
                Ok(Expr::Unary {
                    op: UnaryOp::Neg,
                    operand: Box::new(operand),
                })
            }
            _ => self.parse_postfix(),
        }
    }

    fn parse_postfix(&mut self) -> Result<Expr, ParseError> {
        let mut expr = self.parse_primary()?;
        loop {
            match self.peek_kind() {
                TokenKind::Dot => {
                    self.advance();
                    let name = match self.advance() {
                        Token {
                            kind: TokenKind::Ident(n),
                            ..
                        } => n,
                        Token {
                            kind: TokenKind::NaN,
                            ..
                        } => "NaN".to_string(),
                        Token {
                            kind: TokenKind::Map,
                            ..
                        } => "map".to_string(),
                        Token {
                            kind: TokenKind::List,
                            ..
                        } => "list".to_string(),
                        Token {
                            kind: TokenKind::Type,
                            ..
                        } => "type".to_string(),
                        Token {
                            kind: TokenKind::Match,
                            ..
                        } => "match".to_string(),
                        Token {
                            kind: TokenKind::Ext,
                            ..
                        } => "ext".to_string(),
                        other => {
                            return Err(ParseError {
                                message: format!("Expected member name after '.', found {:?}", other.kind),
                                span: other.span,
                            });
                        }
                    };
                    expr = Expr::Member {
                        object: Box::new(expr),
                        name,
                    };
                }
                TokenKind::LParen | TokenKind::Lt => {
                    let type_args = if *self.peek_kind() == TokenKind::Lt {
                        if !self.looks_like_generic_call() {
                            break;
                        }
                        self.parse_type_args()?
                    } else {
                        Vec::new()
                    };
                    self.expect(TokenKind::LParen, "'('")?;
                    let mut args = Vec::new();
                    while *self.peek_kind() != TokenKind::RParen {
                        if let Some(n) = Self::named_arg_key_name(self.peek_kind()) {
                            if matches!(self.peek_at(1), TokenKind::Eq | TokenKind::Colon) {
                                self.advance();
                                self.advance();
                                let value = self.parse_expr()?;
                                args.push(CallArg {
                                    name: Some(n),
                                    value,
                                });
                            } else {
                                let value = self.parse_expr()?;
                                args.push(CallArg { name: None, value });
                            }
                        } else {
                            let value = self.parse_expr()?;
                            args.push(CallArg { name: None, value });
                        }
                        if *self.peek_kind() == TokenKind::Comma {
                            self.advance();
                        }
                    }
                    self.expect(TokenKind::RParen, "')'")?;
                    let call_expr = Expr::Call {
                        callee: Box::new(expr),
                        type_args,
                        args,
                    };
                    if *self.peek_kind() == TokenKind::Arrow {
                        self.advance();
                        let mut params = Vec::new();
                        if *self.peek_kind() == TokenKind::LParen {
                            self.advance();
                            while *self.peek_kind() != TokenKind::RParen {
                                let p = match self.advance() {
                                    Token {
                                        kind: TokenKind::Ident(n),
                                        ..
                                    } => n,
                                    other => {
                                        return Err(ParseError {
                                            message: "Expected callback parameter name".to_string(),
                                            span: other.span,
                                        });
                                    }
                                };
                                params.push(p);
                                if *self.peek_kind() == TokenKind::Comma {
                                    self.advance();
                                }
                            }
                            self.expect(TokenKind::RParen, "')'")?;
                        }
                        let body = self.parse_block()?;
                        if let Expr::Call { callee, args, .. } = call_expr {
                            expr = Expr::AsyncCallback {
                                callee,
                                args,
                                params,
                                body,
                            };
                        } else {
                            unreachable!();
                        }
                    } else {
                        expr = call_expr;
                    }
                }
                TokenKind::LBracket => {
                    self.advance();
                    let index = self.parse_expr()?;
                    self.expect(TokenKind::RBracket, "']'")?;
                    expr = Expr::Index {
                        object: Box::new(expr),
                        index: Box::new(index),
                    };
                }
                TokenKind::Bang => {
                    self.advance();
                    expr = Expr::Unary {
                        op: UnaryOp::Fact,
                        operand: Box::new(expr),
                    };
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, ParseError> {
        let span = self.peek().span;
        self.enter_depth(span)?;
        let res = self.parse_primary_inner();
        self.depth -= 1;
        res
    }

    fn parse_primary_inner(&mut self) -> Result<Expr, ParseError> {
        let tok = self.advance();
        match tok.kind {
            TokenKind::Number(val, raw) => Ok(Expr::Number(val, raw)),
            TokenKind::Str(s) => Ok(Expr::Str(s)),
            TokenKind::True => Ok(Expr::Bool(true)),
            TokenKind::False => Ok(Expr::Bool(false)),
            TokenKind::Null => Ok(Expr::Null),
            TokenKind::Undefined => Ok(Expr::Undefined),
            TokenKind::Weak => {
                self.expect(TokenKind::LParen, "'(' after weak")?;
                let inner = self.parse_expr()?;
                self.expect(TokenKind::RParen, "')' after weak expression")?;
                Ok(Expr::Weak(Box::new(inner)))
            }
            TokenKind::Await => {
                let inner = self.parse_expr()?;
                Ok(Expr::Await(Box::new(inner)))
            }
            TokenKind::Spawn => {
                let sp_span = tok.span;
                if matches!(self.peek_kind(), TokenKind::LBrace | TokenKind::Colon) {
                    let body = self.parse_block()?;
                    Ok(Expr::Spawn(Box::new(Expr::Closure {
                        params: Vec::new(),
                        ret_ty: None,
                        body,
                        span: sp_span,
                    })))
                } else {
                    let inner = self.parse_expr()?;
                    let cl = Expr::Closure {
                        params: Vec::new(),
                        ret_ty: None,
                        body: vec![Stmt::Return(Some(inner), sp_span)],
                        span: sp_span,
                    };
                    Ok(Expr::Spawn(Box::new(cl)))
                }
            }
            TokenKind::Func => {
                self.expect(TokenKind::LParen, "'(' in closure")?;
                let mut params = Vec::new();
                while *self.peek_kind() != TokenKind::RParen && *self.peek_kind() != TokenKind::Eof {
                    let pname = match self.advance() {
                        Token { kind: TokenKind::Ident(n), .. } => n,
                        other => {
                            return Err(ParseError {
                                message: "Expected closure parameter name".to_string(),
                                span: other.span,
                            });
                        }
                    };
                    let pty = if *self.peek_kind() == TokenKind::Colon {
                        self.advance();
                        Some(self.parse_type_name()?)
                    } else {
                        None
                    };
                    params.push((pname, pty));
                    if *self.peek_kind() == TokenKind::Comma {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(TokenKind::RParen, "')'")?;
                let ret_ty = if *self.peek_kind() == TokenKind::Colon
                    && !matches!(self.peek_at(1), TokenKind::Newline | TokenKind::Indent | TokenKind::Eof)
                {
                    self.advance();
                    Some(self.parse_type_name()?)
                } else {
                    None
                };
                let body = self.parse_block()?;
                Ok(Expr::Closure {
                    params,
                    ret_ty,
                    body,
                    span: tok.span,
                })
            }
            TokenKind::Ident(name) => Ok(Expr::Ident(name)),
            TokenKind::LParen => {
                let inner = self.parse_expr()?;
                self.expect(TokenKind::RParen, "')'")?;
                Ok(inner)
            }
            TokenKind::LBracket => {
                let mut items = Vec::new();
                while *self.peek_kind() != TokenKind::RBracket {
                    items.push(self.parse_expr()?);
                    if *self.peek_kind() == TokenKind::Comma {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(TokenKind::RBracket, "']'")?;
                Ok(Expr::ListLiteral(items))
            }
            TokenKind::LBrace => {
                let mut pairs = Vec::new();
                self.skip_newlines();
                while *self.peek_kind() != TokenKind::RBrace {
                    let k = match self.advance() {
                        Token {
                            kind: TokenKind::Str(s),
                            ..
                        } => s,
                        Token {
                            kind: TokenKind::Ident(id),
                            ..
                        } => id,
                        other => {
                            return Err(ParseError {
                                message: format!("Expected object key, found {:?}", other.kind),
                                span: other.span,
                            });
                        }
                    };
                    self.expect(TokenKind::Colon, "':' after object key")?;
                    let v = self.parse_expr()?;
                    pairs.push((k, v));
                    self.skip_newlines();
                    if *self.peek_kind() == TokenKind::Comma {
                        self.advance();
                        self.skip_newlines();
                    } else {
                        break;
                    }
                }
                self.expect(TokenKind::RBrace, "'}'")?;
                Ok(Expr::ObjectLiteral(pairs))
            }
            other => Err(ParseError {
                message: format!("Expected expression, found {other:?}"),
                span: tok.span,
            }),
        }
    }
}

pub fn parse(tokens: &[Token]) -> Result<Program, ParseError> {
    Parser::new(tokens).parse_program()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{Stmt, TypeName, WebAttr, WebNode};
    use crate::lexer::tokenize;
    use crate::token::DocType;

    fn parse_src(src: &str) -> Program {
        let tokens = tokenize(src).expect("lex should succeed");
        parse(&tokens).expect("parse should succeed")
    }

    #[test]
    fn parse_native_dual_blocks_and_guess_number() {
        let src = r#"<!DOCTYPE app.windows>
# 猜數字
const MAX_NUM:num = 100
var rnum:num = random(1, MAX_NUM)
list guess:num
var temp:num

loop:
	input(placeholder = "請輸入數字(1~100)：", bind = temp)
	if temp.NaN {
		print("不是數字")
		continue
	}
	if temp > 100 or temp < 1:
		print("超出範圍")
		continue
	guess.add(temp)
	if temp == rnum {
		break
	}

for step in 1, 5, 1:
	print("step {step}")
"#;
        let prog = parse_src(src);
        assert_eq!(prog.doc_type, DocType::AppWindows);
        assert!(matches!(
            &prog.stmts[0],
            Stmt::VarDecl {
                is_const: true,
                name,
                ty: Some(TypeName::Num),
                ..
            } if name == "MAX_NUM"
        ));
        assert!(matches!(
            &prog.stmts[2],
            Stmt::ListDecl {
                name,
                elem_ty: TypeName::Num,
                ..
            } if name == "guess"
        ));
        assert!(prog.stmts.iter().any(|s| matches!(s, Stmt::Loop { .. })));
        assert!(prog.stmts.iter().any(|s| matches!(s, Stmt::ForRange { .. })));
    }

    #[test]
    fn parse_explicit_any_type() {
        let src = "<!DOCTYPE app.windows>\nvar x:any = 1\n";
        let prog = parse_src(src);
        assert!(matches!(
            &prog.stmts[0],
            Stmt::VarDecl {
                name,
                ty: Some(TypeName::Any),
                ..
            } if name == "x"
        ));
    }

    #[test]
    fn parse_func_decl_both_block_styles() {
        let src = r#"<!DOCTYPE app.windows>
func add(a:num, b:num):num {
	return a + b
}
func double(x:num):num:
	return x * 2
var r:num = add(2, double(3))
"#;
        let prog = parse_src(src);
        assert!(matches!(
            &prog.stmts[0],
            Stmt::FuncDecl { name, params, ret_ty: Some(TypeName::Num), .. }
            if name == "add" && params.len() == 2
        ));
        assert!(matches!(
            &prog.stmts[1],
            Stmt::FuncDecl { name, params, ret_ty: Some(TypeName::Num), .. }
            if name == "double" && params.len() == 1
        ));
    }

    #[test]
    fn parse_reactive_web_state_and_onclick_stmts() {
        let src = r#"<!DOCTYPE web>
title = "計數器"
var count:num = 0
body:
	p "目前次數：{count}"
	button(onclick = { count += 1 }) "+1"
"#;
        let prog = parse_src(src);
        assert_eq!(prog.doc_type, DocType::Web);
        assert_eq!(prog.stmts.len(), 1);
        assert!(matches!(
            &prog.stmts[0],
            Stmt::VarDecl { name, ty: Some(TypeName::Num), .. } if name == "count"
        ));
        if let WebNode::Element { tag, children, .. } = &prog.web_nodes[0] {
            assert_eq!(tag, "body");
            assert!(matches!(
                &children[1],
                WebNode::Element { tag, attrs, .. }
                if tag == "button"
                    && attrs.iter().any(|a| matches!(a, WebAttr::OnClickStmts(s) if s.len() == 1))
            ));
        } else {
            panic!("expected body element");
        }
    }

    #[test]
    fn parse_zscript_routes_both_block_styles() {
        let src = r#"<!DOCTYPE script>
get "/api/status" (req) {
	return "ok"
}
post "/api/notes" (req):
	print("note received")
"#;
        let prog = parse_src(src);
        assert_eq!(prog.doc_type, DocType::Script);
        assert!(matches!(
            &prog.stmts[0],
            Stmt::Route { method, path, req_param, .. }
            if method == "GET" && path == "/api/status" && req_param == "req"
        ));
        assert!(matches!(
            &prog.stmts[1],
            Stmt::Route { method, path, req_param, .. }
            if method == "POST" && path == "/api/notes" && req_param == "req"
        ));
    }

    #[test]
    fn parse_list_literal_indexing_and_for_in() {
        let src = r#"<!DOCTYPE app.windows>
list nums:num = [10, 20, 30]
nums[1] = 25
var x:num = nums[1]
for n in nums:
	print("{n}")
"#;
        let prog = parse_src(src);
        assert!(matches!(
            &prog.stmts[0],
            Stmt::ListDecl { name, init, .. } if name == "nums" && init.len() == 3
        ));
        assert!(matches!(
            &prog.stmts[1],
            Stmt::IndexAssign { name, .. } if name == "nums"
        ));
        assert!(matches!(
            &prog.stmts[3],
            Stmt::ForIn { var, .. } if var == "n"
        ));
    }

    #[test]
    fn parse_web_header_body_footer_and_scripts() {
        let src = r#"<!DOCTYPE web>

title = "網頁"
css = "./style.css"

header:
	div.logo:
		a(href = "../picture/image.png")
		h3.title "網頁"
	div.button:
		a.headbutton(href = "https://example.com") "首頁"

body:
	div.card:
		h5 "小標"
		p "內文"
		button.floatbtn(onclick(href = "https://example.com")) "按我"
	div.card:
		h5 "小動畫"
		button.floatbtn:
			script{
				console.log("hi");
			}
		script{"../script/animation.js"}

footer:
	div.footerdiv:
		p.middletext "Not copyright yet 2026"
"#;
        let prog = parse_src(src);
        assert_eq!(prog.doc_type, DocType::Web);
        assert_eq!(prog.web_meta.title.as_deref(), Some("網頁"));
        assert_eq!(prog.web_meta.css, vec!["./style.css"]);
        assert_eq!(prog.web_nodes.len(), 3); // header, body, footer

        match &prog.web_nodes[1] {
            WebNode::Element { tag, children, .. } => {
                assert_eq!(tag, "body");
                assert_eq!(children.len(), 2);
                if let WebNode::Element {
                    children: card1, ..
                } = &children[0]
                {
                    assert!(matches!(
                        &card1[2],
                        WebNode::Element { tag, classes, attrs, text: Some(t), .. }
                        if tag == "button"
                            && classes == &vec!["floatbtn"]
                            && attrs.contains(&WebAttr::OnClickHref("https://example.com".to_string()))
                            && t == "按我"
                    ));
                } else {
                    panic!("expected card div");
                }
                if let WebNode::Element {
                    children: card2, ..
                } = &children[1]
                {
                    assert!(matches!(&card2[2], WebNode::ScriptPath(p, _) if p == "../script/animation.js"));
                } else {
                    panic!("expected second card div");
                }
            }
            other => panic!("expected body element, got {:?}", other),
        }
    }

    #[test]
    fn parse_flexible_named_args_type_and_colon() {
        let app_src = "<!DOCTYPE app.windows>\nvar abc: num = 0\ninput(type : num, bind: abc)\nif abc.NaN {\n    print(\"bad\")\n}\n";
        assert!(crate::parse_and_check(app_src).is_ok(), "app input(type : num, bind: abc) failed: {:?}", crate::parse_and_check(app_src).err());

        let app_eq = "<!DOCTYPE app.windows>\nvar s: num = 0\ninput(type = \"text\", bind = s)\nif s.NaN {\n    print(\"bad\")\n}\n";
        assert!(crate::parse_and_check(app_eq).is_ok(), "app input(type = \"text\", bind = s) failed: {:?}", crate::parse_and_check(app_eq).err());

        let struct_colon = "<!DOCTYPE app.windows>\ntype Point {\n    x: num,\n    y: num\n}\nvar p: Point = Point(x: 3, y: 4)\nprint(\"{p.x}\")\n";
        assert!(crate::parse_and_check(struct_colon).is_ok(), "Point(x: 3, y: 4) failed: {:?}", crate::parse_and_check(struct_colon).err());

        let web_src = "<!DOCTYPE web>\nvar abc: num = 0\nbody:\n    input(type : num, bind: abc)\n";
        let wprog = crate::parse_and_check(web_src).expect("web input(type : num, bind: abc) failed");
        let html = crate::codegen::web::emit_html(&wprog);
        assert!(html.contains("\"number\"") || html.contains("type=\"number\""), "expected HTML number input:\n{html}");

        let win_src = "<!DOCTYPE app.windows>\next window\nvar abc: num = 0\nwindow \"W\" (300 x 200):\n    input(type: num, bind: abc)\n";
        assert!(crate::parse_and_check(win_src).is_ok(), "window input(type: num, bind: abc) failed: {:?}", crate::parse_and_check(win_src).err());
    }
}
