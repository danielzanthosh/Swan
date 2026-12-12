; Tree-sitter highlight queries for Swan

(line_comment) @comment
(block_comment) @comment

(string_literal) @string
(char_literal) @string
(integer_literal) @number
(float_literal) @number
(boolean_literal) @boolean

[
  "mut"
  "if"
  "else"
  "match"
  "while"
  "for"
  "in"
  "loop"
  "return"
  "break"
  "continue"
  "struct"
  "enum"
  "trait"
  "impl"
  "pub"
  "import"
  "as"
] @keyword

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

(type_identifier) @type
(function_declaration name: (identifier) @function)
(call_expression function: (identifier) @function)
(field_declaration name: (identifier) @property)
(identifier) @variable
