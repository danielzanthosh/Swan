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
        Type::String | Type::Array(_) | Type::TypeParam(_) => false,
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

fn transfer_block(
    body: &MirBody,
    bb_id: BasicBlockId,
    mut state: HashMap<DefId, VarState>,
    resolution: &ResolutionMap,
    tc: &TypeCheckResult,
    interner: &StringInterner,
    mut diags: Option<&mut DiagnosticBag>,
) -> HashMap<DefId, VarState> {
    let bb = &body.blocks[bb_id.0];
    for stmt in &bb.stmts {
        match stmt {
            MirStmt::Assign { dest, .. } => {
                state.insert(*dest, VarState::Initialized);
            }
            MirStmt::Move { def_id, span } => {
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
                    if let Some(VarState::Moved(prev_span)) = state.get(def_id).copied() {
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
                        state.insert(*def_id, VarState::Moved(*span));
                    }
                }
            }
            MirStmt::Borrow { def_id, span, .. } => {
                if let Some(VarState::Moved(prev_span)) = state.get(def_id).copied()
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

    // Proper worklist-based fixed-point dataflow analysis (no arbitrary iteration cap).
    // Lattice per variable: None < Initialized < Moved(first_span).
    // Because the variable set is finite and `merge_states` is strictly monotonic,
    // the worklist is mathematically guaranteed to converge to a unique fixed point.
    let mut in_states: Vec<Option<HashMap<DefId, VarState>>> = vec![None; body.blocks.len()];
    in_states[0] = Some(HashMap::new());

    let mut worklist = VecDeque::new();
    worklist.push_back(BasicBlockId(0));

    while let Some(bb_id) = worklist.pop_front() {
        let initial = in_states[bb_id.0].clone().unwrap_or_default();
        let out_state = transfer_block(body, bb_id, initial, resolution, tc, interner, None);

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
                resolution,
                tc,
                interner,
                Some(diags),
            );
        }
    }
}

fn merge_states(
    target: &mut HashMap<DefId, VarState>,
    incoming: &HashMap<DefId, VarState>,
) -> bool {
    let mut changed = false;
    for (&def_id, &inc_state) in incoming {
        match target.get(&def_id).copied() {
            None => {
                target.insert(def_id, inc_state);
                changed = true;
            }
            Some(VarState::Initialized) if matches!(inc_state, VarState::Moved(_)) => {
                target.insert(def_id, inc_state);
                changed = true;
            }
            Some(VarState::Moved(_)) | Some(VarState::Initialized) => {}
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
        let src = r#"
log_twice(s: String) {
    print(s)
    print(s)
}
main() {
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
        let src = r#"
consume(own s: String) {
    print(s)
}
main() {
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
        let src = r#"
bad(s: String) -> String {
    return s
}
main() {
    print(bad("hi"))
}
"#;
        let diags = check_own(src);
        assert!(diags.has_errors());
        assert_eq!(diags.items()[0].code, "E0383");
    }

    #[test]
    fn rejects_conditional_move_merged_after_branch() {
        let src = r#"
consume(own s: String) { print(s) }
main() {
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
        let src = r#"
consume(own s: String) { print(s) }
main() {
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
        let mut src =
            String::from("consume(own s: String) { print(s) }\nmain() {\n    mut s := \"x\"\n");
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
        let src = r#"
consume(own s: String) {
    print(s)
}
main() {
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
        let src = r#"
swap(mut a: Int, mut b: Int) {
    tmp := a
    a = b
    b = tmp
}
main() {
    mut x := 10
    swap(x, x)
}
"#;
        let diags = check_own(src);
        assert!(diags.has_errors());
        assert_eq!(diags.items()[0].code, "E0502");
    }
}
