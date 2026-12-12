# Lexical Structure

> **Status:** `[Proposed]` (completes `[Committed]` syntax preferences from the project brief)

---

## 1. Source Encoding

- **Syntax / Rule**: Swan source files MUST be valid UTF-8. A leading UTF-8 BOM (`U+FEFF`), if present, is ignored.
- **Compiler Responsibilities**: Reject invalid UTF-8 byte sequences at the lexer boundary with a clear byte-offset diagnostic.

---

## 2. Whitespace and Newline Statement Termination

Because Swan omits mandatory semicolons (`[Committed]`), the lexer must determine when a newline (`\n` or `\r\n`) terminates a statement.

### 2.1 Proposal: Go/Swift-Inspired Newline Elision (`[Proposed]`)

- Horizontal whitespace (` `, `\t`) separates tokens and is otherwise ignored.
- A newline acts as an implicit statement terminator (`NL`) **unless** the preceding token cannot end an expression/statement or the following token clearly continues it.

Specifically, a newline is **suppressed** (treated as plain whitespace) when:
1. Inside parentheses `(...)`, brackets `[...]`, or when the previous token is a binary/unary continuation operator:
   `+`, `-`, `*`, `/`, `%`, `=`, `:=`, `==`, `!=`, `<`, `<=`, `>`, `>=`, `&&`, `||`, `!`, `.`, `,`, `:`, `->`, `=>`, `|>`, `?` (only if binary? No, `?` is postfix! A newline *after* `?` **can** terminate a statement, e.g. `x := foo()?`).
2. The *next* non-whitespace token is a continuation token: `.` (method/field chaining across lines), `|>`, `else`, `{` (Wait: `{` on the same line is normal; `{` on a new line for a block is discouraged or handled by parser).

### Examples (Valid)
```swan
x := 1 +
    2

active := users
    |> filter(user => user.active)
    |> map(user => user.name)
```

### Examples (Invalid)
```swan
x := 1 y := 2   // Error: unexpected identifier `y` after expression; use a newline or `;`
```

### Compiler Responsibilities
- Track exact `(line, column, byte_offset)` spans for every token regardless of newline elision.
- Support optional `;` as an explicit statement separator (useful in single-line constructs or generated code), while `swan fmt` removes redundant semicolons.

### Unresolved Design Questions
- Should `else` be allowed on the line after `}` (Allman style), or must `else` follow `}` on the same line? *Proposed:* Allow newline before `else` only if `else` immediately follows `}` (requires 1-token lookahead or parser-level newline skipping before `else`).

---

## 3. Comments

- **Line comments**: `//` until end of line.
- **Block comments**: `/* ... */` (nestable, following Rust/Swift, so commenting out code containing block comments works safely).
- **Doc comments** (`[Proposed]`): `///` (item doc) and `//!` (module doc).

---

## 4. Identifiers

- **Syntax**: `[a-zA-Z_][a-zA-Z0-9_]*` (ASCII identifiers for 0.0.1; Unicode XID identifiers `[Speculative]` for later).
- **Convention**:
  - `snake_case` for variables, functions, modules, and fields.
  - `PascalCase` for types (`struct`, `enum`, `trait`, type parameters).
  - `SCREAMING_SNAKE_CASE` for compile-time constants (`const`, when added).

---

## 5. Keywords

### 5.1 Reserved Keywords (`[Committed]` / `[Proposed]`)
| Category | Keywords |
|---|---|
| Declarations | `mut`, `struct`, `enum`, `trait`, `impl`, `type`, `const`, `mod`, `import`, `pub` |
| Control Flow | `if`, `else`, `match`, `while`, `for`, `in`, `loop`, `return`, `break`, `continue` |
| Literals | `true`, `false` |
| Operators / Logic | `and`, `or`, `not`? *(See Unresolved Questions; currently symbols `&&`, `||`, `!`)*, `as`, `is` |
| Safety / Async (`[Speculative]`) | `unsafe`, `async`, `await`, `spawn` |

*Note:* `fn` is **not** required for function declarations (`greet(name: String) -> String { ... }`), keeping function definitions clean (`[Committed]`).

---

## 6. Literals

### 6.1 Integer Literals
- Decimal: `0`, `42`, `1_000_000`
- Hexadecimal: `0xFF`, `0xDEAD_BEEF`
- Binary: `0b1010_0110`
- Octal: `0o755`
- Underscores `_` may appear between digits for readability.

### 6.2 Floating-Point Literals
- Decimal with fractional part and/or exponent: `3.14`, `0.5`, `1.0e-5`, `2.5E10`
- **Invalid**: `.5` or `5.` (ambiguous with member access `x.0` or ranges `1..5`). Must have digits on both sides of `.`.

### 6.3 Boolean Literals
- `true`, `false`

### 6.4 Character Literals
- Single-quoted UTF-8 scalar value: `'a'`, `'\n'`, `'\u{1F9A2}'`.
- **Invalid**: `''` (empty) or `'ab'` (multiple scalars).

### 6.5 String Literals and Interpolation
- Double-quoted UTF-8 strings: `"Hello, world!"`
- Escape sequences: `\n`, `\r`, `\t`, `\\`, `\"`, `\'`, `\0`, `\u{...}`.
- **String Interpolation (`[Committed]`)**: `\(expr)` inside double-quoted strings:
  ```swan
  greeting := "Hello, \(name)! Next year: \(age + 1)"
  ```
- **Invalid**: Unterminated string `"hello`, unknown escape `\q`, or unclosed interpolation `"hello \(name"`.

### Compiler Responsibilities for String Interpolation
- The lexer (or a lexer-parser collaboration) must handle nested parentheses and nested strings inside `\(...)`, e.g., `"result: \(format("x={}", x))"`, by maintaining an interpolation brace/paren stack.

---

## 7. Operators and Punctuation

- **Arithmetic**: `+`, `-`, `*`, `/`, `%`
- **Comparison**: `==`, `!=`, `<`, `<=`, `>`, `>=`
- **Logical**: `&&`, `||`, `!`
- **Assignment / Binding**: `:=`, `=`, `+=`, `-=`, `*=`, `/=`, `%=`
- **Ranges (`[Proposed]`)**: `..` (half-open), `..=` (inclusive)
- **Arrows & Pipeline**: `->` (return type), `=>` (closure / match arm), `|>` (pipeline, `[Proposed]`)
- **Error Propagation**: `?`
- **Delimiters**: `(`, `)`, `{`, `}`, `[`, `]`, `,`, `:`, `;`, `.`

### Unresolved Design Questions
1. Should logical operators be `&&`/`||`/`!` (C/Rust/Swift style) or `and`/`or`/`not` (Python style)? *Proposed:* `&&`, `||`, `!` for consistency with Swift/Rust and to avoid reserving common variable names, though `and`/`or` remains open if readability is prioritized.
2. Multi-line raw strings (e.g., `"""..."""` or `r#"..."#`) — deferred past `0.0.1`.
