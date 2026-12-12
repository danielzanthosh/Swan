# Intermediate Representations (HIR & MIR)

> **Status:** `[Proposed]` (Planned for Phase 4–6; `0.0.1` executes directly from typed AST)

---

## 1. Why Two IRs?

1. **HIR (High-level IR)**: Desugared, resolved, and typed AST.
   - Desugars `x += 1` -> `x = x + 1`, `a |> f(b)` -> `f(a, b)`, `for` loops -> iterator `while` loops, and string interpolation -> string formatting calls.
   - Keeps high-level expressions for type checking and diagnostics.
2. **MIR (Mid-level IR)**: Control-Flow Graph (CFG) of basic blocks with explicit temporary variables, `StorageLive`/`StorageDead`, `Move`/`Copy`/`Borrow` operations, and explicit `Drop` calls.
   - Essential for **Ownership & Borrow Checking** (Phase 5), **Optimization** (constant folding, dead-code elimination), and **LLVM IR Lowering** (Phase 6).

In Swan `0.0.1`, the interpreter executes directly over the **validated, typed AST + `ResolutionMap`** to deliver a clean vertical slice without premature IR complexity.
