# 9. Error Handling

## 9.1 Unrecoverable Errors with panic

Call `panic("reason")` when a program reaches an unrecoverable state.

## 9.2 & 9.3 Recoverable Errors with Result<T, E> and ?

```swan
fn safe_div(a: Int, b: Int) -> Result<Int, String> {
if b == 0 {
return Err("division by zero")
}
Ok(a / b)
}

fn compute(a: Int, b: Int) -> Result<Int, String> {
q := safe_div(a, b)?
Ok(q + 1)
}
```
