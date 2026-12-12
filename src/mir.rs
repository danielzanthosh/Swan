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

#[derive(Debug, Clone)]
pub enum MirStmt {
    /// Reads/moves `source` into `dest` (or evaluates a move).
    Assign {
        dest: DefId,
        source: Option<DefId>,
        span: Span,
    },
    /// Consumes/moves a local variable (e.g., passed to a function or returned).
    Move { def_id: DefId, span: Span },
    /// Borrows a local variable read-only (e.g., `print(x)` or `x.len()`).
    Borrow { def_id: DefId, span: Span },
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

pub fn lower_program(program: &Program, resolution: &ResolutionMap) -> Vec<MirBody> {
    let mut bodies = Vec::new();
    for item in &program.items {
        match item {
            Item::Function(f) => bodies.push(lower_fn(f, resolution)),
            Item::Impl(imp) => {
                for m in &imp.methods {
                    bodies.push(lower_fn(m, resolution));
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
    cur = builder.lower_block(&func.body, cur, true);
    builder.set_terminator(cur, Terminator::Return);
    MirBody {
        fn_def,
        blocks: builder.blocks,
    }
}

struct MirBuilder<'a> {
    blocks: Vec<BasicBlock>,
    resolution: &'a ResolutionMap,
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

    fn lower_block(&mut self, block: &Block, mut bb: BasicBlockId, move_tail: bool) -> BasicBlockId {
        for stmt in &block.stmts {
            bb = self.lower_stmt(stmt, bb);
        }
        if let Some(tail) = &block.tail {
            bb = self.lower_expr(tail, bb, move_tail);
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
                }
                bb
            }
            Stmt::Return { value, .. } => {
                if let Some(e) = value {
                    bb = self.lower_expr(e, bb, true);
                }
                self.set_terminator(bb, Terminator::Return);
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
                let body_end = self.lower_block(body, body_bb, false);
                self.set_terminator(body_end, Terminator::Goto(cond_bb));
                after_bb
            }
            Stmt::Loop { body, .. } => {
                let body_bb = self.new_block();
                self.set_terminator(bb, Terminator::Goto(body_bb));
                let body_end = self.lower_block(body, body_bb, false);
                self.set_terminator(body_end, Terminator::Goto(body_bb));
                self.new_block()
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
                let body_end = self.lower_block(body, body_bb, false);
                self.set_terminator(body_end, Terminator::Goto(loop_bb));
                after_bb
            }
            Stmt::Expr { expr, .. } => self.lower_expr(expr, bb, false),
            Stmt::Break { .. } | Stmt::Continue { .. } => bb,
        }
    }

    fn lower_expr(&mut self, expr: &Expr, mut bb: BasicBlockId, is_move: bool) -> BasicBlockId {
        match &expr.kind {
            ExprKind::Var(_) => {
                if let Some(&def_id) = self.resolution.node_to_def.get(&expr.id) {
                    let kind = self.resolution.def(def_id).kind;
                    if matches!(kind, DefKind::Local { .. } | DefKind::Param) {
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
                if *op == AssignOp::Assign {
                    if let ExprKind::Var(_) = target.kind {
                        if let Some(&dest) = self.resolution.node_to_def.get(&target.id) {
                            self.push_stmt(
                                bb,
                                MirStmt::Assign {
                                    dest,
                                    source: None,
                                    span: expr.span,
                                },
                            );
                            return bb;
                        }
                    }
                }
                self.lower_expr(target, bb, false)
            }
            ExprKind::Call { callee, args } => {
                let is_borrow_builtin = if let ExprKind::Var(_) = callee.kind {
                    self.resolution.node_to_def.get(&callee.id).is_some_and(|d| {
                        matches!(
                            self.resolution.def(*d).kind,
                            DefKind::BuiltinPrint | DefKind::BuiltinAssert
                        )
                    })
                } else {
                    false
                };
                // Built-in `print` / `assert` and method receivers borrow; user function args move
                bb = self.lower_expr(callee, bb, false);
                for arg in args {
                    bb = self.lower_expr(arg, bb, !is_borrow_builtin);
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
            ExprKind::Unary { expr: inner, .. } | ExprKind::Try(inner) => {
                self.lower_expr(inner, bb, is_move)
            }
            ExprKind::FieldAccess { object, .. } | ExprKind::TupleIndex { target: object, .. } => {
                self.lower_expr(object, bb, false)
            }
            ExprKind::Index { target, index } => {
                bb = self.lower_expr(target, bb, false);
                self.lower_expr(index, bb, false)
            }
            ExprKind::ArrayLit(elems) | ExprKind::TupleLit(elems) => {
                for e in elems {
                    bb = self.lower_expr(e, bb, true);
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
                bb = self.lower_expr(lhs, bb, true);
                self.lower_expr(rhs, bb, false)
            }
            ExprKind::Match { scrutinee, arms } => {
                bb = self.lower_expr(scrutinee, bb, false);
                for arm in arms {
                    bb = self.lower_expr(&arm.body, bb, is_move);
                }
                bb
            }
            ExprKind::Block(b) => self.lower_block(b, bb, is_move),
            ExprKind::Literal(_) | ExprKind::Closure { .. } => bb,
        }
    }
}
