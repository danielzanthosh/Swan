# Functions

> **Status:** `[Committed]` (syntax, implicit return, target program) + `[Proposed]` (entry point, `print`, overloading)

---

## 1. Function Declarations

### Syntax
```swan
fn name(param1: Type1, param2: Type2) -> ReturnType {
    body
}
```
- When `-> ReturnType` is omitted, the return type defaults to `Unit`.
- The `fn` keyword is required before every named function declaration: top-level functions, `impl` methods, trait method signatures, and nested functions. There is no bare-declaration form.
- Parameters are immutable shared-borrow bindings by default inside the function body; prefixing a parameter with `own` (`own x: Type`) transfers ownership from the caller.

### Examples
```swan
fn add(a: Int, b: Int) -> Int {
    a + b
}

fn greet(name: String) -> String {
    "Hello, \(name)!"
}

fn log_message(msg: String) {
    print(msg)
}
```

### Invalid Examples
```swan
// Missing parameter type annotation:
fn bad(x) -> Int {
    x + 1
}

// Missing return expression on non-Unit function:
fn bad_return(x: Int) -> Int {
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
  fn main() {
      // ...
  }
  ```
  (i.e. 0 parameters, `Unit` return type).
- Future versions may allow `main() -> Int` or `main() -> Result<Unit, Error>` and CLI argument access via `std.env.args()`.

---

## 4. Built-in `print` for Swan `0.0.1` (`[Proposed]`)

To support the `0.0.1` target program:
```swan
fn main() {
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

---

## 7. Nested Functions

A function may be declared inside any block with the same `fn` syntax as a top-level function. Nested functions are *not* closures: they do not capture variables from the enclosing scope.

```swan
fn factorial(n: Int) -> Int {
    fn go(k: Int, acc: Int) -> Int {
        if k <= 1 { acc } else { go(k - 1, acc * k) }
    }
    go(n, 1)
}
```

- **Visibility:** A nested function's name is in scope from its declaration to the end of the enclosing block. It may call itself recursively, earlier sibling nested functions, and enclosing/top-level functions. Referring to a later sibling or mutually recursive siblings is not supported.
- **No captures:** Parameters and locals of enclosing functions are not visible inside a nested function (diagnostic `E0205`). Pass needed values explicitly as parameters. To capture enclosing state, use a closure (`x => x * 2`) instead.
- **Shadowing:** A nested function may shadow an enclosing name (including a top-level function) in its block. Declaring two names in the same scope is an error (`E0201`), as for variables.
- **Parameters:** `own`/`mut`/borrow modes work exactly as for top-level functions, and generic nested functions are supported.
- **First-class use:** A nested function's name denotes a function value and may be passed to higher-order functions after its declaration.
- **Loops:** `break`/`continue` inside a nested function do not refer to loops enclosing the declaration.
