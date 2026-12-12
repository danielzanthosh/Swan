# Ownership & Memory Model (Adaptive Ownership)

> **Status:** `[Speculative]` / `[Proposed]` (Out of scope for `0.0.1`; planned for Phase 5)

---

## 1. Core Goal

Swan aims for **compile-time memory safety and deterministic resource destruction (`Drop`) without a mandatory garbage collector**.

Its defining direction is **Adaptive Ownership**:
> **Swan handles complexity when it can prove what the programmer intends, and exposes complexity when it cannot.**

Crucially: **Adaptive Ownership is deterministic static analysis, never runtime guesswork.** Optimization levels (`-O0` vs `-O3`) must never alter move/borrow/drop semantics.

---

## 2. Fundamental Rules (`[Proposed]`)

1. **Single Owner**: Every value has a unique owning binding or container. When the owner goes out of scope, the value is deterministically destroyed (`drop`).
2. **Copy vs Move**:
   - Small, trivial value types (`Int`, `Float`, `Bool`, `Char`, and user structs marked `Copy` or containing only `Copy` fields) are copied implicitly on assignment/pass-by-value.
   - Resource-owning types (`String`, `Array`, file handles, structs with heap data) **move** by default when ownership is transferred, invalidating the previous binding.
3. **Aliasing XOR Mutability**:
   At any program point, a value may have either:
   - Any number of **shared (immutable) borrows**, OR
   - Exactly **one exclusive (mutable) borrow**,
   never both simultaneously.

---

## 3. What Makes Swan's Ownership "Adaptive"? (`[Speculative]`)

In Rust, developers must manually write `&x`, `&mut x`, `.clone()`, and explicit lifetime parameters `'a` in many places. Swan proposes to **infer borrowing at call sites and local scopes** when unambiguous:

### 3.1 Parameter Passing Modes (Inferred vs Explicit)
Instead of forcing callers to write `&` at every call site:
- **Read-only parameter (`name: String`)**: The compiler treats a non-mutated parameter as a **shared borrow** by default if the function does not consume (move/store/return) it, OR the signature explicitly declares ownership transfer (`own name: String` / `move`? — to be finalized).
  - *Wait—important architectural check!* If a function's calling convention (borrow vs move) were inferred from its *body*, changing the function's implementation would silently break callers!
  - **Recommended Rule (`[Proposed]`)**:
    - **Function signatures** must have explicit, stable ownership semantics (e.g., parameters default to **borrowed** `in`/read-only, while `mut` parameters borrow mutably, and `own`/`consume` parameters take ownership).
    - **Call sites** do NOT require `&` or `&mut` sigils when the compiler can prove a temporary borrow is safe—unless `mut` is passed (consider requiring `mut x` at call site for explicitness, like Swift's `&x` or C#'s `ref`? Needs discussion!).
    - **Lifetimes** inside function signatures are inferred via deterministic elision rules (covering ~90% of cases), requiring explicit lifetime annotations only when multiple input borrows could alias an output borrow ambiguously.

### Examples (Illustrative `[Speculative]`)
```swan
// `s` is borrowed read-only; caller keeps ownership of `greeting`
length(s: String) -> Int {
    s.len()
}

main() {
    greeting := "Hello"
    n := length(greeting)
    print(greeting) // VALID: `greeting` was only borrowed, not moved!
}
```

### Invalid Example (Caught at Compile Time)
```swan
mut items := [1, 2, 3]
first := items[0] // suppose this borrows `items`
items.push(4)     // INVALID: cannot mutate `items` while `first` borrows it
print(first)
```

---

## 4. `unsafe` Boundary

Low-level operations (raw pointer dereference, FFI calls, unchecked memory access) MUST be wrapped in an explicit `unsafe { ... }` block or `unsafe` function.

---

## 5. Unresolved Design Questions
1. **Default parameter mode**: Should `f(x: String)` default to *borrowed* (like Swift `borrowing`) or *moved* (like Rust `String`)? Defaulting to *borrowed* makes everyday code (`print(name)`, `len(name)`) ergonomic without `&` everywhere, while `own`/`move` marks ownership transfer explicitly.
2. **Call-site mutability marker**: When passing a mutable borrow, should the call site require `f(mut x)` (explicit mutation at call site, like Swift `&x`) or allow `f(x)`?
3. **Reference counting (`Rc`/`Arc`)**: Should Swan provide opt-in `Rc<T>` / `Arc<T>` in `std` for shared ownership graphs, rather than making everything single-owner? *Proposed:* Yes, in `std`.
