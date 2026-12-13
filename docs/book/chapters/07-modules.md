# 7. Packages, Modules, and Visibility

## 7.1 Packages & swan.toml

A Swan package is defined by `swan.toml` with an entry file (default `src/main.swan`).

## 7.2 – 7.5 Visibility (pub) & Multi-File import

Declarations are module-private by default. Mark items `pub` to export them across files:

```swan
// src/math_utils.swan
pub fn square(x: Int) -> Int { x * x }
```

```swan
// src/main.swan
import math_utils

fn main() {
print(math_utils.square(6))
}
```
