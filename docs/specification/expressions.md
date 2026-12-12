# Expressions

> **Status:** `[Committed]` (expression-based returns, interpolation) + `[Proposed]` (precedence, `match`, pipelines, closures)

---

## 1. Expression-Oriented Design

In Swan, most constructs are expressions that evaluate to a value (of type `Unit` if they perform an action without producing data).

---

## 2. Operator Precedence (Highest to Lowest)

| Precedence | Operators | Associativity | Description |
|---|---|---|---|
| 1 (Highest) | `.` `()` `[]` `?` | Left-to-right | Field/method access, call, index, error propagation |
| 2 | `!` `-` (unary) | Right-to-left | Logical NOT, arithmetic negation |
| 3 | `*` `/` `%` | Left-to-right | Multiplicative |
| 4 | `+` `-` | Left-to-right | Additive |
| 5 | `..` `..=` | Non-associative | Range |
| 6 | `<` `<=` `>` `>=` | Non-associative | Ordering comparisons (chaining disallowed) |
| 7 | `==` `!=` | Non-associative | Equality comparisons |
| 8 | `&&` | Left-to-right | Logical AND (short-circuiting) |
| 9 | `\|\|` | Left-to-right | Logical OR (short-circuiting) |
| 10 | `\|>` | Left-to-right | Pipeline (`[Proposed]`) |
| 11 (Lowest) | `=` `+=` `-=` `*=` `/=` `%=` | Right-to-left | Assignment (evaluates to `Unit`) |

*Note:* Non-associative comparison operators prevent bugs like `a < b < c` (which would otherwise compare a `Bool` to `c` or silently misbehave).

---

## 3. Block Expressions

A block `{ stmt1; stmt2; tail_expr }` creates a new lexical scope.
- All statements execute in order.
- If the final item is an expression **without** a trailing `;`, its value is the value of the block.
- Otherwise, the block evaluates to `()`.

```swan
area := {
    w := 10
    h := 20
    w * h
} // area == 200
```

---

## 4. Conditional Expressions (`if` / `else`)

```swan
label := if age >= 18 { "Adult" } else { "Minor" }
```
- Condition MUST have type `Bool`. No parentheses are required around the condition.
- When used as an expression whose value is consumed (not `Unit`), `else` is **required**, and both branches must unify to the same type.
- When `else` is omitted, the `if` expression has type `Unit` (and its body must evaluate to `Unit` or diverge).

### Invalid Example
```swan
x := if flag { 10 } // INVALID: `if` without `else` cannot produce `Int`
```

---

## 5. Pattern Matching (`match`) (`[Proposed]`)

```swan
message := match status {
    Status.pending => "Waiting",
    Status.running => "In progress",
    Status.completed => "Done",
    Status.failed(msg) => "Failed: \(msg)",
}
```
- **Semantics**: Evaluates the scrutinee once and checks arms top-to-bottom.
- **Exhaustiveness**: The compiler MUST prove all possible values of the scrutinee's type are covered (for `enum`, `Bool`, tuples, etc.), or require a wildcard `_` arm.
- All arm bodies must unify to a single result type.

---

## 6. Closures (`[Proposed]`)

```swan
double := x => x * 2
add := (a: Int, b: Int) => a + b
multi := (x: Int) => {
    y := x + 1
    y * 2
}
```
- Parameter types may be inferred from context (e.g., `numbers.map(x => x * 2)`).
- Captures environment variables according to Swan's ownership rules (immutable borrow by default, mutable borrow if mutated, move if returned/stored beyond scope).

---

## 7. Pipeline Operator (`|>`) (`[Proposed]` / `[Speculative]`)

```swan
active_users := users
    |> filter(user => user.active)
    |> map(user => user.name)
    |> sort()
```
### Semantics Evaluation
The pipeline `lhs |> rhs(args...)` desugars cleanly as **data-first piping**:
- `x |> f()` -> `f(x)`
- `x |> f(a, b)` -> `f(x, a, b)`
- `x |> f` (bare function identifier/expression) -> `f(x)`

**Trade-off**: Data-first (`f(x, a)`) vs data-last (`f(a, x)`). Data-first matches method syntax `x.f(a)` and avoids needing curried stdlib functions, making it much more natural for a non-curried language like Swan.

### Unresolved Design Questions
- Should `|>` support an explicit placeholder (e.g., `_`) for functions where the piped value is not the first argument, or keep the rule strictly data-first?
