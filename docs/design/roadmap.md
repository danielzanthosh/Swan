# Swan Development Roadmap

> **Current Version:** `0.1.0` (Pre-Alpha)  
> **Execution Engine:** Tree-walking interpreter (`swan run`) and native C11 executable compilation (`swan build` / `swanc`). Direct LLVM IR lowering is planned for Phase 6.2.

---

## Status Taxonomy

- **`[Implemented]`**: Implemented in `src/` and verified by automated tests.
- **`[Partially Implemented]`**: Core foundation exists, with remaining work noted explicitly.
- **`[Specified]`**: Defined in `docs/specification/`, not yet implemented.
- **`[Proposed]`**: Design direction under evaluation.
- **`[Speculative]`**: Long-term research area; no implementation commitment yet.

---

## 1. Completed Milestones

### Phase 0: Language Research & Specification (`[Implemented]`)
- Core specification v0.1 (`docs/specification/`), EBNF grammar, compiler/interpreter architecture, and ADRs (`ADR-001` through `ADR-009`).

### Phase 1–3: Swan `0.0.1` Vertical Slice (`[Implemented]`)
- Lexer (UTF-8, nestable `/* ... */`, `\(...)` string interpolation, newline elision).
- Recursive-descent + operator-precedence parser (`NodeId`, `Span`, error recovery).
- Two-pass name resolution (`ResolutionMap`, mutual recursion, shadowing rules, loop-context checks).
- Static type checker (`Int`, `Float`, `Bool`, `Char`, `String`, `Unit`, `Never`, strict numeric rules).
- Tree-walking interpreter with checked integer arithmetic, division-by-zero traps, and recursion depth guard.

### Phase 4: Core Data Types, Functions & Modules (`[Implemented]`)
- `struct`, `impl` methods (`self`), `enum` with associated values, `match` with exhaustiveness checking.
- Arrays (`[T]`, indexing, `.len()`, `.push()`), tuples (`(T1, T2)`), ranges (`..`, `..=`), `for ... in`, and `loop`.
- First-class functions, closures (`=>`), and data-first pipelines (`|>`).
- Generic functions/structs/enums, prelude `Option<T>` / `Result<T, E>`, and `?` error propagation.
- Multi-file `import` and `pub` visibility enforcement.

---

## 2. Current Development Milestone (`0.1.x` Correctness & Tooling)

- **MIR Lowering (`src/mir.rs`)** (`[Implemented]`): Explicit CFG basic blocks with `Goto` / `Branch` / `Return` terminators for `while`, `loop`, `for`, `if`/`else`, `break`, and `continue`.
- **Ownership & Borrow Analysis (`src/ownership.rs`)** (`[Partially Implemented]`):
  - `[Implemented]`: Worklist-based fixed-point dataflow analysis detecting use-after-move (`E0382`), borrow-by-default vs. `mut` (exclusive mutable borrow with `E0502` call-site aliasing checks) vs. `own` parameter ownership transfer, illegal moves out of borrowed parameters (`E0383`), and deterministic MIR `Drop` insertion at scope exits.
  - `[Not Yet Implemented]`: First-class reference types (`&T` / `&mut T`) with cross-statement lifetime inference across return values.
- **Developer Tooling** (`[Implemented]`):
  - `swan new`, `swan run`, `swan check`, `swan test`, `swan fmt` (AST-based), `swan lsp` (zero-dependency stdio LSP), plus VS Code and Zed extensions.

---

## 3. Upcoming Milestones

- **Phase 5 (`0.2.0`) — First-Class References & Borrow Checker**:
  - `[Implemented]` (`src/typecheck.rs`, `src/mir.rs`, `src/ownership.rs`, `src/interp.rs`, `src/codegen.rs`): First-class `&T` / `&mut T` reference types, `&x` / `&mut x` / `*r` dereferencing (with auto-deref field access), NLL-style liveness-based cross-statement aliasing-XOR-mutability (`E0502`, `E0505`, `E0506`), and dangling-local-reference rejection (`E0515`).
  - `[Implemented]` (`src/ast.rs`, `src/parser.rs`, `src/resolve.rs`, `src/interp.rs`, `src/codegen.rs`): User-defined `Drop` trait (`impl Drop for Type { drop(mut self) { ... } }`) executed deterministically at scope exit in reverse declaration order.
- **Phase 6 (`0.3.0`) — Native Compilation & LLVM IR**:
  - `[Implemented]` (`src/codegen.rs`): Native C11 code generation compiled via system `gcc`/`clang`/`cc` into standalone executables (`swan build`, `swanc`), with `-g` debug info in debug builds, generic function/struct/enum monomorphization, closures with captured environments, first-class function values, indirect calls, and semantic-equivalence tests against the interpreter.
  - `[Implemented]` (`src/llvm.rs`, `swanc --emit llvm-ir`): Textual LLVM IR emitter lowering functions, control flow, arithmetic, variables, and `print` calls to target-independent LLVM IR.

---

## 4. Long-Term Goals

- **Phase 7 (`0.4.0+`) — Ecosystem & Standard Library**:
  - `[Implemented]` (`src/stdlib.rs`): Built-in `std.math`, `std.strings`, `std.io`, `std.fs`, `std.env`, `std.time`, `std.sync`, `std.collections`, `std.process`, and `std.net` supported in both interpreter and native C11 codegen.
  - `[Implemented]` (`src/parser.rs`, `src/typecheck.rs`): `trait` declarations, `impl Trait for Type` completeness checking, generic trait bounds (`<T: Trait>`), generic `impl Box<T>` methods, and generic struct literal type inference.
  - `[Implemented]` (`src/project.rs`, `src/main.rs`): Package manifest `[dependencies]`, `swan add`, `swan remove`, and `swan.lock` generation.
  - `[Proposed]`: Central package registry publishing and HTTP server/client wrappers.

---

## 5. Deferred or Speculative Features

- **Phase 8 — Concurrency & UI**:
  - `[Implemented]` (`src/stdlib.rs`, `src/interp.rs`, `src/codegen.rs`): OS-thread task concurrency via `std.sync.spawn` / `std.sync.join` (`CreateThread` on Windows, `pthread_create` on POSIX).
  - `[Speculative]`: `async`/`await`, WebAssembly target, and declarative UI components.
