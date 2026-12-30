const commaList = (rule) => seq(rule, repeat(seq(",", rule)), optional(","));
const fields = (rule) => seq("{", repeat(seq(rule, optional(","))), "}");

module.exports = grammar({
  name: "clot",
  extras: ($) => [/\s/, $.comment],
  word: ($) => $.identifier,
  conflicts: ($) => [
    [$._primary, $.record],
    [$.command, $._primary],
    [$.command],
  ],

  rules: {
    source_file: ($) =>
      repeat(
        choice(
          $.import_declaration,
          $.extern_declaration,
          $.type_declaration,
          $.newtype_declaration,
          $.enum_declaration,
          $.function_declaration,
          $.test_declaration,
        ),
      ),

    import_declaration: ($) =>
      seq(
        "import",
        field("path", $.string),
        choice(
          seq("as", field("alias", $.identifier)),
          seq("{", commaList($.identifier), "}"),
        ),
      ),
    extern_declaration: ($) => seq("extern", field("name", $._key)),
    type_declaration: ($) =>
      seq(
        optional("pub"),
        "type",
        field("name", $.identifier),
        fields($.field_declaration),
      ),
    field_declaration: ($) => seq(field("name", $._key), ":", $.type_reference),
    newtype_declaration: ($) =>
      seq(
        "newtype",
        field("name", $.identifier),
        "(",
        $.type_reference,
        ")",
        optional(seq("where", field("validator", $.identifier))),
      ),
    enum_declaration: ($) =>
      seq(
        optional("pub"),
        "enum",
        field("name", $.identifier),
        "{",
        commaList($.variant),
        "}",
      ),
    variant: ($) =>
      seq(
        field("name", $.identifier),
        optional(seq("(", $.type_reference, ")")),
      ),
    type_reference: ($) =>
      seq(
        optional(seq(field("module", $.identifier), ".")),
        field("name", $.identifier),
        optional(seq("<", $.type_reference, ">")),
      ),

    function_declaration: ($) =>
      seq(
        optional("pub"),
        "fn",
        field("name", $.identifier),
        "(",
        optional(commaList($.parameter)),
        ")",
        optional("raw"),
        optional(seq("->", field("result", $.type_reference))),
        field("body", $.block),
      ),
    parameter: ($) =>
      seq(
        choice(
          seq(optional("..."), field("name", $.identifier)),
          seq(
            field("name", $.long_flag),
            optional(seq("(", field("short", $.short_flag), ")")),
          ),
        ),
        ":",
        $.type_reference,
      ),
    long_flag: (_) => /--[a-zA-Z][a-zA-Z_0-9-]*/,
    short_flag: (_) => /-[a-zA-Z]/,
    block: ($) => seq("{", repeat($.binding), $._expression, "}"),
    binding: ($) =>
      seq(
        "let",
        field("name", $.identifier),
        optional(seq(":", $.type_reference)),
        "=",
        field("value", $._expression),
      ),
    test_declaration: ($) =>
      seq(
        "test",
        field("name", $.string),
        "{",
        repeat(choice($.binding, $.mock, $.assertion)),
        "}",
      ),
    mock: ($) =>
      seq(
        "mock",
        choice(
          $.mock_rule,
          seq(
            field("module", $.identifier),
            "=",
            field("replacement", $.identifier),
          ),
          seq(
            field("module", $.identifier),
            "{",
            repeat1(seq($.mock_rule, optional(","))),
            "}",
          ),
          seq(
            field("command", $.identifier),
            optional($.string),
            choice(seq("=>", $._expression), $.record),
          ),
        ),
      ),
    mock_rule: ($) => seq($.call_pattern, "=>", field("value", $._expression)),
    assertion: ($) =>
      seq(
        "assert",
        choice(
          seq(
            "called",
            $.call_pattern,
            optional(seq("==", field("count", $.number))),
          ),
          $._expression,
        ),
      ),
    call_pattern: ($) =>
      seq(
        optional(seq(field("module", $.identifier), ".")),
        field("name", $.identifier),
        "(",
        optional(commaList(choice($.wildcard, $._expression))),
        ")",
      ),

    _expression: ($) => choice($._pipeline, $.comparison),
    comparison: ($) =>
      seq($._pipeline, choice("==", "!=", "<", ">", "is"), $._pipeline),
    _pipeline: ($) =>
      choice($._primary, $.pipeline, $.unwrap, $.access, $.call, $.command),
    pipeline: ($) => seq($._pipeline, "|", $.stage),
    unwrap: ($) => seq($._pipeline, "?"),
    access: ($) => seq($._pipeline, ".", field("property", $._key)),
    call: ($) => seq(field("function", $._pipeline), $.arguments),
    arguments: ($) => seq("(", optional(commaList($._expression)), ")"),
    command: ($) =>
      seq(
        field("name", $.identifier),
        repeat1(choice($.string, $.identifier, $.number, $.flag, $.url)),
      ),
    flag: (_) => /-[^\s|}]+/,
    url: (_) => /https?:\/\/[^\s|}]+/,

    stage: ($) =>
      choice(
        seq("update", fields($.field)),
        seq(choice("map", "filter"), $.closure),
        seq(
          choice("par_map", "par_map_settled"),
          choice($.number, $.call),
          "timeout",
          $.number,
          $.closure,
        ),
        seq(choice("from", "to"), $.identifier),
        seq(
          choice("join", "split", "contains", "starts_with", "ends_with"),
          choice($._primary, $.arguments),
        ),
        seq("replace", choice(seq($._primary, $._primary), $.arguments)),
        $.identifier,
      ),
    closure: ($) =>
      seq(
        "{",
        field("parameter", $.identifier),
        optional(seq(":", $.type_reference)),
        "=>",
        $._expression,
        "}",
      ),

    _primary: ($) =>
      choice(
        $.identifier,
        $.string,
        $.multiline_string,
        $.number,
        $.boolean,
        $.list,
        $.record,
        $.match,
      ),
    list: ($) =>
      seq("[", optional(commaList(choice($._expression, $.spread))), "]"),
    spread: ($) => seq("...", $._expression),
    record: ($) => seq(optional(field("type", $.identifier)), fields($.field)),
    field: ($) =>
      seq(field("name", $._key), ":", field("value", $._expression)),
    _key: ($) => choice($.identifier, $.string),
    match: ($) => seq("match", $._expression, "{", commaList($.arm), "}"),
    arm: ($) =>
      seq($.pattern, repeat(seq("|", $.pattern)), "=>", $._expression),
    pattern: ($) =>
      choice(
        $.wildcard,
        $.identifier,
        $.string,
        $.number,
        $.boolean,
        $.call_pattern,
      ),
    wildcard: (_) => "_",
    boolean: (_) => choice("true", "false"),
    number: (_) => /[0-9]+/,
    string: (_) => /"([^"\\\n]|\\.)*"/,
    multiline_string: (_) => /"""([^"]|"[^"]|""[^"])*"""/,
    identifier: (_) => /[a-zA-Z_][a-zA-Z_0-9]*/,
    comment: (_) => /\/\/[^\n]*/,
  },
});
