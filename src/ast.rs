use crate::token::{DocType, Span};

#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub doc_type: DocType,
    pub source_file: String,
    pub web_meta: WebMeta,
    pub stmts: Vec<Stmt>,
    pub web_nodes: Vec<WebNode>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct WebMeta {
    pub title: Option<String>,
    pub css: Vec<String>,
    pub lang: Option<String>,
    pub icon: Option<String>,
    pub metas: Vec<Vec<(String, String)>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeName {
    Num,
    Int,
    Text,
    Bool,
    Null,
    Undefined,
    NaN,
    Any,
    Custom(String),
    List(Box<TypeName>),
    Map(Box<TypeName>),
    Optional(Box<TypeName>),
    Weak(Box<TypeName>),
    Generic(String, Vec<TypeName>),
    Func(Vec<TypeName>, Box<TypeName>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnumVariant {
    pub name: String,
    pub fields: Vec<(String, TypeName)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MatchPattern {
    Wildcard,
    Expr(Expr),
    Variant {
        enum_name: Option<String>,
        variant: String,
        bindings: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct MatchArm {
    pub pattern: MatchPattern,
    pub body: Vec<Stmt>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Ext {
        name: String,
        span: Span,
    },
    VarDecl {
        is_const: bool,
        name: String,
        ty: Option<TypeName>,
        init: Option<Expr>,
        span: Span,
    },
    ListDecl {
        name: String,
        elem_ty: TypeName,
        init: Vec<Expr>,
        span: Span,
    },
    MapDecl {
        name: String,
        val_ty: TypeName,
        init: Vec<(Expr, Expr)>,
        span: Span,
    },
    FuncDecl {
        name: String,
        type_params: Vec<String>,
        params: Vec<(String, Option<TypeName>, Option<Expr>)>,
        ret_ty: Option<TypeName>,
        body: Vec<Stmt>,
        span: Span,
    },
    TryCatch {
        try_body: Vec<Stmt>,
        catch_var: Option<String>,
        catch_body: Vec<Stmt>,
        finally_body: Vec<Stmt>,
        span: Span,
    },
    Throw {
        value: Expr,
        span: Span,
    },
    TimerHook {
        is_interval: bool,
        delay_ms: Expr,
        body: Vec<Stmt>,
        span: Span,
    },
    ComponentDecl {
        name: String,
        params: Vec<(String, Option<TypeName>, Option<Expr>)>,
        body: Vec<WebNode>,
        span: Span,
    },
    Computed {
        name: String,
        expr: Expr,
        span: Span,
    },
    Watch {
        expr: Expr,
        body: Vec<Stmt>,
        span: Span,
    },
    OnMount {
        body: Vec<Stmt>,
        span: Span,
    },
    WsDecl {
        name: String,
        url: Expr,
        on_open: Vec<Stmt>,
        on_message: Option<(String, Vec<Stmt>)>,
        on_close: Vec<Stmt>,
        on_error: Option<(String, Vec<Stmt>)>,
        span: Span,
    },
    Route {
        method: String,
        path: String,
        req_param: String,
        body: Vec<Stmt>,
        span: Span,
    },
    ServerConfig {
        key: String,
        value: Expr,
        span: Span,
    },
    StaticMount {
        prefix: String,
        dir: String,
        span: Span,
    },
    BeforeHook {
        req_param: String,
        body: Vec<Stmt>,
        span: Span,
    },
    WindowDecl {
        title: String,
        width: f64,
        height: f64,
        widgets: Vec<WindowWidget>,
        span: Span,
    },
    StageDecl {
        title: String,
        width: f64,
        height: f64,
        vars: Vec<Stmt>,
        on_start: Vec<Stmt>,
        on_update: Option<(String, Vec<Stmt>)>,
        on_draw: Vec<Stmt>,
        span: Span,
    },
    Assign {
        name: String,
        op: AssignOp,
        value: Expr,
        span: Span,
    },
    IndexAssign {
        name: String,
        index: Expr,
        value: Expr,
        span: Span,
    },
    ChainIndexAssign {
        target: Expr,
        index: Expr,
        value: Expr,
        span: Span,
    },
    FieldAssign {
        object: String,
        field: String,
        op: AssignOp,
        value: Expr,
        span: Span,
    },
    ChainFieldAssign {
        target: Expr,
        field: String,
        op: AssignOp,
        value: Expr,
        span: Span,
    },
    TypeDecl {
        name: String,
        type_params: Vec<String>,
        fields: Vec<(String, TypeName)>,
        span: Span,
    },
    EnumDecl {
        name: String,
        type_params: Vec<String>,
        variants: Vec<EnumVariant>,
        span: Span,
    },
    Use {
        path: String,
        alias: Option<String>,
        span: Span,
    },
    Pub(Box<Stmt>),
    ExtendDecl {
        type_name: String,
        type_params: Vec<String>,
        methods: Vec<Stmt>,
        span: Span,
    },
    If {
        cond: Expr,
        then_body: Vec<Stmt>,
        else_body: Vec<Stmt>,
        span: Span,
    },
    Match {
        subject: Expr,
        arms: Vec<MatchArm>,
        span: Span,
    },
    ForRange {
        var: String,
        start: Expr,
        end: Expr,
        step: Expr,
        body: Vec<Stmt>,
        span: Span,
    },
    ForIn {
        var: String,
        iter: Expr,
        body: Vec<Stmt>,
        span: Span,
    },
    Loop {
        body: Vec<Stmt>,
        span: Span,
    },
    While {
        cond: Expr,
        body: Vec<Stmt>,
        span: Span,
    },
    Break(Span),
    Continue(Span),
    Return(Option<Expr>, Span),
    Expr(Expr, Span),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignOp {
    Assign,
    AddAssign,
    SubAssign,
    MulAssign,
    DivAssign,
    ModAssign,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Number(f64, String),
    Str(String),
    Bool(bool),
    Null,
    Undefined,
    Ident(String),
    Binary {
        left: Box<Expr>,
        op: BinOp,
        right: Box<Expr>,
    },
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },
    Member {
        object: Box<Expr>,
        name: String,
    },
    Call {
        callee: Box<Expr>,
        type_args: Vec<TypeName>,
        args: Vec<CallArg>,
    },
    Index {
        object: Box<Expr>,
        index: Box<Expr>,
    },
    Ternary {
        cond: Box<Expr>,
        then_expr: Box<Expr>,
        else_expr: Box<Expr>,
    },
    ListLiteral(Vec<Expr>),
    ObjectLiteral(Vec<(String, Expr)>),
    AsyncCallback {
        callee: Box<Expr>,
        args: Vec<CallArg>,
        params: Vec<String>,
        body: Vec<Stmt>,
    },
    ArrowFn {
        params: Vec<String>,
        body: Box<Expr>,
        span: Span,
    },
    Closure {
        params: Vec<(String, Option<TypeName>)>,
        ret_ty: Option<TypeName>,
        body: Vec<Stmt>,
        span: Span,
    },
    Weak(Box<Expr>),
    Await(Box<Expr>),
    Spawn(Box<Expr>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct CallArg {
    pub name: Option<String>,
    pub value: Expr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Coalesce,
    Or,
    And,
    Eq,
    NotEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Not,
    Neg,
    Fact,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WindowWidget {
    Theme(String),
    Heading(String),
    Label(String),
    Badge(String),
    Code(String),
    Spacer(f64),
    Input {
        placeholder: String,
        bind: String,
    },
    Textarea {
        placeholder: String,
        bind: String,
    },
    Checkbox {
        label: String,
        bind: String,
    },
    Select {
        label: String,
        options: Vec<String>,
        bind: String,
    },
    Radio {
        label: String,
        value: String,
        bind: String,
    },
    Slider {
        label: String,
        min: f64,
        max: f64,
        bind: String,
    },
    Progress(Expr),
    Chart {
        title: String,
        data: String,
    },
    Separator,
    Row(Vec<WindowWidget>),
    Col(Vec<WindowWidget>),
    Card {
        title: String,
        children: Vec<WindowWidget>,
    },
    Scroll {
        height: f64,
        children: Vec<WindowWidget>,
    },
    Tabs {
        bind: String,
        tabs: Vec<(String, Vec<WindowWidget>)>,
    },
    If {
        var: String,
        eq: Option<String>,
        then_widgets: Vec<WindowWidget>,
        else_widgets: Vec<WindowWidget>,
    },
    Button {
        label: String,
        body: Vec<Stmt>,
    },
    MenuBar(Vec<(String, Vec<WindowWidget>)>),
    ContextMenu {
        label: String,
        items: Vec<WindowWidget>,
    },
    For {
        var: String,
        list: String,
        body: Vec<WindowWidget>,
    },
    Table {
        headers: Vec<String>,
        rows_var: String,
        height: f64,
    },
    Canvas {
        width: f64,
        height: f64,
        cmds_var: String,
    },
    Shortcut {
        key: String,
        body: Vec<Stmt>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum WebNode {
    Element {
        tag: String,
        classes: Vec<String>,
        attrs: Vec<WebAttr>,
        text: Option<String>,
        children: Vec<WebNode>,
        span: Span,
    },
    ScriptRaw(String, Span),
    ScriptAttrRaw {
        attrs: String,
        code: String,
        span: Span,
    },
    ScriptPath(String, Span),
    StyleRaw(String, Span),
    RawHtml(String, Span),
    Include(String, Span),
    Slot(Span),
    Router {
        routes: Vec<(String, Vec<WebNode>)>,
        span: Span,
    },
    Chart {
        attrs: Vec<(String, Expr)>,
        span: Span,
    },
    ComponentCall {
        name: String,
        props: Vec<(String, Expr)>,
        events: Vec<(String, Vec<Stmt>)>,
        children: Vec<WebNode>,
        span: Span,
    },
    If {
        cond: Expr,
        then_nodes: Vec<WebNode>,
        else_nodes: Vec<WebNode>,
        span: Span,
    },
    Match {
        subject: Expr,
        arms: Vec<(Option<Expr>, Vec<WebNode>)>,
        span: Span,
    },
    ForIn {
        var: String,
        index_var: Option<String>,
        iter: Expr,
        body: Vec<WebNode>,
        span: Span,
    },
    ForRange {
        var: String,
        start: Expr,
        end: Expr,
        step: Expr,
        body: Vec<WebNode>,
        span: Span,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum WebAttr {
    KeyValue { key: String, value: String },
    ExprAttr { key: String, expr: Expr },
    DynamicAttr { key: String, expr: Expr },
    BoolAttr(String),
    Bind(String),
    OnClickHref(String),
    OnClickStmts(Vec<Stmt>),
    EventStmts { event: String, stmts: Vec<Stmt> },
}
