use crate::ast::*;
use crate::resolve::{DefId, DefKind, ResolutionMap};
use crate::source::Span;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct BasicBlockId(pub usize);

#[derive(Debug, Clone)]
pub struct MirBody {
    pub fn_def: DefId,
    pub blocks: Vec<BasicBlock>,
}

#[derive(Debug, Clone)]
pub struct BasicBlock {
    pub stmts: Vec<MirStmt>,
    pub terminator: Terminator,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BorrowKind {
    Shared,
    Mut,
}

#[derive(Debug, Clone)]
pub enum MirStmt {
    /// Initializes or reassigns `dest` (optionally moving from `source`).
    Assign {
        dest: DefId,
        source: Option<DefId>,
        span: Span,
    },
    /// Stores the current MIR stack value through the reference held in `ptr_def` (`*ptr = value`).
    StorePtr { ptr_def: DefId, span: Span },
    /// Consumes/moves a local variable or parameter.
    Move { def_id: DefId, span: Span },
    /// Borrows a local variable (shared or exclusive mutable).
    Borrow {
        def_id: DefId,
        kind: BorrowKind,
        span: Span,
    },
    /// Simultaneous borrows active for a single call expression (checked for aliasing-XOR-mutability).
    CallBorrows {
        borrows: Vec<(DefId, BorrowKind, Span)>,
    },
    /// Deterministic scope-exit drop for a local variable.
    Drop { def_id: DefId, span: Span },
    /// Binds a reference variable `ref_def` to `target_def`.
    BindRef {
        ref_def: DefId,
        target_def: DefId,
        kind: BorrowKind,
        span: Span,
    },
    /// Mutates a variable in place (`x = ...` or `x += ...`).
    Mutate { def_id: DefId, span: Span },
    /// Returns a reference or variable that may hold a local borrow.
    ReturnRef {
        def_id: DefId,
        is_direct: bool,
        span: Span,
    },
}

#[derive(Debug, Clone)]
pub enum Terminator {
    Goto(BasicBlockId),
    Branch {
        then_bb: BasicBlockId,
        else_bb: BasicBlockId,
    },
    Return,
}

#[derive(Copy, Clone, Debug)]
struct LoopTargets {
    continue_bb: BasicBlockId,
    break_bb: BasicBlockId,
}

pub fn lower_program(program: &Program, resolution: &ResolutionMap) -> Vec<MirBody> {
    let mut bodies = Vec::new();
    for item in &program.items {
        match item {
            Item::Function(f) => {
                bodies.push(lower_fn(f, resolution));
                let mut nested = Vec::new();
                crate::ast::collect_nested_fns(&f.body, &mut nested);
                for decl in nested {
                    bodies.push(lower_fn(decl, resolution));
                }
            }
            Item::Impl(imp) => {
                for m in &imp.methods {
                    bodies.push(lower_fn(m, resolution));
                    let mut nested = Vec::new();
                    crate::ast::collect_nested_fns(&m.body, &mut nested);
                    for decl in nested {
                        bodies.push(lower_fn(decl, resolution));
                    }
                }
            }
            Item::Import(imp) => {
                for sub in &imp.items {
                    if let Item::Function(f) = sub {
                        bodies.push(lower_fn(f, resolution));
                        let mut nested = Vec::new();
                        crate::ast::collect_nested_fns(&f.body, &mut nested);
                        for decl in nested {
                            bodies.push(lower_fn(decl, resolution));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    bodies
}

fn lower_fn(func: &FnDecl, resolution: &ResolutionMap) -> MirBody {
    let fn_def = resolution.node_to_def[&func.id];
    let mut builder = MirBuilder {
        blocks: Vec::new(),
        resolution,
        loop_stack: Vec::new(),
        in_return: false,
    };
    let entry = builder.new_block();
    let mut cur = entry;
    for p in &func.params {
        if let Some(&pdef) = resolution.node_to_def.get(&p.id) {
            builder.push_stmt(
                cur,
                MirStmt::Assign {
                    dest: pdef,
                    source: None,
                    span: p.span,
                },
            );
        }
    }
    builder.in_return = true;
    cur = builder.lower_block(&func.body, cur, true);
    builder.in_return = false;
    builder.set_terminator(cur, Terminator::Return);
    MirBody {
        fn_def,
        blocks: builder.blocks,
    }
}

struct MirBuilder<'a> {
    blocks: Vec<BasicBlock>,
    resolution: &'a ResolutionMap,
    loop_stack: Vec<LoopTargets>,
    /// True only while lowering an expression whose value is the enclosing
    /// function's return value (function tail or explicit `return`).
    /// Used to emit `ReturnRef` for implicit returns of references, which
    /// the ownership checker validates (E0515).
    in_return: bool,
}

impl<'a> MirBuilder<'a> {
    fn new_block(&mut self) -> BasicBlockId {
        let id = BasicBlockId(self.blocks.len());
        self.blocks.push(BasicBlock {
            stmts: Vec::new(),
            terminator: Terminator::Return,
        });
        id
    }

    fn push_stmt(&mut self, bb: BasicBlockId, stmt: MirStmt) {
        self.blocks[bb.0].stmts.push(stmt);
    }

    fn set_terminator(&mut self, bb: BasicBlockId, term: Terminator) {
        self.blocks[bb.0].terminator = term;
    }

    /// Emit a `ReturnRef` marker when `expr` directly produces a reference:
    /// `&x`/`&mut x` (direct) or a variable holding a reference (indirect).
    /// The ownership checker resolves these to E0515 when the ultimate
    /// target is a local of the returning function.
    fn emit_return_ref(&mut self, bb: BasicBlockId, expr: &Expr) {
        match &expr.kind {
            ExprKind::Unary {
                op: UnaryOp::Ref | UnaryOp::RefMut,
                expr: inner,
            } => {
                if let ExprKind::Var(_) = inner.kind
                    && let Some(&def_id) = self.resolution.node_to_def.get(&inner.id)
                {
                    self.push_stmt(
                        bb,
                        MirStmt::ReturnRef {
                            def_id,
                            is_direct: true,
                            span: expr.span,
                        },
                    );
                }
            }
            ExprKind::Var(_) => {
                if let Some(&def_id) = self.resolution.node_to_def.get(&expr.id) {
                    self.push_stmt(
                        bb,
                        MirStmt::ReturnRef {
                            def_id,
                            is_direct: false,
                            span: expr.span,
                        },
                    );
                }
            }
            _ => {}
        }
    }

    fn lower_block(
        &mut self,
        block: &Block,
        mut bb: BasicBlockId,
        move_tail: bool,
    ) -> BasicBlockId {
        // `in_return` applies only to this block's tail expression, not to
        // nested statements (e.g. a let-binding of `&local` inside the body
        // is not a return). Save it, reset for statements, restore for tail.
        let ret = self.in_return;
        self.in_return = false;
        let mut scope_locals: Vec<(DefId, Span)> = Vec::new();
        for stmt in &block.stmts {
            match stmt {
                Stmt::VarDecl { id, span, .. } => {
                    if let Some(&dest) = self.resolution.node_to_def.get(id) {
                        scope_locals.push((dest, *span));
                    }
                }
                Stmt::TupleDecl { bindings, .. } => {
                    for b in bindings {
                        if let Some(&dest) = self.resolution.node_to_def.get(&b.id) {
                            scope_locals.push((dest, b.span));
                        }
                    }
                }
                _ => {}
            }
            bb = self.lower_stmt(stmt, bb);
        }
        if let Some(tail) = &block.tail {
            self.in_return = ret;
            bb = self.lower_expr(tail, bb, move_tail);
            self.in_return = false;
            if ret {
                self.emit_return_ref(bb, tail);
            }
        }
        for (def_id, span) in scope_locals.into_iter().rev() {
            self.push_stmt(bb, MirStmt::Drop { def_id, span });
        }
        bb
    }

    fn lower_stmt(&mut self, stmt: &Stmt, mut bb: BasicBlockId) -> BasicBlockId {
        match stmt {
            Stmt::VarDecl { id, init, span, .. } => {
                let source = match &init.kind {
                    ExprKind::Var(_) => self.resolution.node_to_def.get(&init.id).copied(),
                    _ => {
                        bb = self.lower_expr(init, bb, true);
                        None
                    }
                };
                if let Some(&dest) = self.resolution.node_to_def.get(id) {
                    if let Some(src) = source {
                        self.push_stmt(
                            bb,
                            MirStmt::Move {
                                def_id: src,
                                span: init.span,
                            },
                        );
                    }
                    self.push_stmt(
                        bb,
                        MirStmt::Assign {
                            dest,
                            source,
                            span: *span,
                        },
                    );
                    if let ExprKind::Unary {
                        op: op @ (UnaryOp::Ref | UnaryOp::RefMut),
                        expr: inner,
                    } = &init.kind
                        && let ExprKind::Var(_) = inner.kind
                        && let Some(&target_def) = self.resolution.node_to_def.get(&inner.id)
                    {
                        self.push_stmt(
                            bb,
                            MirStmt::BindRef {
                                ref_def: dest,
                                target_def,
                                kind: if *op == UnaryOp::RefMut {
                                    BorrowKind::Mut
                                } else {
                                    BorrowKind::Shared
                                },
                                span: init.span,
                            },
                        );
                    }
                }
                bb
            }
            Stmt::TupleDecl { init, .. } => self.lower_expr(init, bb, true),
            Stmt::Return { value, .. } => {
                if let Some(e) = value {
                    let saved = self.in_return;
                    self.in_return = true;
                    bb = self.lower_expr(e, bb, true);
                    self.in_return = saved;
                    self.emit_return_ref(bb, e);
                }
                self.set_terminator(bb, Terminator::Return);
                self.new_block()
            }
            Stmt::Break { .. } => {
                if let Some(targets) = self.loop_stack.last().copied() {
                    self.set_terminator(bb, Terminator::Goto(targets.break_bb));
                }
                self.new_block()
            }
            Stmt::Continue { .. } => {
                if let Some(targets) = self.loop_stack.last().copied() {
                    self.set_terminator(bb, Terminator::Goto(targets.continue_bb));
                }
                self.new_block()
            }
            Stmt::While { cond, body, .. } => {
                let cond_bb = self.new_block();
                self.set_terminator(bb, Terminator::Goto(cond_bb));
                let cond_end = self.lower_expr(cond, cond_bb, false);
                let body_bb = self.new_block();
                let after_bb = self.new_block();
                self.set_terminator(
                    cond_end,
                    Terminator::Branch {
                        then_bb: body_bb,
                        else_bb: after_bb,
                    },
                );
                self.loop_stack.push(LoopTargets {
                    continue_bb: cond_bb,
                    break_bb: after_bb,
                });
                let body_end = self.lower_block(body, body_bb, false);
                self.loop_stack.pop();
                self.set_terminator(body_end, Terminator::Goto(cond_bb));
                after_bb
            }
            Stmt::Loop { body, .. } => {
                let body_bb = self.new_block();
                let after_bb = self.new_block();
                self.set_terminator(bb, Terminator::Goto(body_bb));
                self.loop_stack.push(LoopTargets {
                    continue_bb: body_bb,
                    break_bb: after_bb,
                });
                let body_end = self.lower_block(body, body_bb, false);
                self.loop_stack.pop();
                self.set_terminator(body_end, Terminator::Goto(body_bb));
                after_bb
            }
            Stmt::For {
                var_id,
                iter,
                body,
                span,
                ..
            } => {
                bb = self.lower_expr(iter, bb, false);
                let loop_bb = self.new_block();
                self.set_terminator(bb, Terminator::Goto(loop_bb));
                if let Some(&vdef) = self.resolution.node_to_def.get(var_id) {
                    self.push_stmt(
                        loop_bb,
                        MirStmt::Assign {
                            dest: vdef,
                            source: None,
                            span: *span,
                        },
                    );
                }
                let body_bb = self.new_block();
                let after_bb = self.new_block();
                self.set_terminator(
                    loop_bb,
                    Terminator::Branch {
                        then_bb: body_bb,
                        else_bb: after_bb,
                    },
                );
                self.loop_stack.push(LoopTargets {
                    continue_bb: loop_bb,
                    break_bb: after_bb,
                });
                let body_end = self.lower_block(body, body_bb, false);
                self.loop_stack.pop();
                self.set_terminator(body_end, Terminator::Goto(loop_bb));
                after_bb
            }
            Stmt::Expr { expr, .. } => self.lower_expr(expr, bb, false),
            Stmt::FnDecl { .. } => bb,
        }
    }

    fn callee_param_modes(&self, callee: &Expr) -> Option<&[ParamMode]> {
        match &callee.kind {
            ExprKind::Var(_) => {
                let def_id = self.resolution.node_to_def.get(&callee.id)?;
                self.resolution
                    .fn_param_modes
                    .get(def_id)
                    .map(Vec::as_slice)
            }
            ExprKind::FieldAccess { object, field, .. } => {
                if let ExprKind::Var(_) = object.kind
                    && let Some(&obj_def) = self.resolution.node_to_def.get(&object.id)
                    && self.resolution.def(obj_def).kind == DefKind::Module
                    && let Some(&(fn_def, _)) =
                        self.resolution.module_exports.get(&(obj_def, *field))
                {
                    return self
                        .resolution
                        .fn_param_modes
                        .get(&fn_def)
                        .map(Vec::as_slice);
                }
                None
            }
            _ => None,
        }
    }

    fn lower_expr(&mut self, expr: &Expr, mut bb: BasicBlockId, is_move: bool) -> BasicBlockId {
        match &expr.kind {
            ExprKind::Var(_) => {
                if let Some(&def_id) = self.resolution.node_to_def.get(&expr.id) {
                    let kind = self.resolution.def(def_id).kind;
                    if matches!(kind, DefKind::Local { .. } | DefKind::Param { .. }) {
                        if is_move {
                            self.push_stmt(
                                bb,
                                MirStmt::Move {
                                    def_id,
                                    span: expr.span,
                                },
                            );
                        } else {
                            self.push_stmt(
                                bb,
                                MirStmt::Borrow {
                                    def_id,
                                    kind: BorrowKind::Shared,
                                    span: expr.span,
                                },
                            );
                        }
                    }
                }
                bb
            }
            ExprKind::Assign { op, target, value } => {
                bb = self.lower_expr(value, bb, true);
                if let ExprKind::Var(_) = target.kind
                    && let Some(&dest) = self.resolution.node_to_def.get(&target.id)
                {
                    self.push_stmt(
                        bb,
                        MirStmt::Mutate {
                            def_id: dest,
                            span: expr.span,
                        },
                    );
                    if *op == AssignOp::Assign {
                        self.push_stmt(
                            bb,
                            MirStmt::Assign {
                                dest,
                                source: None,
                                span: expr.span,
                            },
                        );
                    }
                    return bb;
                }
                if let ExprKind::Unary {
                    op: UnaryOp::Deref,
                    expr: ptr_expr,
                } = &target.kind
                {
                    if *op == AssignOp::Assign
                        && let ExprKind::Var(_) = ptr_expr.kind
                        && let Some(&ptr_def) = self.resolution.node_to_def.get(&ptr_expr.id)
                    {
                        self.push_stmt(
                            bb,
                            MirStmt::Borrow {
                                def_id: ptr_def,
                                kind: BorrowKind::Shared,
                                span: ptr_expr.span,
                            },
                        );
                        self.push_stmt(
                            bb,
                            MirStmt::StorePtr {
                                ptr_def,
                                span: expr.span,
                            },
                        );
                        return bb;
                    }
                    return self.lower_expr(ptr_expr, bb, false);
                }
                self.lower_expr(target, bb, false)
            }
            ExprKind::Call { callee, args } => {
                let modes = self.callee_param_modes(callee).map(|m| m.to_vec());
                bb = self.lower_expr(callee, bb, false);
                let mut call_borrows = Vec::new();
                for (idx, arg) in args.iter().enumerate() {
                    let mode = modes
                        .as_ref()
                        .and_then(|m| m.get(idx))
                        .copied()
                        .unwrap_or(ParamMode::Borrow);
                    match mode {
                        ParamMode::Own => {
                            bb = self.lower_expr(arg, bb, true);
                        }
                        ParamMode::Mut => {
                            if let ExprKind::Var(_) = arg.kind
                                && let Some(&def_id) = self.resolution.node_to_def.get(&arg.id)
                            {
                                self.push_stmt(
                                    bb,
                                    MirStmt::Borrow {
                                        def_id,
                                        kind: BorrowKind::Mut,
                                        span: arg.span,
                                    },
                                );
                                call_borrows.push((def_id, BorrowKind::Mut, arg.span));
                            } else {
                                bb = self.lower_expr(arg, bb, false);
                            }
                        }
                        ParamMode::Borrow => {
                            if let ExprKind::Var(_) = arg.kind
                                && let Some(&def_id) = self.resolution.node_to_def.get(&arg.id)
                            {
                                call_borrows.push((def_id, BorrowKind::Shared, arg.span));
                            }
                            bb = self.lower_expr(arg, bb, false);
                        }
                    }
                }
                if !call_borrows.is_empty() {
                    self.push_stmt(
                        bb,
                        MirStmt::CallBorrows {
                            borrows: call_borrows,
                        },
                    );
                }
                bb
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                bb = self.lower_expr(cond, bb, false);
                let then_bb = self.new_block();
                let else_bb = self.new_block();
                let join_bb = self.new_block();
                self.set_terminator(bb, Terminator::Branch { then_bb, else_bb });

                let then_end = self.lower_block(then_block, then_bb, is_move);
                self.set_terminator(then_end, Terminator::Goto(join_bb));

                let else_end = match else_branch {
                    Some(ElseBranch::Block(b)) => self.lower_block(b, else_bb, is_move),
                    Some(ElseBranch::If(e)) => self.lower_expr(e, else_bb, is_move),
                    None => else_bb,
                };
                self.set_terminator(else_end, Terminator::Goto(join_bb));
                join_bb
            }
            ExprKind::Binary { lhs, rhs, .. } => {
                bb = self.lower_expr(lhs, bb, false);
                self.lower_expr(rhs, bb, false)
            }
            ExprKind::Unary { op, expr: inner } => match op {
                UnaryOp::Ref => {
                    if let ExprKind::Var(_) = inner.kind
                        && let Some(&def_id) = self.resolution.node_to_def.get(&inner.id)
                    {
                        self.push_stmt(
                            bb,
                            MirStmt::Borrow {
                                def_id,
                                kind: BorrowKind::Shared,
                                span: expr.span,
                            },
                        );
                        bb
                    } else {
                        self.lower_expr(inner, bb, false)
                    }
                }
                UnaryOp::RefMut => {
                    if let ExprKind::Var(_) = inner.kind
                        && let Some(&def_id) = self.resolution.node_to_def.get(&inner.id)
                    {
                        self.push_stmt(
                            bb,
                            MirStmt::Borrow {
                                def_id,
                                kind: BorrowKind::Mut,
                                span: expr.span,
                            },
                        );
                        bb
                    } else {
                        self.lower_expr(inner, bb, false)
                    }
                }
                UnaryOp::Deref => self.lower_expr(inner, bb, false),
                UnaryOp::Neg | UnaryOp::Not => self.lower_expr(inner, bb, is_move),
            },
            ExprKind::Cast { expr: inner, .. } | ExprKind::Try(inner) => {
                self.lower_expr(inner, bb, is_move)
            }
            ExprKind::FieldAccess { object, .. } | ExprKind::TupleIndex { target: object, .. } => {
                self.lower_expr(object, bb, false)
            }
            ExprKind::Index { target, index } => {
                bb = self.lower_expr(target, bb, false);
                self.lower_expr(index, bb, false)
            }
            ExprKind::ArrayLit(elems) | ExprKind::TupleLit(elems) | ExprKind::SetLit(elems) => {
                for e in elems {
                    bb = self.lower_expr(e, bb, true);
                }
                bb
            }
            ExprKind::MapLit(pairs) => {
                for (k, v) in pairs {
                    bb = self.lower_expr(k, bb, true);
                    bb = self.lower_expr(v, bb, true);
                }
                bb
            }
            ExprKind::StructLit { fields, .. } => {
                for f in fields {
                    bb = self.lower_expr(&f.value, bb, true);
                }
                bb
            }
            ExprKind::StringInterp(parts) => {
                for part in parts {
                    if let InterpPart::Expr(e) = part {
                        bb = self.lower_expr(e, bb, false);
                    }
                }
                bb
            }
            ExprKind::Pipe { lhs, rhs } => {
                let first_is_own = match &rhs.kind {
                    ExprKind::Call { callee, .. } => self
                        .callee_param_modes(callee)
                        .and_then(|m| m.first())
                        .is_some_and(|m| *m == ParamMode::Own),
                    _ => self
                        .callee_param_modes(rhs)
                        .and_then(|m| m.first())
                        .is_some_and(|m| *m == ParamMode::Own),
                };
                bb = self.lower_expr(lhs, bb, first_is_own);
                if let ExprKind::Call { callee, args } = &rhs.kind {
                    let modes = self.callee_param_modes(callee).map(|m| m.to_vec());
                    bb = self.lower_expr(callee, bb, false);
                    for (idx, arg) in args.iter().enumerate() {
                        let arg_move = modes
                            .as_ref()
                            .and_then(|m| m.get(idx + 1))
                            .is_some_and(|mode| *mode == ParamMode::Own);
                        bb = self.lower_expr(arg, bb, arg_move);
                    }
                    bb
                } else {
                    self.lower_expr(rhs, bb, false)
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                bb = self.lower_expr(scrutinee, bb, false);
                let join_bb = self.new_block();
                for arm in arms {
                    let arm_bb = self.new_block();
                    // Connect via branch/goto in a chain or directly from bb
                    let arm_end = self.lower_expr(&arm.body, arm_bb, is_move);
                    if self.in_return {
                        self.emit_return_ref(arm_end, &arm.body);
                    }
                    self.set_terminator(arm_end, Terminator::Goto(join_bb));
                }
                self.set_terminator(bb, Terminator::Goto(join_bb));
                join_bb
            }
            ExprKind::IfLet {
                expr: scrut,
                then_block,
                else_branch,
                ..
            } => {
                bb = self.lower_expr(scrut, bb, false);
                let then_bb = self.new_block();
                let else_bb = self.new_block();
                let join_bb = self.new_block();
                self.set_terminator(bb, Terminator::Branch { then_bb, else_bb });

                let then_end = self.lower_block(then_block, then_bb, is_move);
                self.set_terminator(then_end, Terminator::Goto(join_bb));

                let else_end = match else_branch {
                    Some(ElseBranch::Block(b)) => self.lower_block(b, else_bb, is_move),
                    Some(ElseBranch::If(e)) => self.lower_expr(e, else_bb, is_move),
                    None => else_bb,
                };
                self.set_terminator(else_end, Terminator::Goto(join_bb));
                join_bb
            }
            ExprKind::Block(b) | ExprKind::Unsafe(b) | ExprKind::Async(b) => {
                self.lower_block(b, bb, is_move)
            }
            ExprKind::Await(inner) => self.lower_expr(inner, bb, false),
            ExprKind::Literal(_) | ExprKind::Closure { .. } => bb,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::DiagnosticBag;
    use crate::lexer::lex;
    use crate::parser::parse;
    use crate::resolve::resolve_program;
    use crate::source::{SourceMap, StringInterner};

    #[test]
    fn mir_lowers_break_and_continue_to_explicit_gotos() {
        let src = r#"fn main() {
    mut i := 0
    while i < 10 {
        i += 1
        if i == 3 {
            continue
        }
        if i == 7 {
            break
        }
    }
}
"#;
        let mut sm = SourceMap::new();
        let fid = sm.add_file("test.swan", src);
        let mut interner = StringInterner::new();
        let mut diags = DiagnosticBag::new();
        let tokens = lex(fid, src, &mut interner, &mut diags);
        let prog = parse(&tokens, &mut interner, &mut diags);
        let res = resolve_program(&prog, &mut interner, &mut diags);
        assert!(!diags.has_errors());

        let bodies = lower_program(&prog, &res);
        assert_eq!(bodies.len(), 1);
        let body = &bodies[0];

        // Verify there are at least 2 Goto terminators targeting different blocks (continue->cond_bb, break->after_bb)
        let gotos: Vec<BasicBlockId> = body
            .blocks
            .iter()
            .filter_map(|b| match b.terminator {
                Terminator::Goto(target) => Some(target),
                _ => None,
            })
            .collect();
        assert!(gotos.len() >= 4);
        // Must have a Branch for the while loop
        assert!(
            body.blocks
                .iter()
                .any(|b| matches!(b.terminator, Terminator::Branch { .. }))
        );
        // Must emit deterministic Drop for local `i`
        assert!(
            body.blocks
                .iter()
                .any(|b| b.stmts.iter().any(|s| matches!(s, MirStmt::Drop { .. })))
        );
    }
}
