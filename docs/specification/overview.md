# Swan Language Specification v0.1

> **Status:** Pre-Alpha Draft (`0.1-draft`)  
> **Target Milestone:** Foundation for Swan `0.0.1` and near-term evolution  
> **Implementation Status:** No compiler or interpreter has been implemented yet.

---

## Status Labels Used in This Specification

Throughout this specification, features and rules are tagged with their current status:

- **`[Committed]`**: Preliminary design commitments established by the project brief.
- **`[Proposed]`**: Concrete, justified semantics proposed to complete the specification; open for review and revision by the project owner.
- **`[Speculative]`**: Long-term or experimental directions (e.g., concurrency, UI components, full adaptive ownership) that are **out of scope for Swan 0.0.1** and require further research before implementation.

---

## 1. Language Overview

Swan is a general-purpose, statically typed, expression-oriented systems and application programming language. Its central design ambition is:

> **Write at the level you think. Control at the level you need.**

Swan aims to combine clean, low-ceremony syntax with deterministic resource management, compile-time safety guarantees, and native execution performance.

### 1.1 Scope of v0.1

This v0.1 specification defines:

1. **Core lexical and syntactic rules** (comments, identifiers, literals, operators, newline-sensitive statement termination).
2. **The Swan 0.0.1 core subset**: primitive types (`Int`, `Float`, `Bool`, `String`, `Char`, `Unit`), `:=` / `mut` variable declarations, functions, control flow (`if`/`else`, `while`, `for`, `return`, `break`, `continue`), and basic I/O (`print`).
3. **Near-term structural and functional features** (`[Proposed]` / `[Speculative]`): `struct`, `enum`, pattern matching (`match`), collections, modules, visibility, `Result`/`Option` error handling, and the initial **Adaptive Ownership** model.

---

## 2. Core Principles

1. **Simplicity without hiding cost**: Minimal punctuation (no mandatory semicolons, `:=` declarations, expression-based returns), while keeping allocations, mutations, and control flow understandable.
2. **Explicitness where it matters**: Mutability (`mut`), fallibility (`Result`, `?`), and unsafe operations (`unsafe`) must be visible in source code.
3. **Static safety**: Type correctness, exhaustiveness, and (in later phases) memory and data-race safety are enforced at compile time.
4. **Adaptive Programming (Deterministic Inference)**: The compiler infers types, temporary borrows, and lifetimes when it can *prove* a unique, safe interpretation, and requires explicit annotations with clear diagnostics when it cannot. Optimization flags must never alter program semantics.
5. **Consistency**: The interpreter (0.0.1) and future native LLVM backend must implement the exact same language semantics.

---

## 3. Specification Index

- [Lexical Structure](lexical-structure.md) — Encoding, whitespace, newline termination, comments, identifiers, keywords, literals, string interpolation, operators.
- [Formal Grammar (EBNF)](grammar.md) — Complete preliminary EBNF grammar and ambiguity resolutions.
- [Types & Type System](types.md) — Primitive types, numeric rules, type inference, `struct`, `enum`, collections, generics.
- [Expressions](expressions.md) — Precedence, operators, blocks, `if`/`match` expressions, closures, pipelines.
- [Statements & Control Flow](statements.md) — Variable bindings (`:=`, `mut`), assignments, loops, `return`/`break`/`continue`.
- [Functions](functions.md) — Declarations, implicit returns, entry point (`main`), built-in `print`, overloading policy.
- [Modules & Visibility](modules.md) — File/module mapping, `pub`, `import` (proposed).
- [Error Handling](error-handling.md) — `Option<T>`, `Result<T, E>`, `?` propagation, panics.
- [Ownership & Memory Model](ownership.md) — Adaptive ownership, move semantics, borrowing, lifetimes, `Drop`, `unsafe`.
- [Concurrency (Speculative)](concurrency.md) — Long-term concurrency and async direction.
