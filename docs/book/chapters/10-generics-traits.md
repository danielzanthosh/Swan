# 10. Generic Types, Traits, and Lifetimes

## 10.1 Generic Data Types

```swan
struct Box<T> { val: T }
impl Box<T> {
fn get(self) -> T { self.val }
}
```

## 10.2 Traits & Generic Bounds

```swan
trait Show {
fn show(self) -> String
}

fn print_shown<T: Show>(x: T) {
print(x.show())
}
```

## 10.3 Adaptive Lifetimes

Swan infers reference lifetimes within functions and rejects returning references to local variables (`E0515`) at compile time.
