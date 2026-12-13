# 13. Functional Language Features: Iterators and Closures

## 13.1 Closures

Closures capture variables from their surrounding scope and can be passed to higher-order functions:

```swan
factor := 3
mul := (x: Int) => x * factor
```

## 13.2 Array Iterator Methods

Arrays support `.map(f)`, `.filter(f)`, `.reduce(init, f)`, `.any(f)`, and `.all(f)` with automatic closure parameter type inference:

```swan
fn main() {
nums := [1, 2, 3, 4, 5]
total := nums
.filter(x => x % 2 == 0)
.map(x => x * 10)
.reduce(0, (acc, x) => acc + x)
print(total)                 // 60
print(nums.any(x => x > 4))  // true
print(nums.all(x => x > 0))  // true
}
```

## 13.3 Pipelines (|>)

```swan
print(5 |> ((n: Int) => n * 2))  // 10
```
