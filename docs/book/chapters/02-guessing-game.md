# 2. Programming a Guessing Game

Let's build an interactive number-guessing game using `std.io`, `std.math`, `std.time`, loops, and exhaustive `match`.

```swan
import std/io
import std/math
import std/time

fn main() {
print("Guess the number (1..100)!")
secret := math.rand_int(time.now_ms(), 1, 100)

loop {
io.write("Please input your guess: ")
match io.read_int() {
Some(guess) => {
if guess < secret {
print("Too small!")
} else if guess > secret {
print("Too big!")
} else {
print("You win!")
break
}
}
None => print("Please enter a valid integer."),
}
}
}
```

Notice how `io.write` prints without a trailing newline so your input appears on the same line, and `io.read_int()` returns `Option<Int>` so invalid input is handled safely without crashing.
