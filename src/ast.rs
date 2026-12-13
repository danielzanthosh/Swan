use crate::source::{Span, Symbol};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct NodeId(pub u32);

#[derive(Debug, Clone)]
pub struct Program {
    pub items: Vec<Item>,
}

impl Program {
    pub fn functions(&self) -> impl Iterator<Item = &FnDecl> {
        self.items.iter().filter_map(|item| match item {
            Item::Function(f) => Some(f),
            _ => None,
        })
    }
}

#[derive(Debug, Clone)]
pub enum Item {
    Function(FnDecl),
    Struct(StructDecl),
    Enum(EnumDecl),
    Impl(ImplBlock),
    Trait(TraitDecl),
    Import(ImportDecl),
}

#[derive(Debug, Clone)]
pub struct TraitDecl {
    pub id: NodeId,
    pub is_pub: bool,
    pub name: Symbol,
    pub name_span: Span,
    pub methods: Vec<TraitMethodSig>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct TraitMethodSig {
    pub id: NodeId,
    pub name: Symbol,
    pub name_span: Span,
    pub params: Vec<Param>,
    pub ret_type: Option<TypeExpr>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ImportDecl {
    pub id: NodeId,
    pub path: Vec<Symbol>,
    pub alias: Option<Symbol>,
    pub span: Span,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone)]
pub struct StructDecl {
    pub id: NodeId,
    pub is_pub: bool,
    pub name: Symbol,
    pub name_span: Span,
    pub generic_params: Vec<Symbol>,
    pub fields: Vec<FieldDecl>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct FieldDecl {
    pub id: NodeId,
    pub name: Symbol,
    pub name_span: Span,
    pub ty: TypeExpr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct EnumDecl {
    pub id: NodeId,
    pub is_pub: bool,
    pub name: Symbol,
    pub name_span: Span,
    pub generic_params: Vec<Symbol>,
    pub variants: Vec<VariantDecl>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct VariantDecl {
    pub id: NodeId,
    pub name: Symbol,
    pub name_span: Span,
    pub fields: Vec<VariantField>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct VariantField {
    pub name: Option<Symbol>,
    pub ty: TypeExpr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ImplBlock {
    pub id: NodeId,
    pub trait_name: Option<Symbol>,
    pub trait_span: Option<Span>,
    pub target: Symbol,
    pub target_span: Span,
    pub generic_params: Vec<Symbol>,
    pub methods: Vec<FnDecl>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct FnDecl {
    pub id: NodeId,
    pub is_pub: bool,
    pub name: Symbol,
    pub name_span: Span,
    pub generic_params: Vec<Symbol>,
    pub generic_bounds: Vec<(Symbol, Symbol)>,
    pub params: Vec<Param>,
    pub return_type: Option<TypeExpr>,
    pub body: Block,
    pub span: Span,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ParamMode {
    Borrow,
    Mut,
    Own,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub id: NodeId,
    pub is_self: bool,
    pub mutable: bool,
    pub mode: ParamMode,
    pub name: Symbol,
    pub ty: Option<TypeExpr>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum TypeExpr {
    Named {
        name: Symbol,
        type_args: Vec<TypeExpr>,
        span: Span,
    },
    Array {
        elem: Box<TypeExpr>,
        span: Span,
    },
    Tuple {
        elems: Vec<TypeExpr>,
        span: Span,
    },
    Function {
        params: Vec<TypeExpr>,
        ret: Box<TypeExpr>,
        span: Span,
    },
    Unit {
        span: Span,
    },
    Ref {
        mutable: bool,
        inner: Box<TypeExpr>,
        span: Span,
    },
}

#[derive(Debug, Clone)]
pub struct Block {
    pub id: NodeId,
    pub stmts: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct TupleBinding {
    pub id: NodeId,
    pub mutable: bool,
    pub name: Symbol,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum Stmt {
    VarDecl {
        id: NodeId,
        mutable: bool,
        name: Symbol,
        name_span: Span,
        ty: Option<TypeExpr>,
        init: Expr,
        span: Span,
    },
    TupleDecl {
        id: NodeId,
        bindings: Vec<TupleBinding>,
        init: Expr,
        span: Span,
    },
    Return {
        id: NodeId,
        value: Option<Expr>,
        span: Span,
    },
    Break {
        id: NodeId,
        span: Span,
    },
    Continue {
        id: NodeId,
        span: Span,
    },
    While {
        id: NodeId,
        cond: Expr,
        body: Block,
        span: Span,
    },
    Loop {
        id: NodeId,
        body: Block,
        span: Span,
    },
    For {
        id: NodeId,
        var_id: NodeId,
        var_name: Symbol,
        var_span: Span,
        iter: Expr,
        body: Block,
        span: Span,
    },
    Expr {
        id: NodeId,
        expr: Expr,
        span: Span,
    },
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub id: NodeId,
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    Literal(Literal),
    Var(Symbol),
    StringInterp(Vec<InterpPart>),
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Cast {
        expr: Box<Expr>,
        ty: TypeExpr,
    },
    Try(Box<Expr>),
    Binary {
        op: BinaryOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Assign {
        op: AssignOp,
        target: Box<Expr>,
        value: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
    },
    Pipe {
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Closure {
        params: Vec<ClosureParam>,
        body: Box<Expr>,
    },
    FieldAccess {
        object: Box<Expr>,
        field: Symbol,
        field_span: Span,
    },
    Index {
        target: Box<Expr>,
        index: Box<Expr>,
    },
    TupleIndex {
        target: Box<Expr>,
        index: usize,
        index_span: Span,
    },
    ArrayLit(Vec<Expr>),
    TupleLit(Vec<Expr>),
    MapLit(Vec<(Expr, Expr)>),
    SetLit(Vec<Expr>),
    StructLit {
        name: Symbol,
        name_span: Span,
        type_args: Vec<TypeExpr>,
        fields: Vec<FieldInit>,
    },
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<MatchArm>,
    },
    If {
        cond: Box<Expr>,
        then_block: Block,
        else_branch: Option<ElseBranch>,
    },
    IfLet {
        pattern: Pattern,
        expr: Box<Expr>,
        then_block: Block,
        else_branch: Option<ElseBranch>,
    },
    Block(Block),
    Unsafe(Block),
    Async(Block),
    Await(Box<Expr>),
}

#[derive(Debug, Clone)]
pub struct ClosureParam {
    pub id: NodeId,
    pub name: Symbol,
    pub ty: Option<TypeExpr>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct FieldInit {
    pub name: Symbol,
    pub name_span: Span,
    pub value: Expr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub body: Expr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum Pattern {
    Wildcard(Span),
    Literal(Literal, Span),
    Binding {
        id: NodeId,
        name: Symbol,
        span: Span,
    },
    EnumVariant {
        id: NodeId,
        enum_name: Symbol,
        enum_span: Span,
        variant: Symbol,
        variant_span: Span,
        bindings: Vec<Pattern>,
        span: Span,
    },
    Constructor {
        id: NodeId,
        name: Symbol,
        name_span: Span,
        bindings: Vec<Pattern>,
        span: Span,
    },
}

#[derive(Debug, Clone)]
pub enum ElseBranch {
    Block(Block),
    If(Box<Expr>),
}

#[derive(Debug, Clone)]
pub enum InterpPart {
    Literal(String),
    Expr(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Literal {
    Int(i64),
    Float(f64),
    Bool(bool),
    Char(char),
    String(String),
    Unit,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
    Ref,
    RefMut,
    Deref,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    Range,
    RangeInclusive,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AssignOp {
    Assign,
    AddAssign,
    SubAssign,
    MulAssign,
    DivAssign,
    RemAssign,
}
