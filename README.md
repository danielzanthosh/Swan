# Swan Programming Language

> **Write at the level you think. Control at the level you need.**

**Version:** `0.1.0` (Pre-Alpha)  
**Execution Model:** Supports both a **tree-walking interpreter** (`swan run`) and **native executable compilation** (`swan build` / `swanc`, emitting C11 compiled via system `gcc`/`clang`/`cc` to standalone `.exe`/ELF binaries with `-g` debug info in debug builds and `-O2` in release builds), plus textual LLVM IR emission (`swanc --emit llvm-ir`).

---

## Implemented Features (`0.1.0`)

- **Types & Bindings**: `Int` (`i64`), `Float` (`f64`), `Bool`, `Char`, `String` (with `\(...)` interpolation), `Unit`, `:=` immutable bindings, `mut` mutable bindings, local type inference, explicit `as` casts, `.to_float()` / `.to_int()` / `.to_string()`, and `.parse_int()` / `.parse_float()`.
- **Control Flow**: `if`/`else` expressions, `while`, `loop`, `for ... in` (over ranges `..` / `..=` and arrays), `return`, `break`, `continue`.
- **Data Modeling, Traits & Pattern Matching**: `struct`, generic `impl Box<T>` methods, `trait` & `impl Trait for Type` (including deterministic `Drop` hooks), generic trait bounds (`<T: Trait>`), `enum` with associated values, and `match` expressions with compile-time exhaustiveness checking.
- **Collections & Functional**: Arrays (`[T]`, indexing, `.len()`, `.push()`), tuples (`(T1, T2)`, `.0`), closures (`x => x + 1`), and data-first pipelines (`|>`).
- **Generics & Error Handling**: Generic functions/structs/enums, prelude `Option<T>` (`Some`, `None`) and `Result<T, E>` (`Ok`, `Err`), and `?` error propagation.
- **Modules & Ownership**: Multi-file `import` with `pub` visibility enforcement, CFG MIR lowering, borrow-by-default parameters with `mut` exclusive borrows (`E0502`) and explicit `own` ownership transfer, first-class `&T` / `&mut T` references with NLL-style cross-statement borrow checking (`E0502`, `E0505`, `E0506`, `E0515`), fixed-point use-after-move (`E0382`) / borrowed-move (`E0383`) checking, and deterministic MIR `Drop` insertion.
- **Standard Library (`import std.*`)**: Built-in `std.math`, `std.strings`, `std.io`, `std.fs` (`read_file`, `write_file`, `exists`, `create_dir`, `remove_file`), `std.env` (`args`, `var`, `current_dir`), `std.time`, `std.sync`, `std.collections` (`map_*`), `std.process` (`exec`), and `std.net` (`tcp_connect`, `tcp_write`, `tcp_read`, `tcp_close`) working identically in both the interpreter and native binaries.
- **Tooling**: `swan new`, `swan init`, `swan build`, `swan run`, `swan check`, `swan test`, `swan fmt`, `swan doc`, `swan clean`, `swan add`, `swan remove`, `swan lsp`, `swanc`, plus [VS Code](editors/vscode/README.md) and [Zed](editors/zed/README.md) extensions.

---

## Quick Start (Swan CLI)

```bash
# Create a pure Swan project (swan.toml + src/main.swan + tests/basic_test.swan)
swan new my_app
cd my_app

# Run, test, check, and format your Swan project
swan run
swan test
swan check
swan fmt

# Or run a single file directly
swan run examples/factorial.swan
```

### Building the Swan Compiler from Source

*(Swan's compiler is implemented in Rust; Swan projects themselves contain zero Rust files.)*

```bash
cargo test
cargo build --release
cargo install --path .
```

---

## Documentation

- **[The Swan Programming Language (HTML Book)](docs/book/index.html)** — Classic mdBook-style interactive guide covering syntax, ownership, traits, standard library, and tooling.

### Language Specification (v0.1 Draft)
- [Overview](docs/specification/overview.md)
- [Lexical Structure](docs/specification/lexical-structure.md)
- [Formal Grammar (EBNF)](docs/specification/grammar.md)
- [Types & Type System](docs/specification/types.md)
- [Expressions](docs/specification/expressions.md)
- [Statements & Control Flow](docs/specification/statements.md)
- [Functions](docs/specification/functions.md)
- [Modules & Visibility](docs/specification/modules.md)
- [Error Handling](docs/specification/error-handling.md)
- [Ownership & Memory Model](docs/specification/ownership.md)
- [Concurrency (Speculative)](docs/specification/concurrency.md)

### Design & Architecture
- [Technical Decision Log (ADRs)](docs/design/design-decisions.md)
- [Roadmap](docs/design/roadmap.md)
- [Compiler Pipeline](docs/architecture/compiler.md)
- [Intermediate Representations (HIR & MIR)](docs/architecture/intermediate-representations.md)
- [Interpreter Architecture](docs/architecture/interpreter.md)
- [Native Code Generation (LLVM)](docs/architecture/code-generation.md)
