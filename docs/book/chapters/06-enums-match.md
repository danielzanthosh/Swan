# 6. Enums and Pattern Matching

## 6.1 Defining an Enum

Swan enums are algebraic data types capable of carrying typed payloads:

```swan
enum Message {
Quit,
Move(x: Int, y: Int),
Write(text: String),
}
```

## 6.2 Exhaustive match

The compiler enforces exhaustiveness on `match` expressions:

```swan
fn describe(m: Message) -> String {
match m {
Message.Quit => "quit",
Message.Move(x, y) => "move(\(x), \(y))",
Message.Write(t) => t,
}
}
```

## 6.3 Concise Control Flow with if let

When you only care about one pattern, use `if let` (with an optional `else`):

```swan
fn main() {
opt := "42".parse_int()
if let Some(n) = opt {
print("Parsed: \(n)")
} else {
print("Not a number")
}
}
```
