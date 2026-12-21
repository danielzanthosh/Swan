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
    FnDecl {
        decl: Box<FnDecl>,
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

pub fn collect_nested_fns<'a>(block: &'a Block, out: &mut Vec<&'a FnDecl>) {
    for stmt in &block.stmts {
        collect_nested_fns_stmt(stmt, out);
    }
    if let Some(tail) = &block.tail {
        collect_nested_fns_expr(tail, out);
    }
}

fn collect_nested_fns_stmt<'a>(stmt: &'a Stmt, out: &mut Vec<&'a FnDecl>) {
    match stmt {
        Stmt::VarDecl { init, .. } | Stmt::TupleDecl { init, .. } => {
            collect_nested_fns_expr(init, out)
        }
        Stmt::Return { value, .. } => {
            if let Some(e) = value {
                collect_nested_fns_expr(e, out);
            }
        }
        Stmt::While { cond, body, .. } => {
            collect_nested_fns_expr(cond, out);
            collect_nested_fns_block(body, out);
        }
        Stmt::Loop { body, .. } => collect_nested_fns_block(body, out),
        Stmt::For { iter, body, .. } => {
            collect_nested_fns_expr(iter, out);
            collect_nested_fns_block(body, out);
        }
        Stmt::Expr { expr, .. } => collect_nested_fns_expr(expr, out),
        Stmt::Break { .. } | Stmt::Continue { .. } => {}
        Stmt::FnDecl { decl, .. } => {
            out.push(decl);
            collect_nested_fns_block(&decl.body, out);
        }
    }
}

fn collect_nested_fns_block<'a>(block: &'a Block, out: &mut Vec<&'a FnDecl>) {
    collect_nested_fns(block, out);
}

fn collect_nested_fns_else<'a>(else_branch: &'a Option<ElseBranch>, out: &mut Vec<&'a FnDecl>) {
    match else_branch {
        Some(ElseBranch::Block(b)) => collect_nested_fns(b, out),
        Some(ElseBranch::If(e)) => collect_nested_fns_expr(e, out),
        None => {}
    }
}

fn collect_nested_fns_expr<'a>(expr: &'a Expr, out: &mut Vec<&'a FnDecl>) {
    match &expr.kind {
        ExprKind::Literal(_) | ExprKind::Var(_) => {}
        ExprKind::StringInterp(parts) => {
            for part in parts {
                if let InterpPart::Expr(e) = part {
                    collect_nested_fns_expr(e, out);
                }
            }
        }
        ExprKind::Unary { expr: inner, .. }
        | ExprKind::Cast { expr: inner, .. }
        | ExprKind::Try(inner)
        | ExprKind::Await(inner) => collect_nested_fns_expr(inner, out),
        ExprKind::Binary { lhs, rhs, .. } | ExprKind::Pipe { lhs, rhs } => {
            collect_nested_fns_expr(lhs, out);
            collect_nested_fns_expr(rhs, out);
        }
        ExprKind::Assign { target, value, .. } => {
            collect_nested_fns_expr(target, out);
            collect_nested_fns_expr(value, out);
        }
        ExprKind::Call { callee, args } => {
            collect_nested_fns_expr(callee, out);
            for a in args {
                collect_nested_fns_expr(a, out);
            }
        }
        ExprKind::Closure { body, .. } => collect_nested_fns_expr(body, out),
        ExprKind::FieldAccess { object, .. } | ExprKind::TupleIndex { target: object, .. } => {
            collect_nested_fns_expr(object, out)
        }
        ExprKind::Index { target, index } => {
            collect_nested_fns_expr(target, out);
            collect_nested_fns_expr(index, out);
        }
        ExprKind::ArrayLit(elems) | ExprKind::TupleLit(elems) | ExprKind::SetLit(elems) => {
            for e in elems {
                collect_nested_fns_expr(e, out);
            }
        }
        ExprKind::MapLit(pairs) => {
            for (k, v) in pairs {
                collect_nested_fns_expr(k, out);
                collect_nested_fns_expr(v, out);
            }
        }
        ExprKind::StructLit { fields, .. } => {
            for f in fields {
                collect_nested_fns_expr(&f.value, out);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            collect_nested_fns_expr(scrutinee, out);
            for arm in arms {
                collect_nested_fns_expr(&arm.body, out);
            }
        }
        ExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            collect_nested_fns_expr(cond, out);
            collect_nested_fns(then_block, out);
            collect_nested_fns_else(else_branch, out);
        }
        ExprKind::IfLet {
            expr: inner,
            then_block,
            else_branch,
            ..
        } => {
            collect_nested_fns_expr(inner, out);
            collect_nested_fns(then_block, out);
            collect_nested_fns_else(else_branch, out);
        }
        ExprKind::Block(b) | ExprKind::Unsafe(b) | ExprKind::Async(b) => collect_nested_fns(b, out),
    }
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
