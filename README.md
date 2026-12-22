# Swan

**Write at the level you think. Control at the level you need.**

Swan is a statically typed programming language with a tree-walking interpreter and a native compiler. It ships with a project tool (`swan`), a native compiler (`swanc`), a standard library, an LSP, and editor extensions.

Version: `0.1.2` (pre-alpha).

## Features

- Types: `Int`, `Float`, `Bool`, `Char`, `String`, `Unit`, tuples, arrays, maps, sets.
- Bindings: `:=` immutable, `mut` mutable, `_ :=` discard, tuple destructuring.
- Functions, closures (`x => x + 1`), generics, traits, enums with associated values, structs with methods.
- Control flow: `if`/`else`, `if let`, `while`, `loop`, `for ... in`, `match` with exhaustiveness checking.
- Ownership and borrowing: `own`, `&T`, `&mut T`, NLL-style borrow checking, deterministic `Drop`.
- Error handling: `Option<T>`, `Result<T, E>`, `?` propagation.
- Modules with `import` and `pub` visibility.
- Standard library: math, strings, io, fs, env, time, collections, sync, process, net, mem.
- Concurrency: OS threads, channels, mutexes (interpreter and native).
- Async/await and `async { ... }` blocks.
- Tooling: `swan new/init/build/check/run/test/fmt/doc/clean/add/remove/lsp`, `swanc`.
- Editor support: VS Code and Zed extensions.

## Installation

Install via the `swanup` bootstrap installer:

```bash
curl -fsSL https://raw.githubusercontent.com/danielzanthosh/Swan/main/tools/installer/install.sh | sh
```

Verify:

```bash
swan --version
swanc --version
```

## Quick start

```bash
swan new my_app
cd my_app
swan run
swan test
swan check
swan fmt
```

Run a single file:

```bash
swan run examples/hello.swan
```

## Example

```swan
fn main() {
    mut total := 0
    for i in 1..=5 {
        total += i
    }
    print("sum = \(total)")
}
```

## CLI reference

`swan`:

- `new <name>` create project
- `init` initialize project
- `build` compile/validate project
- `check` analyze without executing
- `run [file]` run file or project
- `test [filter]` run tests
- `fmt [--check]` format sources
- `doc` generate API docs
- `clean` remove build/
- `add <pkg>` add dependency
- `remove <pkg>` remove dependency
- `lsp` start language server

`swanc [options] <input>`:

- `-o <file>` output binary
- `--out-dir <dir>`
- `--emit <bin,llvm-ir,check,ast,mir,run>`
- `-O`, `--opt-level <0..3>`
- `--error-format <human|json>`

## Standard library

Import via `import std.*`: `std.math`, `std.strings`, `std.io`, `std.fs`, `std.env`, `std.time`, `std.mem`, `std.sync`, `std.collections`, `std.process`, `std.net`.

## Editor support

- VS Code: `editors/vscode/`
- Zed: `editors/zed/`

## Documentation

- The Book: `docs/book/index.html`
- Specification: `docs/specification/`
- Architecture: `docs/architecture/`

## Status and limitations

Pre-alpha. APIs and language details may change. Native compilation emits C11 compiled via a system C compiler. Not production-ready.

## Contributing

See repository issues and pull requests. Run tests with `cargo test`.

## License

Dual-licensed under MIT and Apache-2.0. See `LICENSE-MIT` and `LICENSE-APACHE`.
