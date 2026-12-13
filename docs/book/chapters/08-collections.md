# 8. Common Collections

## 8.1 Vectors / Dynamic Arrays ([T])

```swan
fn main() {
    mut v := [10, 20, 30]
    mut empty: [String] := []
    v.push(40)
    print(v.len())
    if let Some(last) = v.pop() {
        print("popped \(last)")
    }
}
```

## 8.2 UTF-8 Strings & Tuples

Strings support interpolation (`"hi \(x)"`), `+` concatenation, `.chars()`, and `std.strings` helpers (`trim`, `split`, `join`, `contains`, `replace`).

Tuples can be destructured directly with `:=`:

```swan
pair := (10, 20)
(a, mut b) := pair
(_, tag) := (999, "ok")
```

## 8.3 Generic Maps (Map<K, V>)

Create maps with `{ k: v }` literals or `Map.new()` (with a type annotation):

```swan
fn main() {
    mut scores := { "Alice": 100, "Bob": 200 }
    scores.set("Alice", 150)
    if let Some(s) = scores.get("Alice") {
        print(s)
    }
    print(scores.has("Bob"))
    _ := scores.remove("Bob")

    mut ids: Map<Int, String> := Map.new()
    ids.set(1, "Swan")
}
```

## 8.4 Generic Sets (Set<T>)

Create sets with `#{ ... }` literals, `Set.new()`, or `Set.from([...])`:

```swan
fn main() {
    mut nums := #{ 1, 2, 2, 3 }
    _ := nums.insert(4)
    print(nums.has(3))
    for x in nums {
        print(x)
    }

    words := Set.from(["a", "b", "a"])
    print(words.len())
}
```
