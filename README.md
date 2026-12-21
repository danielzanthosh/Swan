# Swan Programming Language

> **Write at the level you think. Control at the level you need.**

**Version:** `0.1.1` (Pre-Alpha)  
**Execution Model:** Supports both a **tree-walking interpreter** (`swan run`) and **native executable compilation** (`swan build` / `swanc`, emitting C11 compiled via system `gcc`/`clang`/`cc` to standalone `.exe`/ELF binaries with `-g` debug info in debug builds and `-O2` in release builds), plus textual LLVM IR emission (`swanc --emit llvm-ir`).

---

## Implemented Features (`0.1.1`)

- **Types & Bindings**: `Int` (`i64`), `Float` (`f64`), `Bool`, `Char`, `String` (with `\(...)` interpolation and `+` concatenation), `Unit`, `:=` immutable bindings, `mut` mutable bindings, `_ :=` wildcard discards, tuple destructuring `(a, b) := ...`, local type inference (including `mut xs: [T] := []`), explicit `as` casts, `.to_float()` / `.to_int()` / `.to_string()`, and `.parse_int()` / `.parse_float()`.
- **Control Flow**: `if`/`else` expressions, `if let`, `while`, `loop`, `for ... in` (over ranges `..` / `..=`, arrays, and sets), `return`, `break`, `continue`, `unsafe { ... }`, `async { ... }` / `await`.
- **Data Modeling, Traits & Pattern Matching**: `struct`, generic `impl Box<T>` methods, `trait` & `impl Trait for Type` (including deterministic `Drop` hooks), generic trait bounds (`<T: Trait>`), `enum` with associated values, and `match` expressions with compile-time exhaustiveness checking.
- **Collections & Functional**: Arrays (`[T]`, `.len()`, `.push()`, `.pop()`, `.map()`, `.filter()`, `.reduce()`, `.any()`, `.all()`), generic `Map<K, V>` (`{ k: v }`, `Map.new()`, `.set()`, `.get()`, `.has()`, `.remove()`, `.keys()`), generic `Set<T>` (`#{ ... }`, `Set.new()`, `Set.from()`, `.insert()`, `.has()`, `.remove()`, `.values()`), tuples (`(T1, T2)`), closures (`x => x + 1`), and data-first pipelines (`|>`).
- **Generics & Error Handling**: Generic functions/structs/enums, prelude `Option<T>` (`Some`, `None`) and `Result<T, E>` (`Ok`, `Err`), and `?` error propagation.
- **Modules & Ownership**: Multi-file `import` with `pub` visibility enforcement, CFG MIR lowering, borrow-by-default parameters with `mut` exclusive borrows (`E0502`) and explicit `own` ownership transfer, first-class `&T` / `&mut T` references with NLL-style cross-statement borrow checking (`E0502`, `E0505`, `E0506`, `E0515`), fixed-point use-after-move (`E0382`) / borrowed-move (`E0383`) checking, and deterministic MIR `Drop` insertion.
- **Standard Library (`import std.*`)**: Built-in `std.math`, `std.strings`, `std.io` (`input`, `input_int`, `input_float`, `read_line`, `read_int`, `read_float`, `write`, `eprint`), `std.fs`, `std.env`, `std.time`, `std.mem` (`box_*`, `rc_*`), `std.sync` (`spawn`, `join`, `chan_*`, `mutex_*` with real OS threads in both interpreter and native), `std.collections` (`map_*`), `std.process` (`exec`), and `std.net` (`tcp_listen`, `tcp_accept`, `tcp_connect`, `tcp_write`, `tcp_read`, `tcp_close`).
- **Tooling**: `swan new`, `swan init`, `swan build`, `swan run`, `swan check`, `swan test`, `swan fmt`, `swan doc`, `swan clean`, `swan add`, `swan remove`, `swan lsp`, `swanc`, [tools/swan-book](tools/swan-book/swan.toml) (book generator & server written in Swan), plus [VS Code](editors/vscode/README.md) and [Zed](editors/zed/README.md) extensions.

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

### Installing Swan

**Windows (PowerShell):**
```powershell
.\tools\installer\install.ps1
# Or remote one-liner:
irm https://raw.githubusercontent.com/danielzanthosh/Swan/main/tools/installer/install.ps1 | iex
```

**Linux / macOS:**
```sh
sh tools/installer/install.sh
# Or remote one-liner:
curl -fsSL https://raw.githubusercontent.com/danielzanthosh/Swan/main/tools/installer/install.sh | sh
```

**Update Swan**

Windows (PowerShell):
```powershell
irm https://raw.githubusercontent.com/danielzanthosh/Swan/main/tools/installer/update.ps1 | iex
```

Linux / macOS:
```sh
curl -fsSL https://raw.githubusercontent.com/danielzanthosh/Swan/main/tools/installer/update.sh | sh
```

**Uninstall Swan**

Windows (PowerShell):
```powershell
irm https://raw.githubusercontent.com/danielzanthosh/Swan/main/tools/installer/uninstall.ps1 | iex
```

Linux / macOS:
```sh
curl -fsSL https://raw.githubusercontent.com/danielzanthosh/Swan/main/tools/installer/uninstall.sh | sh
```

*(Swan's compiler is implemented in Rust; Swan projects themselves contain zero Rust files.)*

## Swan Toolchain Manager (`swanup`)

`swanup` is the `rustup` equivalent for Swan: it installs and manages multiple Swan toolchain versions, switches the default, and supports per-project overrides via a `swan-toolchain.toml` file. It provides `swan`/`swanc` shims that delegate to the active toolchain.

```bash
# Build and install swanup (cargo)
cargo install --path tools/swanup

# Install a Swan toolchain
swanup install 0.1.1
swanup install latest

# List, switch default, and per-project override
swanup list
swanup default 0.1.1
swanup override 0.1.1   # writes swan-toolchain.toml in the current project

# Then use `swan`/`swanc` as usual (shims delegate to the active toolchain)
swan run
swan build
```

Add `~/.swanup/bin` (or `%LOCALAPPDATA%\swanup\bin` on Windows) to your `PATH` so the `swan` and `swanc` shims are reachable.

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

---

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
