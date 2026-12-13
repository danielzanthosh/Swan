# Modules & Visibility

> **Status:** `[Proposed]` (Out of scope for `0.0.1`; planned for Phase 4)

---

## 1. Module Model (`[Proposed]`)

Each `.swan` source file defines a module (or a directory with `mod.swan` defines a hierarchical module), following a clean, predictable file-to-module mapping.

### Syntax
```swan
import std.io
import std.collections.{Map, Set}
import math.vector as vec
```

### Visibility (`pub`)
- All top-level items (functions, structs, enums, traits, constants) and struct fields are **private to the module by default**.
- Prefixing an item or struct field with `pub` exports it to other modules:
```swan
pub struct User {
    pub name: String
    age: Int          // private field; cannot be accessed outside this module
}

pub fn greet(user: User) -> String {
    "Hello, \(user.name)"
}
```

### Invalid Examples
```swan
// In another module:
u := User { name: "Ada", age: 30 } // INVALID if `age` is private (cannot construct via literal)
```

### Compiler Responsibilities
- Enforce visibility boundaries during name resolution and field access checking.
- Detect cyclic module imports (or allow mutual recursion within a package while forbidding circular package dependencies).

### Unresolved Design Questions
1. Should `pub(package)` / `pub(super)` visibility modifiers exist, or keep only private and `pub`?
2. Should struct literals be forbidden outside the defining module when any field is private (forcing a constructor function, like Rust)? *Proposed:* Yes, this preserves invariants cleanly.
