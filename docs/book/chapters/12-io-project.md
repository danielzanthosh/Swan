# 12. An I/O Project: Building a Command Line Program

Combine `std.env.args()`, `std.fs.read_file`, `std.strings.split`, and `std.io.eprint` to build a clean `minigrep`-style tool:

```swan
import std.env
import std.fs
import std.strings
import std.io

fn search_file(query: String, path: String) -> Result<Unit, String> {
contents := fs.read_file(path)?
lines := strings.split(contents, "\n")
for line in lines {
if strings.contains(line, query) {
print(line)
}
}
Ok(())
}

fn main() {
args := env.args()
if args.len() < 3 {
io.eprint("Usage: minigrep <query> <file>")
return
}
if let Err(e) = search_file(args[1], args[2]) {
io.eprint("Application error: \(e)")
}
}
```
