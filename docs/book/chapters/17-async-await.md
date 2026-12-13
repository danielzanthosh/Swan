# 17. Fundamentals of Asynchronous Programming

Create a `Future<T>` with an `async { ... }` block and resolve it with `await`. In native builds, `async` blocks run on OS threads and `await` joins the result cleanly:

```swan
fn main() {
base := 100
fut := async { base + 23 }
result := await fut
print(result)  // 123
}
```
