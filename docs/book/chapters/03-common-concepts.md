# 3. Common Programming Concepts

## 3.1 Variables & Mutability

Variables are declared with `:=` and are **immutable by default**. Add `mut` to allow reassignment or mutation:

```swan
fn main() {
x := 5
mut y := 10
y += 2
print("x=\(x), y=\(y)")
}
```

## 3.2 Data Types & Explicit Conversions

| Type | Description | Examples |
| --- | --- | --- |
| `Int` | 64-bit signed integer | `42`, `0xff`, `1_000` |
| `Float` | 64-bit IEEE 754 float | `3.14`, `1.5e-2` |
| `Bool` | Boolean | `true`, `false` |
| `Char` | Unicode scalar value | `'A'`, `'\\n'` |
| `String` | UTF-8 string with `\\(...)` interpolation | `"Hi \\(name)"` |
| `Unit` | Empty type `()` | `()` |

Swan avoids silent numeric conversions. Use `as` or conversion methods:

```swan
f := 7 as Float
i := 3.9 as Int
n := "42".parse_int()    // Option<Int>
s := 42.to_string()      // "42"
```

## 3.3 Functions & Implicit Returns

```swan
fn add(a: Int, b: Int) -> Int {
a + b
}
```

## 3.4 Comments

Swan supports line comments (`//`) and nestable block comments (`/* ... */`).

## 3.5 Control Flow

`if` / `else` is an expression, and Swan provides `while`, `for ... in`, and `loop` with `break` and `continue`:

```swan
fn main() {
status := if true { "ready" } else { "idle" }
for i in 1..=5 {
if i == 3 { continue }
print(i)
}
}
```
