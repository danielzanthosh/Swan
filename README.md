# Swan

**Write at the level you think. Control at the level you need.**

Swan is a statically typed programming language with a tree-walking interpreter and a native compiler. It ships with a project tool (`swan`), a native compiler (`swanc`), a standard library, an LSP, and editor extensions.

Version: `0.1.3` (pre-alpha).

## Features

- Types: `Int`, `Float`, `Bool`, `Char`, `String`, `Unit`, tuples, arrays, maps, sets.
- Bindings: `:=` immutable, `mut` mutable, `_ :=` discard, tuple destructuring.
- Functions, closures (`x => x + 1`), generics, traits, enums with associated values, structs with methods.
- Control flow: `if`/`else`, `if let`, `while`, `loop`, `for ... in`, `match` with exhaustiveness checking.
- Ownership and borrowing: `own`, `&T`, `&mut T`, NLL-style borrow checking, deterministic `Drop`.
- Error handling: `Option<T>`, `Result<T, E>`, `?` propagation.
- Modules with `import` and `pub` visibility.
- Standard library: math, strings, io, fs, env, time, sync, mem, collections, process, net, hash, iter.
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
- `doctor [--verbose] [--json] [--project <path>]` diagnose installation and project

`swanc [options] <input>`:

- `-o <file>` output binary
- `--out-dir <dir>`
- `--emit <bin,llvm-ir,check,ast,mir,run>`
- `-O`, `--opt-level <0..3>`
- `--error-format <human|json>`

## Standard library

Import via `import std/<module>`:

- `std.math` – Mathematical operations, trigonometry, constants and random numbers. Functions: `abs`, `abs_f`, `min`, `max`, `clamp`, `pow`, `sqrt`, `floor`, `ceil`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `log`, `log2`, `log10`, `exp`, `pi`, `e`, `rand_int`, `rand_float`.
- `std.strings` – String manipulation, searching, splitting and joining. Functions: `trim`, `to_upper`, `to_lower`, `contains`, `starts_with`, `ends_with`, `replace`, `split`, `join`, `len`, `is_empty`, `chars`.
- `std.io` – Terminal input and output. Functions: `print`, `write`, `eprint`, `stderr`, `flush`, `read_line`, `read_int`, `read_float`, `input`, `input_int`, `input_float`.
- `std.fs` – File and directory operations. Functions: `read_file`, `write_file`, `exists`, `create_dir`, `remove_file`, `remove_dir`, `read_dir`, `copy`, `rename`, `metadata`.
- `std.env` – Environment variables, command-line arguments and directories. Functions: `args`, `var`, `var_os`, `set_var`, `remove_var`, `current_dir`, `set_current_dir`, `temp_dir`, `home_dir`.
- `std.time` – Timestamps, durations and sleeping. Functions: `now_ms`, `now_secs`, `sleep_ms`, `duration_since`.
- `std.sync` – Threads, channels, mutexes, read-write locks and atomics. Functions: `spawn`, `join`, `chan_new`, `chan_send`, `chan_recv`, `chan_try_recv`, `mutex_new`, `mutex_lock_get`, `mutex_set_unlock`, `rwlock_new`, `rwlock_read_get`, `rwlock_write_set`, `atomic_new`, `atomic_get`, `atomic_set`, `atomic_add`.
- `std.mem` – Memory management primitives, boxes, reference counting and cells. Functions: `box_new`, `box_get`, `box_set`, `box_free`, `rc_new`, `rc_clone`, `rc_get`, `rc_count`, `rc_drop`, `cell_new`, `cell_get`, `cell_set`.
- `std.collections` – Maps and sets. Functions: `map_new`, `map_set`, `map_get`, `map_has`, `map_remove`, `map_len`, `map_keys`, `set_new`, `set_insert`, `set_has`, `set_remove`, `set_len`, `set_values`.
- `std.process` – Process execution, process IDs and termination. Functions: `exec`, `exit`, `id`, `parent_id`, `args`.
- `std.net` – TCP and UDP networking. Functions: `tcp_connect`, `tcp_write`, `tcp_read`, `tcp_close`, `tcp_listen`, `tcp_accept`, `udp_bind`, `udp_send`, `udp_recv`, `udp_close`.
- `std.hash` – Hashing strings and numeric values. Functions: `hash_string`, `hash_int`, `hash_float`, `fnv1a_64`.
- `std.iter` – Iteration utilities, ranges, repeat, zip and chain. Functions: `range`, `repeat`, `zip`, `chain`.

Example:

```swan
import std/math
import std/strings as str

fn main() {
    print(str.to_upper("swan"))
    result := math.sqrt(16.0)
    print("\(result)")
}
```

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
