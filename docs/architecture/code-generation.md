# Native Code Generation (LLVM)

> **Status:** `[Implemented, limited subset]` (Phase 6 core shipped)
> The LLVM backend is implemented in `src/llvm.rs` and is available via
> `swanc --emit llvm-ir`. It intentionally supports a limited subset of the
> language; anything outside that subset is rejected with a clear diagnostic
> rather than emitting invalid or misleading IR. The C11 backend
> (`src/codegen.rs`) remains the complete, default native code generator and
> is unaffected by the LLVM backend's limitations.

## 1. Strategy

Swan lowers a checked, ownership-validated program directly to textual LLVM IR
(via `src/llvm.rs`, no `inkwell` dependency). The IR is target-independent and
can be assembled/compiled with the system LLVM toolchain (`llvm-as`/`opt`/`clang`)
or inspected directly. LLVM is used for target-independent optimization and
machine-code generation (x86_64, ARM64, WebAssembly) where the target toolchain
is available.

## 2. Supported constructs

The LLVM emitter currently supports only the following:

- Plain top-level functions (no generics, no nested functions)
- Scalar literals and variables: `Int` (`i64`), `Float` (`double`), `Bool` (`i1`), `Char`, `String`, `Unit`
- Integer and floating-point arithmetic (`+`, `-`, `*`, `/`, `%`)
- Comparisons (`==`, `!=`, `<`, `<=`, `>`, `>=`) including `String` equality via `strcmp`
- Short-circuit `&&` and `||` (emitted as conditional branches)
- Compound assignment (`+=`, `-=`, `*=`, `/=`) on `Int` and `Float`
- `if`/`else` (as statement and expression), `while`, `loop`, `break`, `continue`
- Variable assignment and shadowing
- `print(...)` of scalar, `String`, `Char`, and `Unit` values
- Calls to user-defined functions

## 3. Unsupported constructs (rejected with a clear diagnostic)

The following are intentionally unsupported by the LLVM backend and produce a
focused error from `swanc --emit llvm-ir` rather than invalid IR:

- Generics, traits, impl blocks, imports
- Structs, enums, struct/enum literals
- Array, map, set, tuple, and range literals and values
- String interpolation (`\(...)`)
- References/dereference (`&`, `&mut`, `*`)
- Closures, pipelines, the `?` operator, casts
- `for` loops, `match` expressions
- Nested functions
- Printing of composite values (arrays, tuples, maps, sets, ranges, structs, enums)

## 4. Semantic Equivalence Requirement

Where a construct IS supported by the LLVM backend, it MUST implement the exact
same semantics as the interpreter and the C11 backend:

- Same `Int` (`i64`) and `Float` (`f64`) widths.
- Same overflow and division-by-zero trapping behavior.
- Same deterministic `Drop` ordering (reverse declaration order at scope exit).

**Testing:** Run the semantic test suite against the interpreter, the C11
backend, and (for supported constructs only) the LLVM backend to guarantee zero
divergence. The C11 backend is the reference implementation for native
execution; LLVM is an additional, optional emitter.
