# Formal Grammar (EBNF)

> **Status:** `[Proposed]` (v0.1-draft)  
> **Scope:** Covers Swan `0.0.1` core + near-term `struct`/`enum`/`match`/closures/pipelines.

---

## 1. Notation

- `=` : production rule
- `|` : alternation
- `[ ... ]` : optional (0 or 1)
- `{ ... }` : repetition (0 or more)
- `( ... )` : grouping
- `'...'` : literal terminal token
- `UPPER_CASE` : lexer token (`IDENT`, `INT_LIT`, `FLOAT_LIT`, `STRING_START`, `NL`, etc.)

Statement separators `SEP` are either `NL` (a non-elided newline) or `';'`. Trailing separators before `'}'` or `EOF` are optional.

---

## 2. Program & Top-Level Items

```ebnf
Program         = { SEP } { Item { SEP } } EOF ;

Item            = [ 'pub' ] ( FunctionDecl
                            | StructDecl
                            | EnumDecl
                            | ImportDecl ) ;

ImportDecl      = 'import' IDENT { '.' IDENT } [ '.' '{' IDENT { ',' IDENT } [ ',' ] '}' ] [ 'as' IDENT ] ;

FunctionDecl    = 'fn' IDENT [ GenericParams ] '(' [ ParamList ] ')' [ '->' Type ] Block ;
GenericParams   = '<' IDENT { ',' IDENT } [ ',' ] '>' ;
ParamList       = Param { ',' Param } [ ',' ] ;
Param           = [ 'mut' ] IDENT ':' Type ;

StructDecl      = 'struct' IDENT [ GenericParams ] '{' { SEP } { FieldDecl { SEP } } '}' ;
FieldDecl       = [ 'pub' ] IDENT ':' Type ;

EnumDecl        = 'enum' IDENT [ GenericParams ] '{' { SEP } { VariantDecl { SEP } } '}' ;
VariantDecl     = IDENT [ '(' [ VariantFields ] ')' ] ;
VariantFields   = VariantField { ',' VariantField } [ ',' ] ;
VariantField    = [ IDENT ':' ] Type ;
```

---

## 3. Types

```ebnf
Type            = NamedType
                | ArrayType
                | TupleType
                | FunctionType ;

NamedType       = IDENT { '.' IDENT } [ GenericArgs ] ;
GenericArgs     = '<' Type { ',' Type } [ ',' ] '>' ;
ArrayType       = '[' Type ']' ;
TupleType       = '(' ')'
                | '(' Type ',' [ Type { ',' Type } [ ',' ] ] ')' ;
FunctionType    = '(' [ Type { ',' Type } [ ',' ] ] ')' '->' Type ;
```

---

## 4. Statements & Blocks

```ebnf
Block           = '{' { SEP } { StmtOrExpr { SEP } } '}' ;

StmtOrExpr      = VarDecl
                | FunctionDecl
                | ReturnStmt
                | BreakStmt
                | ContinueStmt
                | WhileStmt
                | ForStmt
                | LoopStmt
                | Expr ;

VarDecl         = [ 'mut' ] IDENT [ ':' Type ] ':=' Expr ;

ReturnStmt      = 'return' [ Expr ] ;
BreakStmt       = 'break' [ Expr ] ;
ContinueStmt    = 'continue' ;

WhileStmt       = 'while' ExprNoStruct Block ;
ForStmt         = 'for' Pattern 'in' ExprNoStruct Block ;
LoopStmt        = 'loop' Block ;
```

*(See Section 6.1 for why `ExprNoStruct` is used before `Block` in `if`, `while`, `for`, and `match`.)*

---

## 5. Expressions (Precedence-Stratified)

```ebnf
Expr            = AssignExpr ;

AssignExpr      = PipeExpr [ AssignOp AssignExpr ] ;
AssignOp        = '=' | '+=' | '-=' | '*=' | '/=' | '%=' ;

PipeExpr        = OrExpr { '|>' OrExpr } ;
OrExpr          = AndExpr { '||' AndExpr } ;
AndExpr         = EqExpr { '&&' EqExpr } ;

EqExpr          = CmpExpr [ ( '==' | '!=' ) CmpExpr ] ;
CmpExpr         = RangeExpr [ ( '<' | '<=' | '>' | '>=' ) RangeExpr ] ;
RangeExpr       = AddExpr [ ( '..' | '..=' ) AddExpr ] ;

AddExpr         = MulExpr { ( '+' | '-' ) MulExpr } ;
MulExpr         = UnaryExpr { ( '*' | '/' | '%' ) UnaryExpr } ;

UnaryExpr       = ( '!' | '-' ) UnaryExpr
                | PostfixExpr ;

PostfixExpr     = PrimaryExpr { PostfixOp } ;
PostfixOp       = '(' [ ArgList ] ')'
                | '[' Expr ']'
                | '.' IDENT
                | '.' INT_LIT          (* tuple indexing: pair.0 *)
                | '?' ;

ArgList         = Expr { ',' Expr } [ ',' ] ;

PrimaryExpr     = Literal
                | StringInterp
                | IDENT [ GenericArgs ]
                | StructLiteral
                | ArrayLiteral
                | TupleOrParenExpr
                | IfExpr
                | MatchExpr
                | ClosureExpr
                | Block ;

Literal         = INT_LIT | FLOAT_LIT | 'true' | 'false' | CHAR_LIT | STRING_LIT ;

StringInterp    = STRING_START Expr { STRING_MID Expr } STRING_END ;

StructLiteral   = IDENT [ GenericArgs ] '{' { SEP } [ FieldInit { ( ',' | SEP ) FieldInit } [ ',' ] ] { SEP } '}' ;
FieldInit       = IDENT ':' Expr ;

ArrayLiteral    = '[' [ Expr { ',' Expr } [ ',' ] ] ']' ;
TupleOrParenExpr = '(' ')'
                 | '(' Expr ')'
                 | '(' Expr ',' [ Expr { ',' Expr } [ ',' ] ] ')' ;

IfExpr          = 'if' ExprNoStruct Block [ 'else' ( IfExpr | Block ) ] ;

MatchExpr       = 'match' ExprNoStruct '{' { SEP } { MatchArm { ( ',' | SEP ) } } '}' ;
MatchArm        = Pattern '=>' Expr ;

ClosureExpr     = IDENT '=>' Expr
                | '(' [ ClosureParams ] ')' '=>' Expr ;
ClosureParams   = ClosureParam { ',' ClosureParam } [ ',' ] ;
ClosureParam    = IDENT [ ':' Type ] ;
```

### Patterns (for `match` and `for`)
```ebnf
Pattern         = '_'
                | Literal
                | IDENT
                | IDENT '.' IDENT [ '(' [ PatternList ] ')' ]
                | '(' [ PatternList ] ')' ;
PatternList     = Pattern { ',' Pattern } [ ',' ] ;
```

---

## 6. Known Ambiguities & Resolutions

### 6.1 Struct Literal vs. Control-Flow Block (`if x { ... }`)
- **Ambiguity**: In `if user { ... }` or `while running { ... }`, `user { ... }` could be parsed as a `StructLiteral` `user { ... }` instead of condition `user` followed by the `if` body `Block`.
- **Resolution (Rust-style `ExprNoStruct`)**: Disallow unparenthesized `StructLiteral` directly inside the condition/scrutinee position of `if`, `while`, `for ... in`, and `match`. If a struct literal is genuinely needed in a condition, wrap it in parentheses: `if (User { ... }) == target { ... }`.

### 6.2 Newline Statement Termination vs. Multi-Line Expressions
- **Ambiguity**:
  ```swan
  a := b
  (c + d)
  ```
  Could be parsed as `a := b(c + d)` or two statements.
- **Resolution**: A newline after `b` is **not** elided (`NL` is emitted), so `b` ends the first statement and `(c + d)` begins the next. Conversely, a newline *after* an infix operator (`a + \n b`) or *before* `.` / `|>` is elided.

### 6.3 Generic Arguments `<` vs. Less-Than Comparison `<`
- **Ambiguity**: `foo<T>(x)` vs `a < b > c`.
- **Resolution**: In expressions, `<` is parsed as comparison by default unless followed by a type-argument list closed by `>` and immediately followed by `(`, `{`, or `.` (or require turbofish `foo::<T>(x)`? Wait: in Swan `0.0.1` generics don't exist yet; for Phase 4, either disambiguate with lookahead for `>(`, `>{`, `>.`, or evaluate turbofish `::<T>` if lookahead proves brittle). Documented for Phase 4 review.

### 6.4 Closure `x => ...` vs. Identifier
- **Ambiguity**: `x => x + 1` starts with `IDENT`, same as a variable expression.
- **Resolution**: 1-token lookahead in `PrimaryExpr`: if `IDENT` is followed by `'=>'`, parse `ClosureExpr`. For parenthesized parameters `(a, b) => ...`, parse `( ... )` and check if followed by `'=>'` (or backtrack/use a dedicated lookahead check).

### 6.5 `else` After Newline
- **Ambiguity**:
  ```swan
  if cond {
      a()
  }
  else {
      b()
  }
  ```
  If `}` ends a statement and `NL` is emitted, `else` would appear to start a new statement.
- **Resolution**: In `IfExpr`, after parsing the `then` `Block`, skip any `NL` tokens when checking if the next token is `'else'`.
