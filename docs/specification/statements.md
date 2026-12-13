# Statements & Control Flow

> **Status:** `[Committed]` (`:=`, `mut`, `if`/`else`, loops) + `[Proposed]` (shadowing, `for`/`while`, `break`/`continue`)

---

## 1. Variable Declarations

### 1.1 Immutable Binding (`:=`)
```swan
name := "Swan"
age := 16
height: Float := 178.0
```
- **Semantics**: Introduces a new immutable local binding in the current scope. The binding cannot be reassigned.
- **Type Annotation**: Optional (`x: T := expr`). When omitted, the type is inferred from `expr`.

### 1.2 Mutable Binding (`mut`)
```swan
mut score := 100
score = 150
score += 10
```
- **Semantics**: Introduces a mutable binding. Both reassignment (`score = 150`) and in-place mutation (`score += 10` or mutating fields of a `mut` struct) are permitted.
- **Distinction**: Binding mutability (`mut x`) controls whether `x` can be reassigned or mutated through `x`. In the future ownership system, a value's *type* may still contain immutable references, and moving a value into a `mut` binding makes the new owner able to mutate it.

### 1.3 Shadowing (`[Proposed]`)
- Re-declaring a variable with `:=` in an inner scope shadows the outer binding.
- Re-declaring with `:=` in the *same* block scope: **Disallowed (`[Proposed]`)** to prevent accidental re-declarations when the programmer meant `=`. (Wait: Rust allows same-scope shadowing, Go disallows it in the same block. Disallowing same-scope `:=` catches typos early; inner-block shadowing remains allowed.)

### Invalid Examples
```swan
x := 10
x = 20          // INVALID: cannot assign to immutable variable `x`
```
```swan
y := 10
y := 20         // INVALID (Proposed): `y` is already declared in this scope
```

---

## 2. Assignments

- `lhs = rhs` requires `lhs` to be a mutable place expression (a `mut` variable, or a field/index of a `mut` binding).
- Assignment is an expression of type `Unit` (`()`), so `a = b = 1` is a **compile-time error** (prevents `if x = 1` bugs).

---

## 3. Loops

### 3.1 `while` Loop
```swan
mut i := 0
while i < 5 {
    print(i)
    i += 1
}
```
- Condition MUST be `Bool`. Evaluates to `Unit`.

### 3.2 `loop` (Infinite Loop) (`[Proposed]`)
```swan
loop {
    if done() {
        break
    }
}
```
- May optionally yield a value via `break expr` (`[Proposed]`), useful for search/retry loops.

### 3.3 `for` Loop (`[Proposed]`)
```swan
for item in items {
    print(item)
}

for i in 0..10 {
    print(i)
}
```
- Iterates over any type implementing the `Iterable` protocol/trait (or `Range` / `Array` built-in in early versions).

### 3.4 `break` and `continue`
- `break` exits the innermost enclosing loop.
- `continue` skips to the next iteration of the innermost enclosing loop.
- **Invalid**: `break` or `continue` outside a loop is a compile-time error.

---

## 4. `return` Statement

```swan
fn factorial(n: Int) -> Int {
    if n <= 1 {
        return 1
    }
    n * factorial(n - 1)
}
```
- Immediately exits the enclosing function (NOT an enclosing closure, if closures are separate functions) and returns the given value (or `()` if omitted).
- **Compiler Responsibility**: Verify that `return` expression type matches the function's declared return type, and that all control-flow paths in a non-`Unit` function either return a value or diverge.
