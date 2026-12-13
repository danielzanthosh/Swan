; Tree-sitter highlight queries for Swan (inspired by Rust & Swift in Zed)

; Fallback identifier/type captures first so more specific rules below override them.
(identifier) @variable
(type_identifier) @type

; Comments
(line_comment) @comment
(block_comment) @comment
((line_comment) @comment.doc
  (#match? @comment.doc "^///"))

; Literals
(string_literal) @string
(escape_sequence) @string.escape
(char_literal) @string
(integer_literal) @number
(float_literal) @number
(boolean_literal) @boolean

; String interpolation \(...)
(interpolation
  "\\(" @punctuation.special
  (_) @embedded
  ")" @punctuation.special)

; Built-in types & prelude variants
((type_identifier) @type.builtin
  (#any-of? @type.builtin "Int" "Float" "Bool" "Char" "String" "Unit" "Never" "Option" "Result" "Future"))

((type_identifier) @constant.builtin
  (#any-of? @constant.builtin "Some" "None" "Ok" "Err"))

; Declarations & namespaces
(import_declaration
  (identifier) @namespace)

(struct_declaration
  name: (type_identifier) @type)

(enum_declaration
  name: (type_identifier) @type)

(variant_declaration
  name: (type_identifier) @constant)

(field_declaration
  name: (identifier) @property)

(struct_literal
  (identifier) @property)

(field_expression
  (identifier) @property)

; Parameters
(parameter
  (identifier) @variable.parameter)

(closure_param
  (identifier) @variable.parameter)

"self" @variable.special

; Functions & methods
(function_declaration
  name: (identifier) @function)

(impl_block
  (function_declaration
    name: (identifier) @function.method))

(call_expression
  function: (identifier) @function)

(call_expression
  function: (field_expression
    (identifier) @function.method .))

((identifier) @function.builtin
  (#any-of? @function.builtin "print" "assert" "panic"))

; Keywords
[
  "if"
  "else"
  "match"
  "while"
  "for"
  "in"
  "loop"
  "return"
] @keyword.control

(break_statement) @keyword.control
(continue_statement) @keyword.control

[
  "struct"
  "enum"
  "impl"
  "fn"
  "import"
  "as"
] @keyword

[
  "pub"
  "mut"
  "own"
] @keyword.modifier

; Operators & punctuation
[
  ":="
  "="
  "+="
  "-="
  "*="
  "/="
  "%="
  "->"
  "=>"
  "|>"
  ".."
  "..="
  "+"
  "-"
  "*"
  "/"
  "%"
  "=="
  "!="
  "<"
  "<="
  ">"
  ">="
  "&&"
  "||"
  "!"
  "?"
] @operator

[
  "("
  ")"
  "{"
  "}"
  "["
  "]"
] @punctuation.bracket

[
  ","
  ":"
  "."
  ";"
] @punctuation.delimiter
