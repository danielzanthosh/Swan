# 15. Smart Pointers

## 15.1 Heap Allocation with std.mem.box_*

```swan
import std.mem

fn main() {
b := mem.box_new(10)
mem.box_set(b, mem.box_get(b) + 15)
print(mem.box_get(b))  // 25
mem.box_free(b)
}
```

## 15.2 Deterministic Cleanup with Drop

Implement the `Drop` trait to run cleanup logic automatically in LIFO order when a value leaves scope:

```swan
struct Guard { label: String }
impl Drop for Guard {
fn drop(mut self) { print("drop:\(self.label)") }
}
```

## 15.3 Reference Counting with std.mem.rc_*

```swan
r1 := mem.rc_new(77)
r2 := mem.rc_clone(r1)
print(mem.rc_count(r1))  // 2
mem.rc_drop(r2)
mem.rc_drop(r1)
```
