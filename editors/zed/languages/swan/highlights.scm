; Tree-sitter highlight queries for Swan

(line_comment) @comment
(block_comment) @comment

(string_literal) @string
(escape_sequence) @string.escape
(char_literal) @string
(integer_literal) @number
(float_literal) @number
(boolean_literal) @boolean

(interpolation
  "\\(" @punctuation.special
  ")" @punctuation.special)

[
  "mut"
  "own"
  "if"
  "else"
  "match"
  "while"
  "for"
  "in"
  "loop"
  "return"
  "struct"
  "enum"
  "impl"
  "pub"
  "import"
  "as"
] @keyword

(break_statement) @keyword
(continue_statement) @keyword

"self" @variable.special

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

(type_identifier) @type
(function_declaration name: (identifier) @function)
(call_expression function: (identifier) @function)
(call_expression function: (field_expression (identifier) @function .))
(field_declaration name: (identifier) @property)
(field_expression (identifier) @property)
(variant_declaration name: (type_identifier) @constant)
(parameter (identifier) @variable.parameter)
(identifier) @variable
