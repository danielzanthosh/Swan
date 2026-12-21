use std::collections::{HashMap, HashSet, VecDeque};

use crate::ast::ParamMode;
use crate::diagnostics::{Diagnostic, DiagnosticBag};
use crate::mir::{BasicBlockId, BorrowKind, MirBody, MirStmt, Terminator};
use crate::resolve::{DefId, DefKind, ResolutionMap};
use crate::source::{Span, StringInterner};
use crate::typecheck::{Type, TypeCheckResult, TypeId};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum VarState {
    Initialized,
    Moved(Span),
}

pub fn check_ownership(
    bodies: &[MirBody],
    resolution: &ResolutionMap,
    tc: &TypeCheckResult,
    interner: &StringInterner,
    diags: &mut DiagnosticBag,
) {
    for body in bodies {
        check_body(body, resolution, tc, interner, diags);
    }
}

fn is_copy_type(ty_id: TypeId, tc: &TypeCheckResult, visiting: &mut HashSet<DefId>) -> bool {
    match tc.types.get(ty_id) {
        Type::Int
        | Type::Float
        | Type::Bool
        | Type::Char
        | Type::Unit
        | Type::Never
        | Type::Range
        | Type::Function { .. }
        | Type::Error => true,
        Type::Ref { mutable, .. } => !mutable,
        Type::String
        | Type::Array(_)
        | Type::Map(_, _)
        | Type::Set(_)
        | Type::TypeParam(_)
        | Type::Future(_) => false,
        Type::Tuple(elems) => elems.iter().all(|e| is_copy_type(*e, tc, visiting)),
        Type::Struct(def_id) => {
            if !visiting.insert(*def_id) {
                return false;
            }
            let copy = tc.struct_fields.get(def_id).is_some_and(|fields| {
                fields
                    .iter()
                    .all(|(_, fty)| is_copy_type(*fty, tc, visiting))
            });
            visiting.remove(def_id);
            copy
        }
        Type::Enum(def_id) | Type::Applied { base: def_id, .. } => {
            if !visiting.insert(*def_id) {
                return false;
            }
            let copy = tc.enum_variants.get(def_id).is_some_and(|vars| {
                vars.iter()
                    .all(|(_, _, ftys)| ftys.iter().all(|fty| is_copy_type(*fty, tc, visiting)))
            });
            visiting.remove(def_id);
            copy
        }
    }
}

fn is_def_copy(def_id: DefId, tc: &TypeCheckResult) -> bool {
    tc.def_types
        .get(&def_id)
        .is_some_and(|ty| is_copy_type(*ty, tc, &mut HashSet::new()))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct FlowState {
    vars: HashMap<DefId, VarState>,
    borrows: HashMap<DefId, (DefId, BorrowKind, Span)>,
}

fn stmt_uses_def(stmt: &MirStmt) -> Vec<DefId> {
    match stmt {
        MirStmt::Assign { source, .. } => source.iter().copied().collect(),
        MirStmt::Move { def_id, .. }
        | MirStmt::Borrow { def_id, .. }
        | MirStmt::Mutate { def_id, .. }
        | MirStmt::ReturnRef { def_id, .. }
        | MirStmt::StorePtr {
            ptr_def: def_id, ..
        } => vec![*def_id],
        MirStmt::CallBorrows { borrows } => borrows.iter().map(|(d, _, _)| *d).collect(),
        MirStmt::BindRef { target_def, .. } => vec![*target_def],
        MirStmt::Drop { .. } => Vec::new(),
    }
}

fn compute_live_after(body: &MirBody) -> Vec<Vec<HashSet<DefId>>> {
    let n = body.blocks.len();
    let mut live_in: Vec<HashSet<DefId>> = vec![HashSet::new(); n];
    let mut live_out: Vec<HashSet<DefId>> = vec![HashSet::new(); n];

    let mut changed = true;
    while changed {
        changed = false;
        for bb_idx in (0..n).rev() {
            let mut out = HashSet::new();
            match body.blocks[bb_idx].terminator {
                Terminator::Goto(next) => {
                    out.extend(&live_in[next.0]);
                }
                Terminator::Branch { then_bb, else_bb } => {
                    out.extend(&live_in[then_bb.0]);
                    out.extend(&live_in[else_bb.0]);
                }
                Terminator::Return => {}
            }
            if out != live_out[bb_idx] {
                live_out[bb_idx] = out.clone();
                changed = true;
            }
            let mut cur = out;
            for stmt in body.blocks[bb_idx].stmts.iter().rev() {
                if let MirStmt::Assign { dest, .. } = stmt {
                    cur.remove(dest);
                }
                for u in stmt_uses_def(stmt) {
                    cur.insert(u);
                }
            }
            if cur != live_in[bb_idx] {
                live_in[bb_idx] = cur;
                changed = true;
            }
        }
    }

    let mut per_stmt_live_after = Vec::with_capacity(n);
    for bb_idx in 0..n {
        let stmts = &body.blocks[bb_idx].stmts;
        let mut after = vec![HashSet::new(); stmts.len()];
        let mut cur = live_out[bb_idx].clone();
        for i in (0..stmts.len()).rev() {
            after[i] = cur.clone();
            if let MirStmt::Assign { dest, .. } = &stmts[i] {
                cur.remove(dest);
            }
            for u in stmt_uses_def(&stmts[i]) {
                cur.insert(u);
            }
        }
        per_stmt_live_after.push(after);
    }
    per_stmt_live_after
}

fn find_live_borrow(
    borrows: &HashMap<DefId, (DefId, BorrowKind, Span)>,
    live_after: &HashSet<DefId>,
    target: DefId,
    exclude_ref: Option<DefId>,
) -> Option<(DefId, BorrowKind, Span)> {
    borrows.iter().find_map(|(&ref_def, &(t, k, sp))| {
        if Some(ref_def) != exclude_ref && t == target && live_after.contains(&ref_def) {
            Some((ref_def, k, sp))
        } else {
            None
        }
    })
}

struct CheckCtx<'a> {
    resolution: &'a ResolutionMap,
    tc: &'a TypeCheckResult,
    interner: &'a StringInterner,
}

fn transfer_block(
    body: &MirBody,
    bb_id: BasicBlockId,
    mut state: FlowState,
    live_after: &[Vec<HashSet<DefId>>],
    ctx: &CheckCtx<'_>,
    mut diags: Option<&mut DiagnosticBag>,
) -> FlowState {
    let resolution = ctx.resolution;
    let tc = ctx.tc;
    let interner = ctx.interner;
    let bb = &body.blocks[bb_id.0];
    for (stmt_idx, stmt) in bb.stmts.iter().enumerate() {
        let live = &live_after[bb_id.0][stmt_idx];
        match stmt {
            MirStmt::Assign { dest, .. } => {
                state.vars.insert(*dest, VarState::Initialized);
                state.borrows.remove(dest);
            }
            MirStmt::BindRef {
                ref_def,
                target_def,
                kind,
                span,
            } => {
                state.borrows.insert(*ref_def, (*target_def, *kind, *span));
            }
            MirStmt::Mutate { def_id, span } => {
                if let Some((_, _, borrow_span)) =
                    find_live_borrow(&state.borrows, live, *def_id, None)
                    && let Some(ref mut bag) = diags
                {
                    let name = interner.resolve(resolution.def(*def_id).name);
                    bag.push(
                        Diagnostic::error(
                            "E0506",
                            format!("cannot assign to `{}` because it is borrowed", name),
                            *span,
                        )
                        .with_label("assignment to borrowed value occurs here")
                        .with_note(borrow_span, "borrow of value occurs here"),
                    );
                }
            }
            MirStmt::StorePtr { ptr_def, span } => {
                if let Some((_, _, borrow_span)) =
                    find_live_borrow(&state.borrows, live, *ptr_def, None)
                    && let Some(ref mut bag) = diags
                {
                    let name = interner.resolve(resolution.def(*ptr_def).name);
                    bag.push(
                        Diagnostic::error(
                            "E0506",
                            format!("cannot assign through `{}` because it is borrowed", name),
                            *span,
                        )
                        .with_label("assignment through borrowed reference occurs here")
                        .with_note(borrow_span, "borrow of reference occurs here"),
                    );
                }
                if let Some(VarState::Moved(prev_span)) = state.vars.get(ptr_def).copied()
                    && let Some(ref mut bag) = diags
                {
                    let name = interner.resolve(resolution.def(*ptr_def).name);
                    bag.push(
                        Diagnostic::error("E0382", format!("use of moved value `{}`", name), *span)
                            .with_label("reference used here after move")
                            .with_note(prev_span, "reference moved here"),
                    );
                }
            }
            MirStmt::ReturnRef {
                def_id,
                is_direct,
                span,
            } => {
                let local_target = if *is_direct {
                    matches!(resolution.def(*def_id).kind, DefKind::Local { .. }).then_some(*def_id)
                } else {
                    state.borrows.get(def_id).and_then(|&(t, _, _)| {
                        matches!(resolution.def(t).kind, DefKind::Local { .. }).then_some(t)
                    })
                };
                if let Some(target_def) = local_target
                    && let Some(ref mut bag) = diags
                {
                    let name = interner.resolve(resolution.def(target_def).name);
                    bag.push(
                        Diagnostic::error(
                            "E0515",
                            format!("cannot return reference to local variable `{}`", name),
                            *span,
                        )
                        .with_note(
                            resolution.def(target_def).span,
                            "local variable is dropped at end of function",
                        ),
                    );
                }
            }
            MirStmt::Move { def_id, span } => {
                if let Some((_, _, borrow_span)) =
                    find_live_borrow(&state.borrows, live, *def_id, None)
                    && let Some(ref mut bag) = diags
                {
                    let name = interner.resolve(resolution.def(*def_id).name);
                    bag.push(
                        Diagnostic::error(
                            "E0505",
                            format!("cannot move out of `{}` because it is borrowed", name),
                            *span,
                        )
                        .with_label("move out of borrowed value occurs here")
                        .with_note(borrow_span, "borrow of value occurs here"),
                    );
                }
                let copy = is_def_copy(*def_id, tc);
                if !copy {
                    if let DefKind::Param {
                        mode: ParamMode::Borrow | ParamMode::Mut,
                    } = resolution.def(*def_id).kind
                    {
                        if let Some(ref mut bag) = diags {
                            let name = interner.resolve(resolution.def(*def_id).name);
                            bag.push(
                                Diagnostic::error(
                                    "E0383",
                                    format!("cannot move out of borrowed parameter `{}`", name),
                                    *span,
                                )
                                .with_help(format!(
                                    "consider declaring the parameter as `own {}`",
                                    name
                                )),
                            );
                        }
                        continue;
                    }
                    if let Some(VarState::Moved(prev_span)) = state.vars.get(def_id).copied() {
                        if let Some(ref mut bag) = diags {
                            let name = interner.resolve(resolution.def(*def_id).name);
                            bag.push(
                                Diagnostic::error(
                                    "E0382",
                                    format!("use of moved value `{}`", name),
                                    *span,
                                )
                                .with_label("value used here after move")
                                .with_note(prev_span, "value moved here"),
                            );
                        }
                    } else {
                        state.vars.insert(*def_id, VarState::Moved(*span));
                    }
                }
            }
            MirStmt::Borrow { def_id, kind, span } => {
                if let Some((_ref_def, active_kind, borrow_span)) =
                    find_live_borrow(&state.borrows, live, *def_id, None)
                    && (*kind == BorrowKind::Mut || active_kind == BorrowKind::Mut)
                    && let Some(ref mut bag) = diags
                {
                    let name = interner.resolve(resolution.def(*def_id).name);
                    let msg = if *kind == BorrowKind::Mut {
                        format!(
                            "cannot borrow `{}` as mutable more than once at a time",
                            name
                        )
                    } else {
                        format!(
                            "cannot borrow `{}` as immutable because it is also borrowed as mutable",
                            name
                        )
                    };
                    bag.push(
                        Diagnostic::error("E0502", msg, *span)
                            .with_label("conflicting borrow occurs here")
                            .with_note(borrow_span, "previous borrow occurs here"),
                    );
                }
                if let Some(VarState::Moved(prev_span)) = state.vars.get(def_id).copied()
                    && let Some(ref mut bag) = diags
                {
                    let name = interner.resolve(resolution.def(*def_id).name);
                    bag.push(
                        Diagnostic::error(
                            "E0382",
                            format!("borrow of moved value `{}`", name),
                            *span,
                        )
                        .with_label("value borrowed here after move")
                        .with_note(prev_span, "value moved here"),
                    );
                }
            }
            MirStmt::CallBorrows { borrows } => {
                if let Some(ref mut bag) = diags {
                    let mut seen: HashMap<DefId, (BorrowKind, Span)> = HashMap::new();
                    for &(def_id, kind, span) in borrows {
                        if let Some(&(prev_kind, prev_span)) = seen.get(&def_id) {
                            if kind == BorrowKind::Mut || prev_kind == BorrowKind::Mut {
                                let name = interner.resolve(resolution.def(def_id).name);
                                bag.push(
                                    Diagnostic::error(
                                        "E0502",
                                        format!(
                                            "cannot borrow `{}` as mutable while also borrowed in the same call",
                                            name
                                        ),
                                        span,
                                    )
                                    .with_label("second borrow occurs here")
                                    .with_note(prev_span, "first borrow occurs here"),
                                );
                            }
                        } else {
                            seen.insert(def_id, (kind, span));
                        }
                    }
                }
            }
            MirStmt::Drop { .. } => {}
        }
    }
    state
}

fn check_body(
    body: &MirBody,
    resolution: &ResolutionMap,
    tc: &TypeCheckResult,
    interner: &StringInterner,
    diags: &mut DiagnosticBag,
) {
    if body.blocks.is_empty() {
        return;
    }

    let live_after = compute_live_after(body);

    // Proper worklist-based fixed-point dataflow analysis (no arbitrary iteration cap).
    // Lattice per variable: None < Initialized < Moved(first_span).
    // Active borrows are joined monotonically by set union.
    let mut in_states: Vec<Option<FlowState>> = vec![None; body.blocks.len()];
    in_states[0] = Some(FlowState::default());

    let mut worklist = VecDeque::new();
    worklist.push_back(BasicBlockId(0));

    let ctx = CheckCtx {
        resolution,
        tc,
        interner,
    };

    while let Some(bb_id) = worklist.pop_front() {
        let initial = in_states[bb_id.0].clone().unwrap_or_default();
        let out_state = transfer_block(body, bb_id, initial, &live_after, &ctx, None);

        let succs: Vec<BasicBlockId> = match body.blocks[bb_id.0].terminator {
            Terminator::Goto(next) => vec![next],
            Terminator::Branch { then_bb, else_bb } => vec![then_bb, else_bb],
            Terminator::Return => Vec::new(),
        };
        for succ in succs {
            let changed = match &mut in_states[succ.0] {
                None => {
                    in_states[succ.0] = Some(out_state.clone());
                    true
                }
                Some(existing) => merge_states(existing, &out_state),
            };
            if changed && !worklist.contains(&succ) {
                worklist.push_back(succ);
            }
        }
    }

    // Emit diagnostics in a single deterministic pass over converged states.
    for (idx, state_opt) in in_states.iter().enumerate() {
        if let Some(state) = state_opt {
            transfer_block(
                body,
                BasicBlockId(idx),
                state.clone(),
                &live_after,
                &ctx,
                Some(diags),
            );
        }
    }
}

fn merge_states(target: &mut FlowState, incoming: &FlowState) -> bool {
    let mut changed = false;
    for (&def_id, &inc_state) in &incoming.vars {
        match target.vars.get(&def_id).copied() {
            None => {
                target.vars.insert(def_id, inc_state);
                changed = true;
            }
            Some(VarState::Initialized) if matches!(inc_state, VarState::Moved(_)) => {
                target.vars.insert(def_id, inc_state);
                changed = true;
            }
            Some(VarState::Moved(_)) | Some(VarState::Initialized) => {}
        }
    }
    for (&ref_def, &binfo) in &incoming.borrows {
        if let std::collections::hash_map::Entry::Vacant(e) = target.borrows.entry(ref_def) {
            e.insert(binfo);
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;
    use crate::mir::lower_program;
    use crate::parser::parse;
    use crate::resolve::resolve_program;
    use crate::source::SourceMap;
    use crate::typecheck::typecheck_program;

    fn check_own(src: &str) -> DiagnosticBag {
        let mut sm = SourceMap::new();
        let fid = sm.add_file("test.swan", src);
        let mut interner = StringInterner::new();
        let mut diags = DiagnosticBag::new();
        let tokens = lex(fid, src, &mut interner, &mut diags);
        let prog = parse(&tokens, &mut interner, &mut diags);
        let res = resolve_program(&prog, &mut interner, &mut diags);
        let tc = typecheck_program(&prog, &res, &interner, &mut diags);
        let mir = lower_program(&prog, &res);
        check_ownership(&mir, &res, &tc, &interner, &mut diags);
        diags
    }

    #[test]
    fn allows_borrow_by_default_on_user_fn_and_print() {
        let src = r#"fn log_twice(s: String) {
    print(s)
    print(s)
}

fn main() {
    s := "Swan"
    log_twice(s)
    print(s)
}
"#;
        let diags = check_own(src);
        assert!(!diags.has_errors());
    }

    #[test]
    fn rejects_use_after_move_with_own_param() {
        let src = r#"fn consume(own s: String) {
    print(s)
}

fn main() {
    s := "Swan"
    consume(s)
    print(s)
}
"#;
        let diags = check_own(src);
        assert!(diags.has_errors());
        assert_eq!(diags.items()[0].code, "E0382");
    }

    #[test]
    fn rejects_moving_out_of_borrowed_param() {
        let src = r#"fn bad(s: String) -> String {
    return s
}

fn main() {
    print(bad("hi"))
}
"#;
        let diags = check_own(src);
        assert!(diags.has_errors());
        assert_eq!(diags.items()[0].code, "E0383");
    }

    #[test]
    fn rejects_conditional_move_merged_after_branch() {
        let src = r#"fn consume(own s: String) {
    print(s)
}

fn main() {
    s := "hello"
    if true {
        consume(s)
    }
    print(s)
}
"#;
        let diags = check_own(src);
        assert!(diags.has_errors());
        assert_eq!(diags.items()[0].code, "E0382");
    }

    #[test]
    fn rejects_move_in_loop_across_back_edge() {
        let src = r#"fn consume(own s: String) {
    print(s)
}

fn main() {
    s := "looped"
    mut i := 0
    while i < 3 {
        consume(s)
        i += 1
    }
}
"#;
        let diags = check_own(src);
        assert!(diags.has_errors());
        assert_eq!(diags.items()[0].code, "E0382");
    }

    #[test]
    fn handles_large_cfg_exceeding_16_blocks() {
        let mut src = String::from(
            "fn consume(own s: String) { print(s) }\nfn main() {\n    mut s := \"x\"\n",
        );
        for i in 0..25 {
            src.push_str(&format!("    if {} < 10 {{ s = \"y\" }}\n", i));
        }
        src.push_str("    consume(s)\n    print(s)\n}\n");
        let diags = check_own(&src);
        assert!(diags.has_errors());
        assert_eq!(diags.items()[0].code, "E0382");
    }

    #[test]
    fn allows_reinitialization_after_move() {
        let src = r#"fn consume(own s: String) {
    print(s)
}

fn main() {
    mut s := "first"
    consume(s)
    s = "second"
    print(s)
}
"#;
        let diags = check_own(src);
        assert!(!diags.has_errors());
    }

    #[test]
    fn rejects_aliased_mut_borrow_in_same_call() {
        let src = r#"fn swap(mut a: Int, mut b: Int) {
    tmp := a
    a = b
    b = tmp
}

fn main() {
    mut x := 10
    swap(x, x)
}
"#;
        let diags = check_own(src);
        assert!(diags.has_errors());
        assert_eq!(diags.items()[0].code, "E0502");
    }

    #[test]
    fn rejects_double_mut_borrow_across_statements() {
        let src = r#"fn main() {
    mut x := 10
    r1 := &mut x
    r2 := &mut x
    *r1 = 20
    *r2 = 30
}
"#;
        let diags = check_own(src);
        assert!(diags.has_errors());
        assert_eq!(diags.items()[0].code, "E0502");
    }

    #[test]
    fn rejects_shared_and_mut_borrow_overlap() {
        let src = r#"fn main() {
    mut x := 10
    r1 := &x
    r2 := &mut x
    print(*r1)
    *r2 = 20
}
"#;
        let diags = check_own(src);
        assert!(diags.has_errors());
        assert_eq!(diags.items()[0].code, "E0502");
    }

    #[test]
    fn rejects_mutation_while_borrowed() {
        let src = r#"fn main() {
    mut x := 10
    r := &x
    x = 20
    print(*r)
}
"#;
        let diags = check_own(src);
        assert!(diags.has_errors());
        assert_eq!(diags.items()[0].code, "E0506");
    }

    #[test]
    fn rejects_move_while_borrowed() {
        let src = r#"fn consume(own s: String) {
    print(s)
}

fn main() {
    s := "hello"
    r := &s
    consume(s)
    print(*r)
}
"#;
        let diags = check_own(src);
        assert!(diags.has_errors());
        assert_eq!(diags.items()[0].code, "E0505");
    }

    #[test]
    fn rejects_returning_ref_to_local() {
        let src = r#"fn bad() -> &Int {
    x := 42
    return &x
}

fn main() {
    _r := bad()
}
"#;
        let diags = check_own(src);
        assert!(diags.has_errors());
        assert_eq!(diags.items()[0].code, "E0515");
    }

    #[test]
    fn allows_nll_reborrow_after_last_use() {
        let src = r#"fn main() {
    mut x := 10
    r1 := &x
    print(*r1)
    x = 20
    r2 := &mut x
    *r2 = 30
    print(x)
}
"#;
        let diags = check_own(src);
        assert!(!diags.has_errors());
    }
}
