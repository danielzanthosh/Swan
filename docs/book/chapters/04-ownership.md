# 4. Understanding Ownership

## 4.1 Adaptive Ownership & Parameter Modes

Swan's governing principle is: *handle complexity when the compiler can prove intent, and expose it when you need control.*

- **Borrow by default (`s: String`)**: Read-only borrow. Caller keeps ownership; callee cannot move out of `s` (`E0383`).
- **Mutable borrow (`mut x: Int`)**: Exclusive mutable borrow with copy-back semantics.
- **Ownership transfer (`own s: String`)**: Moves ownership into the callee. Use-after-move is rejected (`E0382`).

```swan
fn inspect(s: String) { print(s) }
fn take(own s: String) { print(s) }

fn main() {
msg := "Swan"
inspect(msg)  // borrowed
take(msg)     // moved
// print(msg) // ERROR E0382
}
```

## 4.2 References & Borrowing (&T, &mut T)

Take explicit shared (`&x`) or mutable (`&mut x`) references and dereference with `*r`. Non-lexical lifetimes (NLL) end borrows at their last use:

```swan
fn bump(p: &mut Int) { *p += 5 }

fn main() {
mut x := 10
r1 := &x
print(*r1)    // last use of r1
r2 := &mut x  // OK: r1 is no longer live
bump(r2)
print(x)      // 15
}
```

## 4.3 Arrays, Strings & Slices

Arrays (`[T]`) and Strings support `.len()`, `.is_empty()`, indexing, and iteration without manual pointer arithmetic.
