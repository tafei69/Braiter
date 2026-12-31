#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub line: usize,
    pub col: usize,
}

impl Span {
    pub fn new(line: usize, col: usize) -> Self {
        Self { line, col }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocType {
    Web,
    Script,
    AppWindows,
    AppLinux,
}

impl DocType {
    pub fn as_str(&self) -> &'static str {
        match self {
            DocType::Web => "web",
            DocType::Script => "script",
            DocType::AppWindows => "app.windows",
            DocType::AppLinux => "app.linux",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    DocType(DocType),

    // Keywords
    Var,
    Const,
    List,
    Map,
    Type,
    Enum,
    Extend,
    Func,
    Return,
    If,
    Else,
    Match,
    For,
    In,
    While,
    Loop,
    Break,
    Continue,
    And,
    Or,
    Not,
    True,
    False,
    Null,
    Undefined,
    NaN,
    Ext,
    Use,
    Pub,
    As,
    Weak,
    Async,
    Await,
    Spawn,

    // Literals & Identifiers
    Ident(String),
    Number(f64, String),
    Str(String),
    ScriptRaw(String),
    ScriptAttrRaw(String, String),
    ScriptPath(String),
    StyleRaw(String),

    // Punctuation & Operators
    Colon,
    Comma,
    Dot,
    Semi,
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Eq,
    EqEq,
    BangEq,
    Bang,
    Arrow,
    FatArrow,
    Lt,
    LtEq,
    Gt,
    GtEq,
    Plus,
    Minus,
    Star,
    StarStar,
    Slash,
    Percent,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    Question,
    QuestionQuestion,

    // Layout
    Newline,
    Indent,
    Dedent,
    Eof,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

impl Token {
    pub fn new(kind: TokenKind, line: usize, col: usize) -> Self {
        Self {
            kind,
            span: Span::new(line, col),
        }
    }
}
