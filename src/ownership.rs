use std::collections::{HashMap, HashSet};

use crate::diagnostics::{Diagnostic, DiagnosticBag};
use crate::mir::{BasicBlockId, MirBody, MirStmt, Terminator};
use crate::resolve::{DefId, ResolutionMap};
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
            let copy = tc
                .struct_fields
                .get(def_id)
                .is_some_and(|fields| fields.iter().all(|(_, fty)| is_copy_type(*fty, tc, visiting)));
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

    // Forward dataflow over CFG blocks (max iterations bounded for loops)
    let mut in_states: Vec<Option<HashMap<DefId, VarState>>> = vec![None; body.blocks.len()];
    in_states[0] = Some(HashMap::new());

    let mut worklist = vec![BasicBlockId(0)];
    let mut visits = vec![0usize; body.blocks.len()];

    while let Some(bb_id) = worklist.pop() {
        visits[bb_id.0] += 1;
        if visits[bb_id.0] > 16 {
            continue;
        }
        let mut state = in_states[bb_id.0].clone().unwrap_or_default();
        let bb = &body.blocks[bb_id.0];

        for stmt in &bb.stmts {
            match stmt {
                MirStmt::Assign { dest, .. } => {
                    state.insert(*dest, VarState::Initialized);
                }
                MirStmt::Move { def_id, span } => {
                    let is_copy = tc
                        .def_types
                        .get(def_id)
                        .is_some_and(|ty| is_copy_type(*ty, tc, &mut HashSet::new()));
                    if !is_copy {
                        if let Some(VarState::Moved(prev_span)) = state.get(def_id).copied() {
                            let name = interner.resolve(resolution.def(*def_id).name);
                            diags.push(
                                Diagnostic::error(
                                    "E0382",
                                    format!("use of moved value `{}`", name),
                                    *span,
                                )
                                .with_label("value used here after move")
                                .with_note(prev_span, "value moved here"),
                            );
                        } else {
                            state.insert(*def_id, VarState::Moved(*span));
                        }
                    }
                }
                MirStmt::Borrow { def_id, span } => {
                    if let Some(VarState::Moved(prev_span)) = state.get(def_id).copied() {
                        let name = interner.resolve(resolution.def(*def_id).name);
                        diags.push(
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
            }
        }

        let succs: Vec<BasicBlockId> = match bb.terminator {
            Terminator::Goto(next) => vec![next],
            Terminator::Branch { then_bb, else_bb } => vec![then_bb, else_bb],
            Terminator::Return => Vec::new(),
        };
        for succ in succs {
            let changed = match &mut in_states[succ.0] {
                None => {
                    in_states[succ.0] = Some(state.clone());
                    true
                }
                Some(existing) => merge_states(existing, &state),
            };
            if changed {
                worklist.push(succ);
            }
        }
    }
}

fn merge_states(target: &mut HashMap<DefId, VarState>, incoming: &HashMap<DefId, VarState>) -> bool {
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
            _ => {}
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
    fn allows_adaptive_borrow_for_print() {
        let src = r#"
main() {
    s := "Swan"
    print(s)
    print(s)
}
"#;
        let diags = check_own(src);
        assert!(!diags.has_errors());
    }

    #[test]
    fn rejects_use_after_move_of_string() {
        let src = r#"
consume(s: String) {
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
    fn allows_reinitialization_after_move() {
        let src = r#"
consume(s: String) {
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
}
