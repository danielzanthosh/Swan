# Concurrency & Asynchronous Programming

> **Status:** `[Speculative]` (Out of scope for `0.0.1` and Phase 1–7; planned for Phase 8)

---

## 1. Design Direction

Swan will investigate structured concurrency and compile-time data-race prevention built directly on top of Swan's ownership and type system.

### Planned Capabilities (`[Speculative]`)
- **Send / Sync-style marker traits**: Prevent non-thread-safe values (e.g., unsynchronized mutable state or single-threaded `Rc`) from crossing thread/task boundaries.
- **Structured Concurrency**: Child tasks spawned within a scope must complete (or be cancelled) before the scope exits, preventing leaked background tasks and dangling borrows.
- **`async` / `await`**: Stackless coroutines compiled to state machines (or M:N tasks—to be evaluated once the core MIR and runtime exist).
- **Channels & Synchronization**: `Channel<T>`, `Mutex<T>` (owning the protected data, like Rust's `Mutex<T>`), and atomic primitives in `std.sync`.

## 2. Why This Is Deferred
Per the project brief, an async runtime and concurrency model must **not** be designed in isolation or implemented before the core execution model, type system, and ownership rules are stable.
