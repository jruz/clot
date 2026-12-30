use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Span {
    pub file: Arc<str>,
    pub start: usize,
    pub end: usize,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub span: Span,
    pub text: String,
}
#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
#[error("{message}")]
pub struct Diagnostic {
    pub span: Span,
    pub message: String,
}
pub fn error(span: &Span, message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        span: span.clone(),
        message: message.into(),
    }
}
pub type Checked<T> = Result<T, Diagnostic>;
#[derive(Clone, Debug, Default)]
pub struct Module {
    pub imports: Vec<Import>,
    pub externs: Vec<Token>,
    pub types: Vec<TypeDecl>,
    pub functions: Vec<Function>,
    pub tests: Vec<Test>,
}
#[derive(Clone, Debug)]
pub struct Import {
    pub path: Token,
    pub alias: Token,
}
#[derive(Clone, Debug)]
pub struct TypeDecl {
    pub public: bool,
    pub name: Token,
    pub kind: TypeKind,
}
#[derive(Clone, Debug)]
pub enum TypeKind {
    Record(Vec<(Token, Token)>),
    Enum(Vec<(Token, Option<Token>)>),
    Newtype { ipv4: bool },
}
#[derive(Clone, Debug)]
pub struct Parameter {
    pub name: Token,
    pub ty: Token,
    pub flag: Option<String>,
    pub short: Option<String>,
    pub rest: bool,
}
#[derive(Clone, Debug)]
pub struct Function {
    pub span: Span,
    pub name: Token,
    pub public: bool,
    pub params: Vec<Parameter>,
    pub raw: bool,
    pub output: Option<Token>,
    pub needs: Option<Vec<Token>>,
    pub body: Option<Block>,
    pub result: String,
}
#[derive(Clone, Debug)]
pub struct Test {
    pub title: Token,
    pub body: Block,
}
pub type Block = Vec<Expr>;
#[derive(Clone, Debug)]
pub struct Expr {
    pub span: Span,
    pub ty: String,
    pub kind: Kind,
}
#[derive(Clone, Debug)]
pub struct Arm {
    pub patterns: Vec<Pattern>,
    pub body: Expr,
}
#[derive(Clone, Debug)]
pub enum Pattern {
    Text(Token),
    Name(Token, Option<Token>),
}
#[derive(Clone, Debug)]
pub struct Parallel {
    pub jobs: Box<Expr>,
    pub timeout_ms: u64,
    pub settled: bool,
}
#[derive(Clone, Debug)]
pub struct Target {
    pub name: Token,
    pub args: Vec<Option<Expr>>,
}
#[derive(Clone, Debug)]
pub enum Kind {
    Text(String),
    Int(u64),
    Bool(bool),
    Name(Token),
    Call(Token, Vec<Expr>),
    Stage(Token, Box<Expr>, Vec<Expr>),
    Field(Box<Expr>, Token),
    Unwrap(Box<Expr>),
    Compare(String, Box<Expr>, Box<Expr>),
    Record(Option<Token>, Vec<(Token, Expr)>),
    Update(Box<Expr>, Vec<(Token, Expr)>),
    List(Vec<(bool, Expr)>),
    Match(Box<Expr>, Vec<Arm>),
    Transform {
        input: Box<Expr>,
        param: Token,
        annotation: Option<Token>,
        body: Box<Expr>,
        filter: bool,
        parallel: Option<Parallel>,
    },
    Let(Token, Option<Token>, Box<Expr>),
    Assert(Box<Expr>, Option<Box<Expr>>),
    Called(Target, Option<u64>),
    Mock(Target, Box<Expr>),
    MockModule(Token, Option<Token>, Block),
    MockProcess(Token, u8, String, String),
    MockHttp(String, String, u16, String, Vec<(String, String)>),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Unit,
    Bool(bool),
    Int(u64),
    Number(String),
    Text(String),
    Record(BTreeMap<String, Value>),
    Variant(String, Option<Box<Value>>),
    List(Vec<Value>),
    Err(Diagnostic, u8),
}
#[derive(Clone, Debug, thiserror::Error)]
pub enum Failure {
    #[error(transparent)]
    Invalid(#[from] Diagnostic),
    #[error("{0}")]
    Raised(Diagnostic, u8),
    #[error("exit {0}")]
    Exit(u8),
}
pub type Outcome = Result<Value, Failure>;
