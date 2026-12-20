//! Owned Luau AST types with unique local IDs and alpha-renaming.

#[derive(Debug, Clone, Copy)]
pub struct Span {
    pub line: usize,
    pub col: usize,
}

#[derive(Debug, Clone)]
pub struct Chunk {
    pub body: Vec<Stmt>,
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub span: Span,
    pub kind: ExprKind,
    pub paren: bool,
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    Nil,
    Bool(bool),
    Num(f64),
    Str(Vec<u8>),
    Vararg,
    Name {
        name: String,
        local_id: Option<usize>,
        alpha_name: Option<String>,
        is_upval: bool,
    },
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },
    Binary {
        op: BinOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Index {
        table: Box<Expr>,
        key: Box<Expr>,
    },
    Field {
        table: Box<Expr>,
        field: String,
    },
    Call {
        func: Box<Expr>,
        args: Vec<Expr>,
    },
    MethodCall {
        obj: Box<Expr>,
        method: String,
        args: Vec<Expr>,
    },
    Table(Vec<TableField>),
    Func(FuncBody),
    IfExpr {
        branches: Vec<(Expr, Expr)>,
        else_expr: Box<Expr>,
    },
    InterpStr(Vec<InterpPart>),
}

#[derive(Debug, Clone)]
pub enum InterpPart {
    Literal(Vec<u8>),
    Expr(Expr),
}

#[derive(Debug, Clone)]
pub struct TableField {
    pub key: Option<Expr>,
    pub value: Expr,
}

#[derive(Debug, Clone)]
pub struct FuncBody {
    pub params: Vec<String>,
    pub is_vararg: bool,
    pub body: Vec<Stmt>,
    pub param_ids: Vec<usize>,
    pub param_alphas: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
    Len,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    IDiv,
    Mod,
    Pow,
    Concat,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Debug, Clone)]
pub struct Stmt {
    pub span: Span,
    pub kind: StmtKind,
}

#[derive(Debug, Clone)]
pub enum StmtKind {
    LocalDecl {
        names: Vec<String>,
        values: Vec<Expr>,
        local_ids: Vec<usize>,
        alpha_names: Vec<String>,
    },
    LocalFunc {
        name: String,
        func: FuncBody,
        local_id: Option<usize>,
        alpha_name: Option<String>,
    },
    Assign {
        targets: Vec<Expr>,
        values: Vec<Expr>,
    },
    CompoundAssign {
        op: BinOp,
        target: Expr,
        value: Expr,
    },
    CallStmt(Expr),
    Do(Vec<Stmt>),
    While {
        cond: Expr,
        body: Vec<Stmt>,
    },
    Repeat {
        body: Vec<Stmt>,
        cond: Expr,
    },
    If {
        branches: Vec<(Expr, Vec<Stmt>)>,
        else_body: Option<Vec<Stmt>>,
    },
    NumericFor {
        var: String,
        start: Expr,
        stop: Expr,
        step: Option<Expr>,
        body: Vec<Stmt>,
        var_id: Option<usize>,
        var_alpha: Option<String>,
    },
    GenericFor {
        vars: Vec<String>,
        iters: Vec<Expr>,
        body: Vec<Stmt>,
        var_ids: Vec<usize>,
        var_alphas: Vec<String>,
    },
    Break,
    Continue,
    Return(Vec<Expr>),
}
