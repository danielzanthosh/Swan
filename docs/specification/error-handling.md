# Error Handling

> **Status:** `[Proposed]` / `[Speculative]` (Out of scope for `0.0.1`; planned for Phase 4)

---

## 1. Philosophy

Swan uses **explicit, typed, value-based error handling** rather than unchecked exceptions:
- **Recoverable errors** are represented as values: `Result<T, E>` and `Option<T>`.
- **Unrecoverable bugs** (e.g., out-of-bounds index, assertion failure, integer overflow in debug) trigger a **panic** that unwinds or aborts cleanly.

---

## 2. `Option<T>` and `Result<T, E>`

```swan
enum Option<T> {
    Some(value: T)
    None
}

enum Result<T, E> {
    Ok(value: T)
    Err(error: E)
}
```
*(Note: `Ok` / `Err` / `Some` / `None` prelude constructors may be aliased or PascalCase depending on enum variant casing convention—see Unresolved Questions.)*

---

## 3. Error Propagation (`?`)

```swan
fn find_user(id: Int) -> Result<User, DbError> {
    conn := database.connect()?
    user := conn.query_user(id)?
    Result.ok(user)
}
```

### Semantics
1. `expr?` evaluates `expr`, which MUST have type `Result<T, E>` (or `Option<T>`).
2. If `Result.ok(v)` / `Option.some(v)`, `expr?` evaluates to `v: T`.
3. If `Result.err(e)` / `Option.none`, the enclosing function immediately returns `Result.err(e.into())` / `Option.none` (if `E` is convertible to the function's error type via `From`/`Into`, or identical).

### Invalid Examples
```swan
fn bad() -> Int {
    user := database.find(1)? // INVALID: `?` used in a function returning `Int`, not `Result` or `Option`
    1
}
```

### Compiler Responsibilities
- Verify the enclosing function's return type is compatible with `expr?`.
- Enforce exhaustive handling of `Result` and `Option` when matched.
- Warn on unused `Result` values (`#[must_use]` semantics by default).

### Unresolved Design Questions
1. **Enum variant casing**: The brief uses `failed(message: String)` (lowercase) in `enum Status`, and `Ok(user)` (PascalCase) in `find_user`. We should standardize: either enum variants are `PascalCase` (`Pending`, `Ok`, `Err`) or `snake_case` (`pending`, `ok`, `err`). *Proposed:* `PascalCase` for types & variants (`Status.Failed`, `Ok`, `Err`, `Some`, `None`) so `Ok(user)` is consistent with `Status.Failed`, OR keep lowercase variants when qualified (`Status.failed`) and prelude constructors (`ok`, `err`). Needs owner decision.
