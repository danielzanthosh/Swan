# Swan Development Roadmap & `0.0.1` Implementation Plan

> **Current Version:** Swan `0.1.0`  
> **Completed:** Phase 0 (Spec & Architecture), Phase 1–3 (`0.0.1` Core), Phase 4 (`struct`/`impl`/`enum`/`match`, collections, closures, pipelines, generics, `Option`/`Result` + `?`, multi-file `import`/`pub`), Initial Phase 5 (MIR lowering + use-after-move checker), and Initial Phase 7 (`swan fmt`, `swan lsp`, VS Code & Zed extensions).  
> **Next Milestone:** Phase 5 Borrow Checker (exclusivity/lifetimes) & Phase 6 LLVM Native Codegen.

---

## 1. Swan `0.0.1` Goal

Deliver a small, rock-solid, end-to-end working compiler frontend and tree-walking interpreter supporting `swan run <file>` and `swan check <file>`, capable of executing the target program:

```swan
factorial(n: Int) -> Int {
    if n <= 1 {
        return 1
    }

    n * factorial(n - 1)
}

main() {
    result := factorial(5)
    print(result)
}
```
Expected output: `120`.

---

## 2. Swan `0.0.1` Task Breakdown (Vertical Slice)

Each task produces a tested, self-contained module before moving to the next.

### Task 1: Workspace & Core Infrastructure
- Initialize Cargo workspace (`Cargo.toml`) with `compiler/` crates/modules and `tools/swan-cli` (or single `swan` binary crate with clean internal modules for `0.0.1` simplicity—recommended until crate boundaries stabilize).
- Implement `SourceMap`, `FileId`, `Span`, `StringInterner`, and `Diagnostic` renderer (terminal output with file, line:col, source snippet, and caret underline).
- **Tests**: Unit tests for `Span` line/column mapping and diagnostic formatting.

### Task 2: Lexer (`compiler/lexer`)
- Implement UTF-8 scanner, keyword lookup, integer/float/bool/char/string literals, nestable `/* ... */` comments, and `\(...)` string interpolation tokenization.
- Implement newline elision rules (`TokenKind::Newline`).
- **Tests**: Positive token-stream tests, string interpolation nesting tests, invalid token/unterminated string negative tests.

### Task 3: AST & Parser (`compiler/ast`, `compiler/parser`)
- Define `Program`, `Item::Function`, `Stmt`, `Expr`, `TypeExpr`, each with `NodeId` and `Span`.
- Implement Recursive Descent + Pratt Expression Parser matching `docs/specification/grammar.md` (for `0.0.1` subset).
- Implement error recovery so multiple syntax errors are reported cleanly.
- **Tests**: AST snapshot/structural tests for functions, `:=` / `mut`, `if`/`else`, `while`, `return`/`break`/`continue`, operator precedence, and invalid syntax tests.

### Task 4: Name Resolution (`compiler/name_resolution`)
- Pass 1: Collect top-level function `DefId`s and built-in `print`.
- Pass 2: Resolve local variables, `mut` flags, inner-block shadowing, same-scope redeclaration errors, and loop-context validation for `break`/`continue`.
- **Tests**: Undefined variable, duplicate same-scope `:=`, `break` outside loop, mutual recursion resolution.

### Task 5: Static Type Checker (`compiler/typecheck`)
- Implement `TypeTable`, `TypeId`, and local type checking/inference for `Int`, `Float`, `Bool`, `String`, `Char`, `Unit`.
- Enforce: no implicit `Int`/`Float` mixing, `Bool`-only conditions, `mut` required for assignment, explicit return/tail-expression type matching, and all-paths-return checking.
- **Tests**: Type mismatch errors, immutable assignment errors, missing return path errors, valid `factorial` type check.

### Task 6: Tree-Walking Interpreter (`compiler/interpreter`)
- Implement `Value`, `Frame` call stack, `Flow` unwinding (`Return`, `Break`, `Continue`), checked arithmetic/division-by-zero traps, recursion depth guard, and built-in `print`.
- **Tests**: End-to-end execution tests for `factorial(5)`, Fibonacci, loops, string interpolation, short-circuit `&&`/`||`, and runtime error tests (divide by zero).

### Task 7: CLI (`swan run` & `swan check`) & Examples
- Build CLI entrypoint:
  - `swan check <file.swan>`: runs Lexer -> Parser -> Name Resolution -> Type Checker.
  - `swan run <file.swan>`: runs `check`, then executes `main()` via the Interpreter.
- Add `examples/factorial.swan` and `examples/hello.swan`, plus automated integration tests invoking the CLI.

---

## 3. Post-`0.0.1` Milestones (High-Level)

- **Phase 4 (`0.1.x`)**: `struct`, `enum`, `match` (with exhaustiveness), arrays/tuples, closures, `Result`/`Option` + `?`, modules & `pub`.
- **Phase 5 (`0.2.x`)**: MIR lowering + Adaptive Ownership & Borrow Checker + deterministic `Drop`.
- **Phase 6 (`0.3.x`)**: LLVM IR lowering, native object generation, linking, and semantic-equivalence test suite.
- **Phase 7–8**: `swan fmt`, `swan test`, LSP, standard library expansion, concurrency.
