module.exports = grammar({
  name: "swan",

  extras: $ => [
    /\s/,
    $.line_comment,
    $.block_comment,
  ],

  word: $ => $.identifier,

  conflicts: $ => [
    [$._expression, $.closure_param],
    [$.tuple_type, $.function_type],
  ],

  rules: {
    source_file: $ => repeat($._item),

    _item: $ => choice(
      $.import_declaration,
      $.struct_declaration,
      $.enum_declaration,
      $.impl_block,
      $.function_declaration,
      $._statement,
    ),

    line_comment: _ => token(seq("//", /.*/)),

    block_comment: _ => token(seq(
      "/*",
      /[^*]*\*+([^/*][^*]*\*+)*/,
      "/"
    )),

    import_declaration: $ => seq(
      "import",
      $.identifier,
      repeat(seq("/", $.identifier)),
      optional(seq("as", $.identifier))
    ),

    struct_declaration: $ => seq(
      optional("pub"),
      "struct",
      field("name", $.type_identifier),
      optional($.generic_params),
      "{",
      repeat($.field_declaration),
      "}"
    ),

    field_declaration: $ => seq(
      field("name", $.identifier),
      ":",
      $._type,
      optional(",")
    ),

    enum_declaration: $ => seq(
      optional("pub"),
      "enum",
      field("name", $.type_identifier),
      optional($.generic_params),
      "{",
      repeat($.variant_declaration),
      "}"
    ),

    variant_declaration: $ => seq(
      field("name", $.type_identifier),
      optional(seq(
        "(",
        optional(commaSep1($.variant_field)),
        ")"
      )),
      optional(",")
    ),

    variant_field: $ => seq(
      optional(seq($.identifier, ":")),
      $._type
    ),

    impl_block: $ => seq(
      "impl",
      field("type", $.type_identifier),
      "{",
      repeat($.function_declaration),
      "}"
    ),

    function_declaration: $ => prec(2, seq(
      optional("pub"),
      "fn",
      field("name", $.identifier),
      optional($.generic_params),
      "(",
      optional(commaSep1($.parameter)),
      ")",
      optional(seq("->", $._type)),
      $.block
    )),

    generic_params: $ => seq("<", commaSep1($.type_identifier), ">"),

    parameter: $ => choice(
      seq(optional("mut"), "self"),
      seq(optional("own"), $.identifier, ":", $._type)
    ),

    _type: $ => choice(
      $.unit_type,
      $.array_type,
      $.tuple_type,
      $.function_type,
      $.generic_type,
      $.type_identifier,
    ),

    unit_type: _ => "()",
    array_type: $ => seq("[", $._type, "]"),
    tuple_type: $ => seq("(", commaSep1($._type), ")"),
    function_type: $ => prec(1, seq("(", optional(commaSep1($._type)), ")", "->", $._type)),
    generic_type: $ => seq($.type_identifier, "<", commaSep1($._type), ">"),

    block: $ => seq("{", repeat($._statement), "}"),

    _statement: $ => choice(
      $.var_declaration,
      $.return_statement,
      $.break_statement,
      $.continue_statement,
      $.while_statement,
      $.loop_statement,
      $.for_statement,
      $._expression,
      ";"
    ),

    var_declaration: $ => prec.right(seq(
      optional("mut"),
      $.identifier,
      optional(seq(":", $._type)),
      ":=",
      $._expression
    )),

    return_statement: $ => prec.right(seq("return", optional($._expression))),
    break_statement: _ => "break",
    continue_statement: _ => "continue",

    while_statement: $ => seq("while", $._expression, $.block),
    loop_statement: $ => seq("loop", $.block),
    for_statement: $ => seq("for", $.identifier, "in", $._expression, $.block),

    _expression: $ => choice(
      $.if_expression,
      $.match_expression,
      $.closure_expression,
      $.binary_expression,
      $.unary_expression,
      $.try_expression,
      $.call_expression,
      $.field_expression,
      $.index_expression,
      $.struct_literal,
      $.array_literal,
      $.parenthesized_expression,
      $.string_literal,
      $.char_literal,
      $.float_literal,
      $.integer_literal,
      $.boolean_literal,
      $.type_identifier,
      $.identifier,
    ),

    if_expression: $ => prec.right(seq(
      "if",
      $._expression,
      $.block,
      optional(seq("else", choice($.if_expression, $.block)))
    )),

    match_expression: $ => seq(
      "match",
      $._expression,
      "{",
      repeat($.match_arm),
      "}"
    ),

    match_arm: $ => seq(
      $._expression,
      "=>",
      $._expression,
      optional(",")
    ),

    closure_expression: $ => prec.right(1, choice(
      seq($.identifier, "=>", $._expression),
      seq("(", optional(commaSep1($.closure_param)), ")", "=>", $._expression)
    )),

    closure_param: $ => seq($.identifier, optional(seq(":", $._type))),

    binary_expression: $ => choice(
      prec.right(1, seq($._expression, choice("=", "+=", "-=", "*=", "/=", "%="), $._expression)),
      prec.left(2, seq($._expression, "|>", $._expression)),
      prec.left(3, seq($._expression, "||", $._expression)),
      prec.left(4, seq($._expression, "&&", $._expression)),
      prec.left(5, seq($._expression, choice("==", "!="), $._expression)),
      prec.left(6, seq($._expression, choice("<", "<=", ">", ">="), $._expression)),
      prec.left(7, seq($._expression, choice("..", "..="), $._expression)),
      prec.left(8, seq($._expression, choice("+", "-"), $._expression)),
      prec.left(9, seq($._expression, choice("*", "/", "%"), $._expression)),
    ),

    unary_expression: $ => prec(10, seq(choice("!", "-"), $._expression)),
    try_expression: $ => prec(11, seq($._expression, "?")),

    call_expression: $ => prec(12, seq(
      field("function", $._expression),
      "(",
      optional(commaSep1($._expression)),
      ")"
    )),

    field_expression: $ => prec(12, seq(
      $._expression,
      ".",
      choice($.identifier, $.type_identifier, $.integer_literal)
    )),

    index_expression: $ => prec(12, seq($._expression, "[", $._expression, "]")),

    struct_literal: $ => prec(1, seq(
      $.type_identifier,
      "{",
      optional(commaSep1(seq($.identifier, ":", $._expression))),
      "}"
    )),

    array_literal: $ => seq("[", optional(commaSep1($._expression)), "]"),
    parenthesized_expression: $ => seq("(", optional(commaSep1($._expression)), ")"),

    string_literal: $ => seq(
      '"',
      repeat(choice(
        $.escape_sequence,
        $.interpolation,
        /[^"\\]+/,
      )),
      '"'
    ),

    interpolation: $ => seq("\\(", $._expression, ")"),
    escape_sequence: _ => token(seq("\\", choice(/[nrt\\'"0]/, /u\{[0-9a-fA-F]+\}/))),

    char_literal: _ => token(seq("'", choice(/\\./, /[^'\\]/), "'")),
    float_literal: _ => token(/[0-9][0-9_]*\.[0-9][0-9_]*([eE][+-]?[0-9_]+)?/),
    integer_literal: _ => token(choice(
      /0[xX][0-9a-fA-F_]+/,
      /0[bB][01_]+/,
      /0[oO][0-7_]+/,
      /[0-9][0-9_]*/
    )),
    boolean_literal: _ => choice("true", "false"),

    type_identifier: _ => /[A-Z][a-zA-Z0-9_]*/,
    identifier: _ => /[a-z_][a-zA-Z0-9_]*/,
  }
});

function commaSep1(rule) {
  return seq(rule, repeat(seq(",", rule)), optional(","));
}
