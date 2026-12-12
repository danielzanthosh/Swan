# Technical Decision Log (ADRs)

This document records major architectural and language design decisions for Swan, including alternatives considered, trade-offs, and rationale.

---

## ADR-001: Rust as Compiler Implementation Language
- **Status**: Accepted (`[Committed]`)
- **Context**: Swan needs a fast, memory-safe, cross-platform compiler capable of integrating with LLVM and shipping as a single native CLI binary.
- **Options Considered**:
  1. *Rust*: Strong algebraic data types (`enum`/`match`), zero-cost abstractions, mature tooling (`cargo`), strong LLVM ecosystem (`inkwell`/`llvm-sys`).
  2. *C++*: Direct LLVM C++ API access, but manual memory management and slower iteration safety.
  3. *Go / TypeScript*: Fast prototyping, but weaker ADT/pattern-matching ergonomics and GC/FFI friction with LLVM.
- **Decision**: **Rust**.
- **Trade-offs**: Rust's borrow checker imposes slightly higher upfront design discipline on AST/IR graphs (mitigated by using `NodeId`/`TypeId` arena indices instead of reference-counted cycles), but eliminates entire classes of compiler segfaults and memory leaks.

---

## ADR-002: LLVM as Future Native Code-Generation Backend
- **Status**: Proposed (`[Committed]` for investigation)
- **Context**: Swan's long-term goal is competitive native performance across x86_64, ARM64, and WebAssembly.
- **Options Considered**:
  1. *LLVM*: Industry-standard optimizations, multi-target codegen, DWARF/PDB debug info, WASM support.
  2. *Cranelift*: Much faster compile times and pure-Rust integration, but fewer aggressive optimizations than LLVM for peak runtime performance.
  3. *Transpile to C*: Portable, but loses control over ABI, tail calls, debug info, and UB pitfalls.
- **Decision**: Investigate **LLVM** as the primary release backend (with Cranelift remaining a viable future option for fast debug builds).
- **Trade-offs**: Heavy build-time dependency; hence deferred to Phase 6 so it does not slow down `0.0.1` language iteration.

---

## ADR-003: Interpreter-First Execution Strategy for `0.0.1`
- **Status**: Accepted (`[Committed]`)
- **Context**: Swan's semantics, type system, and diagnostics are still evolving.
- **Decision**: Build a **typed tree-walking interpreter** first, executing directly on the type-checked AST.
- **Rationale**: Allows rapid validation of syntax, scoping, type checking, and diagnostics without the complexity of MIR lowering or LLVM linking. Semantic equivalence tests will ensure the later LLVM backend matches the interpreter.

---

## ADR-004: Strict Static Typing with Local Inference and No Implicit Numeric Coercions
- **Status**: Proposed (`[Committed]` static typing)
- **Context**: Balancing beginner-friendly ergonomics (`age := 16`) with systems-level predictability.
- **Decision**:
  - Local `:=` bindings infer types from initializers.
  - Function parameters and non-`Unit` return types require explicit annotations.
  - `Int` (`i64`) and `Float` (`f64`) never implicitly coerce; `Bool` is the only valid condition type.
- **Rationale**: Explicit function signatures keep type inference local, fast, and capable of producing clear, localized error messages. Fixed-width `Int = i64` avoids 32-bit/64-bit portability surprises.

---

## ADR-005: Mutability Model (`mut` Bindings & Value Semantics)
- **Status**: Proposed
- **Context**: Developers must be able to reason about where state changes occur.
- **Decision**:
  - Variables declared with `:=` are immutable bindings by default.
  - `mut x := ...` permits reassignment and in-place mutation of `x` and its owned fields.
  - Structs default to **value semantics** (moving or copying on assignment), preventing accidental shared mutable aliasing.
- **Unresolved Question**: Whether function parameters should allow `mut` to mean "mutable local copy" vs "mutable borrow of caller's variable" (requires finalizing ownership parameter modes).

---

## ADR-006: Adaptive Programming as Deterministic Compile-Time Inference
- **Status**: Proposed (`[Committed]` direction)
- **Context**: Swan's defining identity is reducing ceremony without hiding cost or sacrificing safety.
- **Decision**: "Adaptive Programming" is strictly **deterministic static analysis** (type inference, borrow inference, lifetime elision, exhaustiveness checking). It is *never* heuristic guessing, AI-driven rewriting, or optimization-dependent behavior.
- **Rationale**: Programmers must be able to rely on identical semantics across debug/release builds and predictable compiler diagnostics when inference needs explicit help.

---

## ADR-007: Ownership Model (Affine Types + Inferred Borrowing, No Mandatory GC)
- **Status**: Proposed / Speculative (Phase 5)
- **Context**: Swan targets compile-time memory safety and deterministic destruction without a mandatory garbage collector.
- **Decision**: Adopt an **affine ownership model** (single owner, deterministic `Drop`, aliasing-XOR-mutability) paired with **call-site borrow inference** and **lifetime elision** so ordinary application code rarely needs `&` or `'a` annotations.
- **Trade-offs**: Function signatures must still carry clear ownership contracts (e.g., default borrowed vs explicit `own`/`mut`) so changing a function's body does not silently break callers.

---

## ADR-008: Statement Termination via Significant Newlines (No Mandatory Semicolons)
- **Status**: Proposed
- **Context**: Clean Swift/Go-like syntax without semicolon noise.
- **Decision**: Newlines terminate statements unless elided inside `(...)`/`[...]`, after binary/unary continuation operators, or before `.` / `|>` / `else`. Optional `;` is supported for single-line statements.
- **Trade-offs**: Requires careful lexer/parser coordination (e.g., `ExprNoStruct` in `if`/`while` conditions), which is well-understood and proven in Go, Swift, and Rust.

---

## ADR-009: Function Parameter Ownership Semantics (Borrow-by-Default + `own`)
- **Status**: Accepted (`[Committed]`)
- **Context**: The initial v0.1 implementation moved non-`Copy` arguments on every user function call while borrowing on built-in `print`/`assert`, conflicting with `docs/specification/ownership.md` Section 3.1.
- **Options Evaluated**:
  1. *Move-by-default (Rust-style)*: Predictable and simple, but without `&T` sigils in everyday syntax, ordinary read-only calls (`log(name)`, `len(name)`) unexpectedly consume arguments, hurting beginner ergonomics and contradicting Adaptive Ownership.
  2. *Explicit ownership on every parameter*: Maximum explicitness, but adds annotation ceremony to every function signature.
  3. *Borrow-by-default with explicit `own`*: Parameters (`f(x: String)`) default to a read-only shared borrow; callers keep ownership and need no `&` sigils. Functions that consume/store/return ownership must declare `f(own x: String)`, causing a deterministic move at the call site.
- **Decision**: **Borrow-by-default with explicit `own`** (Option 3).
- **Rationale**: Aligns `print(x)` and user functions (`greet(x)`) under one uniform rule, requires zero `&` ceremony for the 90% read-only case, makes ownership transfer explicit in function signatures (stable API boundaries, never inferred from function bodies), and compiles cleanly to MIR/LLVM.
- **Consequences**: Moving a borrowed non-`Copy` parameter (e.g., returning it or passing it to an `own` parameter) is a compile-time ownership error (`E0383`).
