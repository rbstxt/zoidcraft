use super::*;

/// Half-open byte span `[start, end)` in the original source string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }
}

/// Top-level parsed expression program.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub body: Vec<Stmt>,
}

/// Variable declaration kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarKind {
    Var,
    Let,
    Const,
}

/// Variable binding pattern (identifier, array destructuring, object destructuring).
#[derive(Debug, Clone, PartialEq)]
pub enum Pattern {
    Ident(String),
    Array(Vec<ArrayPatternElem>),
    Object(Vec<ObjectPatternProp>),
}

/// Element inside an array destructuring pattern.
#[derive(Debug, Clone, PartialEq)]
pub enum ArrayPatternElem {
    Hole,
    Binding {
        pattern: Pattern,
        default: Option<Expr>,
    },
    Rest(String),
}

/// Property inside an object destructuring pattern.
#[derive(Debug, Clone, PartialEq)]
pub enum ObjectPatternProp {
    Prop {
        key: String,
        pattern: Pattern,
        default: Option<Expr>,
    },
    Rest(String),
}

/// Single variable declarator (`pattern = init`).
#[derive(Debug, Clone, PartialEq)]
pub struct VarDeclarator {
    pub pattern: Pattern,
    pub init: Option<Expr>,
}

/// Function parameter with optional default or rest marker.
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub pattern: Pattern,
    pub default: Option<Expr>,
    pub is_rest: bool,
}

/// Function declaration (`function name(params) { body }`).
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionDecl {
    pub name: String,
    pub params: Vec<Param>,
    pub body: Vec<Stmt>,
}

/// Function or arrow-function body.
#[derive(Debug, Clone, PartialEq)]
pub enum FunctionBody {
    Block(Vec<Stmt>),
    Expr(Box<Expr>),
}

/// Function expression or arrow function.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionExpr {
    pub name: Option<String>,
    pub params: Vec<Param>,
    pub body: FunctionBody,
    pub is_arrow: bool,
}

/// Classic C-style `for (init; test; update) body`.
#[derive(Debug, Clone, PartialEq)]
pub struct ForStmt {
    pub init: Option<ForInit>,
    pub test: Option<Expr>,
    pub update: Option<Expr>,
    pub body: Stmt,
}

/// Initializer clause of a `for` loop.
#[derive(Debug, Clone, PartialEq)]
pub enum ForInit {
    VarDecl {
        kind: VarKind,
        decls: Vec<VarDeclarator>,
    },
    Expr(Expr),
}

/// `for (target of iterable) body` loop.
#[derive(Debug, Clone, PartialEq)]
pub struct ForOfStmt {
    pub kind: Option<VarKind>,
    pub target: Pattern,
    pub iterable: Expr,
    pub body: Stmt,
}

/// `for (target in object) body` loop.
#[derive(Debug, Clone, PartialEq)]
pub struct ForInStmt {
    pub kind: Option<VarKind>,
    pub target: Pattern,
    pub object: Expr,
    pub body: Stmt,
}

/// Single `case` or `default` clause in a `switch` statement.
#[derive(Debug, Clone, PartialEq)]
pub struct SwitchCase {
    pub test: Option<Expr>,
    pub consequent: Vec<Stmt>,
}

/// `try { ... } catch (param) { ... } finally { ... }` statement.
#[derive(Debug, Clone, PartialEq)]
pub struct TryStmt {
    pub block: Vec<Stmt>,
    pub catch_param: Option<Pattern>,
    pub catch_body: Option<Vec<Stmt>>,
    pub finally_body: Option<Vec<Stmt>>,
}

/// Statement AST node.
#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Empty,
    Expr(Expr),
    Block(Vec<Stmt>),
    VarDecl {
        kind: VarKind,
        decls: Vec<VarDeclarator>,
    },
    FunctionDecl(Box<FunctionDecl>),
    If {
        test: Expr,
        consequent: Box<Stmt>,
        alternate: Option<Box<Stmt>>,
    },
    While {
        test: Expr,
        body: Box<Stmt>,
    },
    DoWhile {
        body: Box<Stmt>,
        test: Expr,
    },
    For(Box<ForStmt>),
    ForOf(Box<ForOfStmt>),
    ForIn(Box<ForInStmt>),
    Switch {
        discriminant: Expr,
        cases: Vec<SwitchCase>,
    },
    Break,
    Continue,
    Return(Option<Expr>),
    Throw(Expr),
    Try(Box<TryStmt>),
}

/// Literal expression payload.
#[derive(Debug, Clone, PartialEq)]
pub enum Literal {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    String(String),
}

/// Segment inside a template literal.
#[derive(Debug, Clone, PartialEq)]
pub enum TemplatePart {
    Text(String),
    Expr(Expr),
}

/// Array literal element.
#[derive(Debug, Clone, PartialEq)]
pub enum ArrayElem {
    Expr(Expr),
    Spread(Expr),
}

/// Object literal property key.
#[derive(Debug, Clone, PartialEq)]
pub enum ObjectKey {
    Static(String),
    Computed(Expr),
}

/// Object literal entry.
#[derive(Debug, Clone, PartialEq)]
pub enum ObjectProp {
    KeyValue { key: ObjectKey, value: Expr },
    Spread(Expr),
}

/// Function call argument.
#[derive(Debug, Clone, PartialEq)]
pub enum CallArg {
    Expr(Expr),
    Spread(Expr),
}

/// Unary operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Not,
    Neg,
    Pos,
    BitNot,
    TypeOf,
    Void,
    Delete,
}

/// Prefix / postfix update operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateOp {
    Inc,
    Dec,
}

/// Binary operator (non-short-circuiting).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Eq,
    Ne,
    StrictEq,
    StrictNe,
    Lt,
    Le,
    Gt,
    Ge,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    UShr,
}

/// Short-circuiting logical / nullish operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogicalOp {
    And,
    Or,
    Nullish,
}

/// Assignment operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignOp {
    Assign,
    AddAssign,
    SubAssign,
    MulAssign,
    DivAssign,
    RemAssign,
    PowAssign,
}

/// Valid left-hand side of an assignment or update expression.
#[derive(Debug, Clone, PartialEq)]
pub enum AssignTarget {
    Ident(String),
    Member { object: Expr, prop: String },
    Index { object: Expr, index: Expr },
}

/// Single step in an optional-chaining postfix sequence.
#[derive(Debug, Clone, PartialEq)]
pub enum ChainOp {
    Member { prop: String, optional: bool },
    Index { index: Expr, optional: bool },
    Call { args: Vec<CallArg>, optional: bool },
}

/// Expression AST node.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Literal(Literal),
    Ident(String),
    Template(Vec<TemplatePart>),
    Array(Vec<ArrayElem>),
    Object(Vec<ObjectProp>),
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Update {
        op: UpdateOp,
        prefix: bool,
        target: Box<AssignTarget>,
    },
    Binary {
        op: BinaryOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Logical {
        op: LogicalOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Conditional {
        test: Box<Expr>,
        consequent: Box<Expr>,
        alternate: Box<Expr>,
    },
    Assign {
        op: AssignOp,
        target: Box<AssignTarget>,
        value: Box<Expr>,
    },
    Member {
        object: Box<Expr>,
        prop: String,
    },
    Index {
        object: Box<Expr>,
        index: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<CallArg>,
    },
    OptionalChain {
        base: Box<Expr>,
        ops: Vec<ChainOp>,
    },
    Function(Box<FunctionExpr>),
    Sequence(Vec<Expr>),
}
