# Functions

> **Status:** `[Committed]` (syntax, implicit return, target program) + `[Proposed]` (entry point, `print`, overloading)

---

## 1. Function Declarations

### Syntax
```swan
name(param1: Type1, param2: Type2) -> ReturnType {
    body
}
```
- When `-> ReturnType` is omitted, the return type defaults to `Unit`.
- Parameters are immutable shared-borrow bindings by default inside the function body; prefixing a parameter with `own` (`own x: Type`) transfers ownership from the caller.

### Examples
```swan
add(a: Int, b: Int) -> Int {
    a + b
}

greet(name: String) -> String {
    "Hello, \(name)!"
}

log_message(msg: String) {
    print(msg)
}
```

### Invalid Examples
```swan
// Missing parameter type annotation:
bad(x) -> Int {
    x + 1
}

// Missing return expression on non-Unit function:
bad_return(x: Int) -> Int {
    y := x + 1
}
```

---

## 2. Implicit and Explicit Returns

- The final expression of a function body (if not followed by `;`) is the implicit return value.
- `return expr` performs an early return from the function.
- If a function's return type is `Unit`, any trailing expression is discarded only if it already has type `Unit` (or is terminated by `;`); returning a non-`Unit` value implicitly from a `Unit` function is a **compile-time error** to catch forgotten `-> ReturnType` annotations.

---

## 3. Program Entry Point (`main`) (`[Proposed]`)

For Swan `0.0.1`:
- Every executable program MUST define a top-level function named `main` with signature:
  ```swan
  main() {
      // ...
  }
  ```
  (i.e. 0 parameters, `Unit` return type).
- Future versions may allow `main() -> Int` or `main() -> Result<Unit, Error>` and CLI argument access via `std.env.args()`.

---

## 4. Built-in `print` for Swan `0.0.1` (`[Proposed]`)

To support the `0.0.1` target program:
```swan
main() {
    result := factorial(5)
    print(result)
}
```
- In Swan `0.0.1` (before traits/generics are implemented), `print(value)` is a **compiler-recognized built-in** accepting any printable primitive (`Int`, `Float`, `Bool`, `String`, `Char`, `Unit`) and writing its string representation followed by a newline `\n` to stdout.
- In Phase 4+, `print` will be replaced/backed by a standard library generic function `print<T: Display>(value: T)`.

---

## 5. Function Overloading (`[Proposed]`)

- **Proposal**: **Disallow ad-hoc function overloading** by parameter types (following Rust and Go, rather than Swift/C++).
- **Rationale**: Ad-hoc overloading interacts poorly with type inference, generic constraints, and adaptive ownership inference, often causing exponential type-checking blowup or confusing diagnostics (a known pain point in Swift). Polymorphism should be expressed via traits/generics and distinct, descriptive function names.

---

## 6. Compiler Responsibilities
- Collect all top-level function signatures in a first pass so functions may call each other regardless of declaration order (mutual recursion works naturally).
- Validate parameter arity and types at every call site.
- Check that all code paths in a non-`Unit` function produce a value of the declared return type.
