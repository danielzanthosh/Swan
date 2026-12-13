# 16. Fearless Concurrency

## 16.1 Threads (std.sync.spawn & join)

```swan
import std.sync

fn main() {
h := sync.spawn(() => 21 * 2)
print(sync.join(h))  // 42
}
```

## 16.2 Message Passing with Channels

```swan
ch := sync.chan_new()
sync.chan_send(ch, 55)
print(sync.chan_recv(ch))  // 55
```

## 16.3 Shared-State Concurrency with Mutex

```swan
mu := sync.mutex_new(10)
cur := sync.mutex_lock_get(mu)
sync.mutex_set_unlock(mu, cur + 5)
```
