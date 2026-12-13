# 20. Advanced Features

## 20.1 unsafe { ... } Blocks

Use `unsafe { ... }` to explicitly mark low-level or unchecked operations while keeping the surrounding code clearly audited:

```swan
fn main() {
val := unsafe { 20 + 22 }
print(val)
}
```

## 20.2 & 20.3 Trait Bounds & Higher-Order Functions

Combine generic trait bounds (`<T: Show>`) with first-class function values `(Int) -> Int` and closures.
