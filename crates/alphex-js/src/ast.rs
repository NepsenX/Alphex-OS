//! Abstract syntax tree for the Alphex JavaScript subset.

/// A parsed program: a sequence of statements.
pub(crate) type Program = Vec<Stmt>;

/// Variable declaration kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VarKind {
    /// Function-scoped `var`.
    Var,
    /// Block-scoped `let`.
    Let,
    /// Block-scoped immutable `const`.
    Const,
}

/// A statement.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Stmt {
    /// Expression statement.
    Expr(Expr),
    /// Block statement with its own lexical scope.
    Block(Vec<Stmt>),
    /// `var`/`let`/`const` declaration list.
    VarDecl {
        /// Declaration kind.
        kind: VarKind,
        /// Declarations as `(name, initializer)`.
        declarations: Vec<(String, Option<Expr>)>,
    },
    /// Function declaration, hoisted to the enclosing function scope.
    FunctionDecl(FunctionDef),
    /// `if` / `else`.
    If {
        /// Condition expression.
        test: Expr,
        /// Statement run when the condition is truthy.
        consequent: Box<Stmt>,
        /// Optional `else` branch.
        alternate: Option<Box<Stmt>>,
    },
    /// `while` loop.
    While {
        /// Loop condition.
        test: Expr,
        /// Loop body.
        body: Box<Stmt>,
    },
    /// `do ... while` loop.
    DoWhile {
        /// Loop body.
        body: Box<Stmt>,
        /// Loop condition evaluated after each iteration.
        test: Expr,
    },
    /// Classic three-part `for` loop.
    For {
        /// Initializer (declaration or expression statement).
        init: Option<Box<Stmt>>,
        /// Optional condition.
        test: Option<Expr>,
        /// Optional update expression.
        update: Option<Expr>,
        /// Loop body.
        body: Box<Stmt>,
    },
    /// `return` with an optional value.
    Return(Option<Expr>),
    /// `break`.
    Break,
    /// `continue`.
    Continue,
    /// `throw` statement.
    Throw(Expr),
    /// `try` / `catch` / `finally`.
    Try {
        /// Protected statements.
        block: Vec<Stmt>,
        /// Optional `(identifier, body)` catch clause.
        catch: Option<(String, Vec<Stmt>)>,
        /// Optional finally block.
        finally: Option<Vec<Stmt>>,
    },
    /// Empty statement `;`.
    Empty,
}

/// A function definition shared by declarations and expressions.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FunctionDef {
    /// Optional function name.
    pub(crate) name: Option<String>,
    /// Parameter names in order.
    pub(crate) params: Vec<String>,
    /// Function body statements.
    pub(crate) body: Vec<Stmt>,
}

/// Body of an arrow function.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ArrowBody {
    /// Concise expression body; its value is returned.
    Expr(Box<Expr>),
    /// Block body.
    Block(Vec<Stmt>),
}

/// An expression.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Expr {
    /// Numeric literal.
    Number(f64),
    /// String literal.
    String(String),
    /// Boolean literal.
    Bool(bool),
    /// `null`.
    Null,
    /// `undefined`.
    Undefined,
    /// Identifier reference.
    Ident(String),
    /// `this` reference.
    This,
    /// Array literal.
    Array(Vec<Expr>),
    /// Object literal as `(key, value)` pairs.
    Object(Vec<(String, Expr)>),
    /// Function expression.
    Function(FunctionDef),
    /// Arrow function.
    Arrow {
        /// Parameter names.
        params: Vec<String>,
        /// Concise or block body.
        body: ArrowBody,
    },
    /// Unary operation.
    Unary {
        /// Operator.
        op: UnaryOp,
        /// Operand.
        arg: Box<Expr>,
    },
    /// Prefix or postfix `++`/`--`.
    Update {
        /// Operator.
        op: UpdateOp,
        /// Whether the operator precedes the operand.
        prefix: bool,
        /// Target identifier or member expression.
        target: Box<Expr>,
    },
    /// Binary operation.
    Binary {
        /// Operator.
        op: BinaryOp,
        /// Left operand.
        left: Box<Expr>,
        /// Right operand.
        right: Box<Expr>,
    },
    /// Short-circuiting logical operation.
    Logical {
        /// Operator.
        op: LogicalOp,
        /// Left operand.
        left: Box<Expr>,
        /// Right operand.
        right: Box<Expr>,
    },
    /// Assignment (plain or compound).
    Assign {
        /// Operator.
        op: AssignOp,
        /// Assignment target (identifier or member expression).
        target: Box<Expr>,
        /// Right-hand value.
        value: Box<Expr>,
    },
    /// Conditional `test ? consequent : alternate`.
    Conditional {
        /// Condition.
        test: Box<Expr>,
        /// Value when truthy.
        consequent: Box<Expr>,
        /// Value when falsy.
        alternate: Box<Expr>,
    },
    /// Function or method call.
    Call {
        /// Callee expression.
        callee: Box<Expr>,
        /// Argument expressions.
        args: Vec<Expr>,
    },
    /// Constructor call with `new`.
    New {
        /// Constructor expression.
        callee: Box<Expr>,
        /// Argument expressions.
        args: Vec<Expr>,
    },
    /// Member access (dot or computed).
    Member {
        /// Object expression.
        object: Box<Expr>,
        /// Property key expression.
        property: Box<Expr>,
        /// Whether the access used bracket notation.
        computed: bool,
    },
    /// Comma sequence expression.
    Sequence(Vec<Expr>),
}

/// Unary operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnaryOp {
    /// `!`
    Not,
    /// `-`
    Neg,
    /// `+`
    Plus,
    /// `~`
    BitNot,
    /// `typeof`
    Typeof,
    /// `void`
    Void,
}

/// Update operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdateOp {
    /// `++`
    Inc,
    /// `--`
    Dec,
}

/// Binary operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BinaryOp {
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `*`
    Mul,
    /// `/`
    Div,
    /// `%`
    Rem,
    /// `**`
    Pow,
    /// `==`
    LooseEq,
    /// `!=`
    LooseNe,
    /// `===`
    StrictEq,
    /// `!==`
    StrictNe,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,
    /// `&`
    BitAnd,
    /// `|`
    BitOr,
    /// `^`
    BitXor,
    /// `<<`
    Shl,
    /// `>>`
    Shr,
    /// `>>>`
    UShr,
}

/// Logical operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LogicalOp {
    /// `&&`
    And,
    /// `||`
    Or,
    /// `??`
    Nullish,
}

/// Assignment operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AssignOp {
    /// `=`
    Assign,
    /// `+=`
    Add,
    /// `-=`
    Sub,
    /// `*=`
    Mul,
    /// `/=`
    Div,
    /// `%=`
    Rem,
}
