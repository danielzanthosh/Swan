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

### 3.1 Parameter Passing Modes (`[Committed]` / `[Implemented]` for `own` & use-after-move)
Instead of forcing callers to write `&` at every call site:
- **Function signatures** have explicit, stable ownership semantics:
  - **Default (`name: String`)**: Read-only **shared borrow**. The caller retains ownership of the argument, and the callee cannot move out of `name` (`E0383`).
  - **Ownership transfer (`own name: String`)**: **Move**. Ownership transfers from the caller to the callee at the call site; the caller cannot use the moved variable afterward (`E0382`) unless re-initialized.
  - **Mutable borrow (`mut name: String`)** (`[Committed]` / `[Implemented]`): Exclusive mutable borrow. Arguments passed to `mut` parameters must be mutable bindings (`E0384`), and aliasing a variable mutably with another borrow in the same call is rejected (`E0502`).
- **Call sites** do NOT require `&` sigils.
- **Lifetimes** (`[Proposed]` for Phase 5.2) will be inferred via deterministic elision rules, requiring annotations only when multiple input borrows could alias an output borrow ambiguously.

### Examples (Valid)
```swan
// `s` is borrowed read-only; caller keeps ownership of `greeting`
fn log_twice(s: String) {
    print(s)
    print(s)
}

fn consume(own s: String) {
    print(s)
}

fn main() {
    greeting := "Hello"
    log_twice(greeting) // VALID: `greeting` was borrowed
    print(greeting)     // VALID: caller still owns `greeting`
    consume(greeting)   // VALID: ownership moved to `consume`
}
```

### Invalid Example (Caught at Compile Time)
```swan
fn consume(own s: String) {
    print(s)
}

fn main() {
    greeting := "Hello"
    consume(greeting)
    print(greeting) // INVALID (E0382): `greeting` was moved into `consume`
}
```

---

## 4. `unsafe` Boundary

Low-level operations (raw pointer dereference, FFI calls, unchecked memory access) MUST be wrapped in an explicit `unsafe { ... }` block or `unsafe` function.

---

## 5. Unresolved Design Questions
1. **Default parameter mode**: Should `f(x: String)` default to *borrowed* (like Swift `borrowing`) or *moved* (like Rust `String`)? Defaulting to *borrowed* makes everyday code (`print(name)`, `len(name)`) ergonomic without `&` everywhere, while `own`/`move` marks ownership transfer explicitly.
2. **Call-site mutability marker**: When passing a mutable borrow, should the call site require `f(mut x)` (explicit mutation at call site, like Swift `&x`) or allow `f(x)`?
3. **Reference counting (`Rc`/`Arc`)**: Should Swan provide opt-in `Rc<T>` / `Arc<T>` in `std` for shared ownership graphs, rather than making everything single-owner? *Proposed:* Yes, in `std`.
