# 8. Common Collections

## 8.1 Vectors / Dynamic Arrays ([T])

```swan
main() {
mut v := [10, 20, 30]
v.push(40)
print(v.len())
if let Some(last) = v.pop() {
print("popped \(last)")
}
}
```

## 8.2 UTF-8 Strings

Strings support interpolation (`"hi \\(x)"`), `.chars()`, and `std.strings` helpers (`trim`, `split`, `join`, `contains`, `replace`).

## 8.3 Hash Maps (std.collections)

```swan
import std.collections

main() {
scores := collections.map_new()
collections.map_set(scores, "Alice", 100)
if let Some(s) = collections.map_get(scores, "Alice") {
print(s)
}
}
```
