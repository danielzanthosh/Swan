# 11. Writing Automated Tests

Zero-argument functions whose names start with `test_` in `tests/*.swan` or `src/*.swan` are automatically discovered by `swan test`:

```swan
fn add(a: Int, b: Int) -> Int { a + b }

fn test_addition() {
assert(add(2, 3) == 5, "2 + 3 should be 5")
}
```

```bash
swan test
swan test addition
```
