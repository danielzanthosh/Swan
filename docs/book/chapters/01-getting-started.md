# 1. Getting Started

## 1.1 Installation

Build and install `swan` and `swanc` from source using Cargo, and ensure the install bin directory is on your `PATH`:

```bash
cargo install --path .
```

On Windows, you can install directly to `%LOCALAPPDATA%\\swan`:

```bash
cargo install --path . --root "$env:LOCALAPPDATA\swan" --force
```

## 1.2 Hello, World!

Create `hello.swan` and run it with either the interpreter or compiler:

```swan
fn main() {
print("Hello, world!")
}
```

```bash
swan run hello.swan
swanc hello.swan -o hello
./hello
```

## 1.3 Hello, Swan CLI & swan.toml

For multi-file projects, use `swan new` to scaffold a pure-Swan workspace:

```bash
swan new hello_swan
cd hello_swan
swan run
swan build --release
```

`swan.toml` stores your package metadata, entry point (`src/main.swan`), and dependencies, while `swan.lock` records resolved dependency state.
