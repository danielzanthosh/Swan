# Swan Development Roadmap

> **Current Version:** `0.1.1` (Pre-Alpha)  
> **Target:** `1.0` — production-grade, Rust-competitive systems language  
> **Execution Model:** Tree-walking interpreter (`swan run`) + native C11/LLVM executable compilation (`swan build`/`swanc`) + textual LLVM IR emission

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

- **MIR Lowering (`src/mir.rs`)** (`[Implemented]`): Explicit CFG basic blocks with `Goto` / `Branch` / `Return` terminators.
- **Ownership & Borrow Analysis (`src/ownership.rs`)** (`[Partially Implemented]`):
  - `[Implemented]`: Worklist-based fixed-point dataflow analysis detecting use-after-move (`E0382`), borrow-by-default vs. `mut` (exclusive mutable borrow with `E0502` call-site aliasing checks) vs. `own` parameter ownership transfer, illegal moves out of borrowed parameters (`E0383`), and deterministic MIR `Drop` insertion at scope exits.
  - `[Not Yet Implemented]`: First-class reference types (`&T` / `&mut T`) with cross-statement lifetime inference across return values.
- **Developer Tooling** (`[Implemented]`):
  - `swan new`, `swan run`, `swan check`, `swan test`, `swan fmt` (AST-based), `swan lsp` (zero-dependency stdio LSP), plus VS Code and Zed extensions.

---

## 3. Upcoming Milestones (Path to Rust Competitiveness)

### Phase 5 (`0.2.0`) — First-Class References & Borrow Checker Completion
- `[Implemented]`: First-class `&T` / `&mut T` reference types, `&x` / `&mut x` / `*r` dereferencing (with auto-deref field access), NLL-style liveness-based cross-statement aliasing-XOR-mutability (`E0502`, `E0505`, `E0506`), and dangling-local-reference rejection (`E0515`).
- `[Implemented]`: User-defined `Drop` trait (`impl Drop for Type { drop(mut self) { ... } }`) executed deterministically at scope exit in reverse declaration order.
- **Remaining for 0.2.0**: Lifetime elision rules, `'static` lifetime, reference return position in impl methods, borrow checker for closures capturing by reference.

### Phase 6 (`0.3.0`) — Native Compilation & Performance
- `[Implemented]` (`src/codegen.rs`): Native C11 code generation compiled via system `gcc`/`clang`/`cc` into standalone executables (`swan build`, `swanc`), with `-g` debug info in debug builds, generic function/struct/enum monomorphization, closures with captured environments, first-class function values, indirect calls, and semantic-equivalence tests against the interpreter.
- `[Implemented]` (`src/llvm.rs`, `swanc --emit llvm-ir`): Textual LLVM IR emitter lowering functions, control flow, arithmetic, variables, and `print` calls to target-independent LLVM IR.
- **For 0.3.0**: LLVM as primary native backend (inkwell/llvm-sys), inlining, dead-code elimination, loop optimizations, release-mode bounds-check elision, `--release` performance parity with Rust for numeric and systems workloads.

### Phase 7 (`0.4.0`) — Ecosystem & Standard Library Maturity
- `[Implemented]` (`src/stdlib.rs`): Built-in `std.math`, `std.strings`, `std.io`, `std.fs`, `std.env`, `std.time`, `std.sync`, `std.collections`, `std.process`, and `std.net` supported in both interpreter and native C11 codegen.
- `[Implemented]`: `trait` declarations, `impl Trait for Type` completeness checking, generic trait bounds (`<T: Trait>`), generic `impl Box<T>` methods, and generic struct literal type inference.
- `[Implemented]`: Package manifest `[dependencies]`, `swan add`, `swan remove`, and `swan.lock` generation.
- **For 0.4.0**: Central package registry (crates.io equivalent), `swan publish` / `swan search`, semver-compatible dependency resolution, expanded stdlib (`std.hash`, `std.iter`, `std.thread`, `std.cell`, `std.atomic`, `std.io::BufReader/BufWriter`, `std.net::UdpSocket`, `std.net::HttpClient`), cross-platform stdlib with `cfg`-style conditional compilation.

### Phase 8 (`0.5.0`) — Async/Await & Concurrency
- `[Implemented]` (`src/stdlib.rs`, `src/interp.rs`, `src/codegen.rs`): OS-thread task concurrency via `std.sync.spawn` / `std.sync.join` (`CreateThread` on Windows, `pthread_create` on POSIX).
- **For 0.5.0**: `async { ... }` / `await` syntax, async fn, executor runtime, `Future<T>` type, `select!` macro, channels with async send/recv, mutex/rwlock for async, TCP/UDP async I/O, `JoinHandle<T>`, `spawn_blocking`.

### Phase 9 (`0.6.0`) — WebAssembly Target
- `[Speculative]`: `async`/`await`, WebAssembly target, and declarative UI components.
- **For 0.6.0**: WASM32/WASM64 target (`swan build --target wasm32-unknown-unknown`), WASI support, JS interop bindings, wasm-pack-like tooling.

### Phase 10 (`1.0`) — Production Release
- Language spec v1.0 (frozen syntax and semantics, no breaking changes without 2.0).
- Stability guarantee: code compiled with 1.x works with 1.y.
- Full stdlib stability, semver for the compiler and stdlib.
- Comprehensive test suite, fuzzing, property-based testing.
- RFC process, contributing guide, governance model.
- Performance: within 1.5x of Rust on standard benchmark suites (numeric, collections, networking).

---

## 4. Deferred or Speculative Features

- **Phase 11+ — Declarative UI components, GUI toolkit, IDE debugger integration, profiler, code coverage, fuzzing harness.**
- **Macro system** (declarative `macro_rules!`-style, procedural macros deferred).
- **Const generics**, **specialization**, **negative trait bounds**, **HKT**.

---

## 5. How Swan Competes with Rust

| Dimension | Swan Advantage |
|-----------|---------------|
| **Ceremony** | No mandatory semicolons, `:=` bindings, borrow-by-default (zero `&` sigils for read-only), expression-based returns |
| **Ownership ergonomics** | Borrow-by-default + explicit `own` — read-only calls consume nothing, ownership transfer is explicit in signatures |
| **Adaptive Programming** | Deterministic static inference (types, borrows, lifetimes, exhaustiveness) — never heuristic or AI-driven; optimization flags never alter semantics |
| **Predictable types** | `Int = i64`, `Float = f64`, no implicit numeric coercions, `Bool` is the only valid condition type |
| **Interpreter + native** | `swan run` for instant iteration; `swan build` for native executables; semantic-equivalence tests between both engines |
| **Zero Rust in projects** | Compiler implemented in Rust, but Swan projects contain zero Rust files |
| **Safety** | Compile-time memory safety (no use-after-free, no data races, no dangling refs), deterministic `Drop`, no mandatory GC |
| **Native performance** | C11/LLVM codegen, monomorphization, inlining, release optimizations |

---

## 6. Stability Audit Notes (2026-12-24)

### Baseline
- Build: `cargo build` succeeds.
- Tests: `cargo test` passes (75 tests); `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` clean.
- `swanup` tests pass (2 tests).

### Fixes made
- Parser and AST: added bounded nesting depth (limit 128) for recursive syntax (blocks, parentheses, conditionals, unary operators, types) and iterative AST depth checking for left-associative chains. Deeply nested or excessively chained expressions now report `E0105` instead of aborting with a stack overflow.
- Driver: `check`, `run`, and `swan test` now stop after a depth error instead of cascading into type checking.

### Tests run
- `cargo test` (75 passed).
- `cargo fmt --check` (clean).
- `cargo clippy --all-targets -- -D warnings` (clean).
- Manual probes: deeply nested parentheses/blocks/conditionals and long binary/call chains now fail gracefully with `E0105`; valid examples still pass.

### Known limitations
- Negative minimum integer literal (`-9223372036854775808`) is still rejected; use `-9223372036854775807 - 1` with care (runtime overflow trap).
- Deeply nested constructs beyond 128 levels are rejected by design.
- LLVM IR backend covers a subset of the language.

### Recommended next steps
- Add regression tests for depth limits in the integration suite.
- Investigate parser/interpreter recursion limits for deeply nested but valid constructs.
- Expand swanup integration tests and installer verification.
