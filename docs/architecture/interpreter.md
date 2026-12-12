# Interpreter Architecture (`0.0.1`)

> **Status:** `[Proposed]` (Target for Swan `0.0.1`)

---

## 1. Design Choice: Tree-Walking Interpreter over Typed AST

For `0.0.1`, we choose a **typed tree-walking interpreter** rather than a custom bytecode VM.
- **Why**: A tree-walker maps 1:1 to AST nodes, is trivial to debug, requires zero bytecode compiler/disassembler overhead, and lets us validate Swan's semantics, scoping, and diagnostics rapidly.
- **Trade-off**: Slower than a bytecode VM or native code on tight loops, which is acceptable for `0.0.1` because LLVM native compilation (and optionally MIR/bytecode later) is the performance path.

---

## 2. Runtime Value Representation

```rust
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Int(i64),
    Float(f64),
    Bool(bool),
    Char(char),
    String(String),
    Unit,
}
```

## 3. Execution Environment & Control Flow

- **Call Stack**: Each function call pushes a new `Frame` (`locals: Vec<Value>` or `HashMap<DefId, Value>`). Using `DefId`-keyed locals (or slot indices assigned during Name Resolution) makes variable lookup fast and immune to name collisions.
- **Control Flow Signals**:
  ```rust
  enum Flow {
      Value(Value),
      Return(Value),
      Break(Option<Value>),
      Continue,
  }
  ```
  `Return`, `Break`, and `Continue` unwind cleanly through nested blocks/expressions until caught by the enclosing function or loop.
- **Safety Checks**:
  - Division/modulo by zero -> clean runtime error with `Span`.
  - Checked integer overflow -> runtime error with `Span` (matching future debug-mode native semantics).
  - Stack overflow guard (e.g., max recursion depth) -> clean runtime error instead of crashing the host Rust process.
