# Compiler Architecture

> **Status:** `[Proposed]`  
> **Implementation Language:** Rust  
> **Scope:** Defines the modular compiler pipeline, data structures, and stage boundaries from `0.0.1` through native compilation.

---

## 1. High-Level Pipeline

```text
  Source File (.swan)
         │
         ▼
   ┌───────────┐
   │   Lexer   │  ──► Vec<Token> + Diagnostics
   └───────────┘
         │
         ▼
   ┌───────────┐
   │  Parser   │  ──► AST (Spanned) + Diagnostics
   └───────────┘
         │
         ▼
   ┌─────────────────┐
   │ Name Resolution │  ──► SymbolTable / DefId mappings + Diagnostics
   └─────────────────┘
         │
         ▼
   ┌──────────────┐
   │ Type Checker │  ──► TypedAST / HIR + TypeTable + Diagnostics
   └──────────────┘
         │
         ├──► (Swan 0.0.1) ──► Interpreter
         │
         └──► (Phase 5–6)  ──► Ownership/Borrow Checker ──► MIR ──► LLVM IR ──► Native Binary
```

**Design Principle:** Every stage produces explicit, immutable (or arena-allocated) data structures and accumulates structured `Diagnostic`s rather than panicking or printing raw strings directly to `stderr`.

---

## 2. Shared Core Infrastructure (`compiler/diagnostics` & `compiler/source`)

### 2.1 Source Map & Spans
```rust
pub struct FileId(pub u32);

pub struct Span {
    pub file: FileId,
    pub start: u32, // UTF-8 byte offset
    pub end: u32,   // UTF-8 byte offset (exclusive)
}
```
Line/column numbers are computed on demand from a `SourceFile`'s line-start offset table (`Vec<u32>`), keeping `Span` 12 bytes and `Copy`.

### 2.2 String Interner
Identifiers and string keys are interned into `Symbol(u32)` via a `StringInterner`, making identifier comparisons `O(1)` integer equality and avoiding repeated heap allocations across AST, Name Resolution, and Type Checking.

### 2.3 Diagnostics Engine
Every error or warning is a `Diagnostic`:
- `Severity`: `Error | Warning | Note`
- `code`: e.g., `E0308` (type mismatch), `E0384` (reassignment to immutable variable)
- `message`: concise summary
- `primary_span`: `Span` + label
- `secondary_spans`: `Vec<(Span, String)>` (e.g., `"variable declared as immutable here"`)
- `help`: optional suggested fix (never suggesting unsafe workarounds)

---

## 3. Stage-by-Stage Architecture

### Stage 1: Lexer (`compiler/lexer`)
- **Input**: `&str` (validated UTF-8) + `FileId`.
- **Output**: `Vec<Token>`, where `Token { kind: TokenKind, span: Span }`.
- **Responsibilities**:
  - Tokenize literals, identifiers, keywords, operators.
  - Handle nestable `/* ... */` comments.
  - Maintain a delimiter/interpolation stack for `"..."` with `\(...)` string interpolation (`StringStart`, `StringMid`, `StringEnd`).
  - Perform newline elision (`TokenKind::Newline` emitted only when not suppressed by enclosing `(...)`/`[...]` or continuation operators).

### Stage 2: Parser (`compiler/parser`)
- **Input**: `&[Token]`.
- **Output**: `ast::Program` (a tree of `Item`s, `Stmt`s, `Expr`s, each wrapped with `NodeId` and `Span`).
- **Strategy**: Hand-written **Recursive Descent** for declarations, statements, and primary expressions, combined with **Pratt Parsing (Top-Down Operator Precedence)** for binary/unary/postfix expressions.
- **Error Recovery**: Synchronize on `Newline`, `;`, or `}` so multiple syntax errors can be reported in a single pass.

### Stage 3: AST (`compiler/ast`)
Key AST node families:
- `Program { items: Vec<Item> }`
- `Item`: `Function(FnDecl)`, (later `Struct`, `Enum`, `Import`)
- `Stmt`: `VarDecl { mutable: bool, name: Symbol, ty: Option<TypeExpr>, init: Expr }`, `Return(Option<Expr>)`, `Break(Option<Expr>)`, `Continue`, `While { cond, body }`, `Expr(Expr)`
- `Expr`: `Literal`, `Var(Symbol)`, `Binary`, `Unary`, `Assign`, `Call`, `If`, `Block`, `StringInterp`
- Every node carries a unique `NodeId(u32)` so later passes (Name Resolution, Type Checking) can attach metadata via side-tables (`HashMap<NodeId, DefId>`, `HashMap<NodeId, TypeId>`) without mutating or cloning the AST.

### Stage 4: Name Resolution (`compiler/name_resolution`)
- **Input**: `&ast::Program`.
- **Output**: `ResolutionMap` (`NodeId -> DefId`, `DefId -> DefInfo`) + lexical scope tree.
- **Responsibilities**:
  - Pass 1: Register all top-level function definitions (`DefId`) so forward calls and mutual recursion resolve.
  - Pass 2: Walk function bodies with a lexical `ScopeStack`:
    - Check for duplicate `:=` declarations in the *same* block scope.
    - Allow inner-block shadowing.
    - Track `mutable: bool` on each `DefInfo`.
    - Validate that `break` and `continue` appear inside a loop.
    - Resolve built-ins (`print`).

### Stage 5: Type Checker (`compiler/typecheck`)
- **Input**: `&ast::Program`, `&ResolutionMap`.
- **Output**: `TypeCheckResult` (`NodeId -> TypeId`, `DefId -> TypeId`, `TypeTable`).
- **Type Representation**:
  ```rust
  pub struct TypeId(pub u32);

  pub enum Type {
      Int,
      Float,
      Bool,
      String,
      Char,
      Unit,
      Never,
      Function { params: Vec<TypeId>, ret: TypeId },
      Infer(InferVarId), // local unification variable (resolved before codegen/interp)
      Error,             // poison type to prevent cascading error messages
  }
  ```
- **Responsibilities**:
  - Check variable initializers and infer types for `x := expr`.
  - Check assignment targets are `mut` bindings and types match.
  - Check `if`/`while` conditions are `Bool`.
  - Check `return` and implicit tail expressions match the enclosing function's return type, and verify all paths return on non-`Unit` functions.
  - Poison (`Type::Error`) suppresses secondary errors when an earlier sub-expression failed.

### Stage 6: Ownership Analysis (`compiler/ownership`, Phase 5)
- Operates on lowered MIR (Control-Flow Graph) using dataflow analysis (liveness + borrow lifetimes) to enforce move semantics, aliasing-XOR-mutability, and deterministic `Drop` insertion.
- **Not implemented in `0.0.1`**.
