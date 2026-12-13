# Types & Type System

> **Status:** `[Committed]` (strict static typing, inference) + `[Proposed]` (widths, conversions, generics)

---

## 1. Philosophy

Swan has a **strict, nominal static type system** with local type inference.
- Every expression has a single, statically known type at compile time.
- **No implicit numeric coercions**: `Int` does not silently convert to `Float` (prevents subtle precision loss and overload ambiguity).

---

## 2. Primitive Types

### 2.1 `Int` (`[Committed]` / `[Proposed]`)
- **Semantics**: Signed integer.
- **Width (`[Proposed]`)**: `Int` is **64-bit signed (`i64`)** by default on 64-bit targets (or pointer-sized `isize`? *Proposed:* fixed `i64` for `Int` so behavior is identical across 32-bit, 64-bit, and WASM targets!).
- **Fixed-width / unsigned types (`[Proposed]` for later)**: `Int8`, `Int16`, `Int32`, `Int64`, `UInt8`, `UInt16`, `UInt32`, `UInt64`, `USize` for systems/FFI work. In Swan `0.0.1`, only `Int` (`i64`) is required.
- **Overflow**: Checked panic in debug builds (`[Proposed]`), wrapping or explicit `wrapping_add` methods for systems code.

### 2.2 `Float` (`[Committed]` / `[Proposed]`)
- **Semantics**: IEEE 754 double-precision (`f64`) floating-point number. (`Float32` available later for graphics/memory-dense arrays).

### 2.3 `Bool` (`[Committed]`)
- **Values**: `true`, `false`.
- **No truthiness**: `if 1 { ... }` is a compile-time type error. Conditions MUST be `Bool`.

### 2.4 `Char` (`[Committed]`)
- **Semantics**: A single Unicode scalar value (32-bit, equivalent to Rust `char`).

### 2.5 `String` (`[Committed]`)
- **Semantics**: Valid UTF-8 encoded string.
- **Representation (`[Proposed]`)**: Owned, heap-allocated UTF-8 buffer (like Rust `String` / Swift `String` without bridging), with a borrowed slice view `Str` (or `&String` / string slice) once ownership lands. In `0.0.1` (interpreter), `String` is an immutable or copy-on-assign UTF-8 value.

### 2.6 `Unit` (`[Committed]`)
- **Semantics**: The type with a single value `()`, representing the absence of a meaningful value (e.g., return type of `print` or `main()`).
- **Syntax**: Omitting `-> ReturnType` on a function defaults to `-> Unit`.

### 2.7 `Never` (`[Speculative]`)
- Bottom type `!` or `Never` for diverging expressions (`return`, `break`, `continue`, `panic(...)`), allowing them to type-check in any branch (e.g., `x := if ok { 1 } else { return 0 }`).

### Examples (Valid & Invalid)
```swan
a: Int := 10
b: Float := 2.5
// c := a + b        // INVALID: cannot add `Int` and `Float` without explicit conversion
c := a.to_float() + b // VALID (once conversion methods exist)
```

---

## 3. Composite & User-Defined Types

### 3.1 Structures (`struct`) (`[Committed]` / `[Proposed]`)
```swan
struct User {
    name: String
    age: Int
    active: Bool
}
```
- **Semantics**: Nominal product type with named fields.
- **Initialization (`[Proposed]`)**: Struct literal syntax `User { name: "Ada", age: 30, active: true }`. All fields must be initialized (unless default field values are added later).
- **Methods (`[Committed]`)**: Defined in `impl User { ... }` blocks, keeping data layout separate from behavior and scaling cleanly to traits.
- **Value vs Reference Semantics (`[Proposed]`)**: Structs have **value semantics** (moved or copied by value unless borrowed).

### 3.2 Enumerations (`enum`) (`[Committed]` / `[Proposed]`)
```swan
enum Status {
    Pending
    Running
    Completed
    Failed(message: String)
}
```
- **Semantics**: Nominal tagged union (Algebraic Data Type) with `PascalCase` variant names. Each variant may carry zero or more associated values (positional or named).
- **Construction**: `Status.Pending`, `Status.Failed("timeout")` or `Status.Failed(message: "timeout")`.
- **Pattern Matching**: Must be exhaustive when matched with `match`.

### 3.3 Collections (`[Proposed]`)
- **Array (`[T]` or `Array<T>`)**: Growable, contiguous, homogeneous sequence: `numbers := [1, 2, 3, 4, 5]`.
- **Tuple (`(T1, T2, ...)`)**: Fixed-length heterogeneous product: `pair := (1, "one")`, accessed via `pair.0`, `pair.1`.
- **Map (`Map<K, V>`)** & **Set (`Set<T>`)**: Standard library hash-based collections requiring `Hash` + `Eq` on keys.
- **Range (`Range<Int>`)**: `0..10` (exclusive), `0..=10` (inclusive).

### 3.4 Function Types (`[Proposed]`)
- Syntax: `(Int, Int) -> Int`, `() -> Unit`.
- Functions and closures are first-class values.

### 3.5 Generics & Traits (`[Speculative]` for 0.0.1; `[Proposed]` for Phase 4)
```swan
struct Box<T> {
    value: T
}

trait Printable {
    fn format(self) -> String
}
```
- Monomorphized at compile time for native targets (zero-cost dispatch), with optional trait objects (`dyn Trait`) if dynamic dispatch is needed later.

---

## 4. Type Inference Rules

- **Local variables**: `x := 42` infers `x: Int`. `y := []` without usage or annotation is an ambiguity error (`cannot infer element type of empty array`).
- **Function signatures (`[Proposed]`)**: Parameter types MUST be explicitly annotated. Return type may be omitted only when returning `Unit`; non-`Unit` functions require `-> ReturnType` for clear API boundaries and fast, local type checking.

---

## 5. Compiler Responsibilities
- Intern types into a canonical `Type` table (`TypeId`).
- Perform Hindley-Milner-style local unification within function bodies while keeping function boundaries explicit.
- Emit actionable type mismatch diagnostics showing expected vs. actual types and source spans.

## 6. Unresolved Design Questions
1. **Method syntax**: `impl User { ... }` (Rust-style, keeps data layout separate from behavior and scales cleanly to traits) vs methods inside `struct User { ... }` (Swift-style)? *Proposed:* `impl User { ... }` for traits and methods, or allow methods inside `struct` as sugar for `impl`. Needs owner decision.
2. **Array type syntax**: `[Int]` (Swift-style) vs `Array<Int>`? *Proposed:* `[Int]` as sugar for `Array<Int>`.
