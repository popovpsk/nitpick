((comment) @comment.doc
  (#match? @comment.doc "^/\\*\\*[^*/]"))

[
  (comment)
  (hash_bang_line)
  (html_comment)
] @comment

(string) @string

(template_string
  [
    "`"
    (string_fragment)
  ] @string)

(template_literal_type
  [
    "`"
    (string_fragment)
  ] @string)

(escape_sequence) @string.escape

(regex) @string.regex

(regex
  "/" @string.regex)

(template_substitution
  [
    "${"
    "}"
  ] @punctuation.special)

(template_type
  [
    "${"
    "}"
  ] @punctuation.special)

(number) @number

[
  (true)
  (false)
] @boolean

[
  (null)
  (undefined)
] @constant.builtin

[
  (super)
  (this)
  (this_type)
] @variable.special

(decorator
  "@" @attribute)

(decorator
  (identifier) @attribute)

(decorator
  (member_expression
    property: (property_identifier) @attribute))

(decorator
  (call_expression
    function: (identifier) @attribute))

(decorator
  (call_expression
    function: (member_expression
      property: (property_identifier) @attribute)))

(function_declaration
  name: (identifier) @function)

(generator_function_declaration
  name: (identifier) @function)

(function_expression
  name: (identifier) @function)

(generator_function
  name: (identifier) @function)

(function_signature
  name: (identifier) @function)

(variable_declarator
  name: (identifier) @function
  value: [
    (arrow_function)
    (function_expression)
    (generator_function)
  ])

(assignment_expression
  left: (identifier) @function
  right: [
    (arrow_function)
    (function_expression)
    (generator_function)
  ])

(assignment_expression
  left: (member_expression
    property: (_) @function.method)
  right: [
    (arrow_function)
    (function_expression)
    (generator_function)
  ])

(pair
  key: (property_identifier) @function.method
  value: [
    (arrow_function)
    (function_expression)
    (generator_function)
  ])

(public_field_definition
  name: [
    (private_property_identifier)
    (property_identifier)
  ] @function.method
  value: [
    (arrow_function)
    (function_expression)
    (generator_function)
  ])

(method_definition
  name: [
    (private_property_identifier)
    (property_identifier)
  ] @function.method)

(method_signature
  name: (property_identifier) @function.method)

(abstract_method_signature
  name: (property_identifier) @function.method)

(new_expression
  constructor: (identifier) @type)

(new_expression
  constructor: (member_expression
    property: (property_identifier) @type))

(call_expression
  function: (identifier) @function)

(call_expression
  function: (member_expression
    property: (_) @function.method))

(call_expression
  function: (await_expression
    (identifier) @function))

(call_expression
  function: (await_expression
    (member_expression
      property: (property_identifier) @function.method)))

(import_statement
  "type"
  (import_clause
    (named_imports
      (import_specifier
        name: (identifier) @type))))

(import_specifier
  "type"
  name: (identifier) @type)

(extends_clause
  value: (identifier) @type)

(extends_clause
  value: (member_expression
    property: (property_identifier) @type))

(enum_declaration
  name: (identifier) @type)

(enum_body
  name: (property_identifier) @constant)

(enum_assignment
  name: (property_identifier) @constant)

[
  (existential_type)
  (predefined_type)
  (type_identifier)
] @type

(predefined_type
  "void" @type)

([
  (identifier)
  (property_identifier)
  (shorthand_property_identifier)
  (shorthand_property_identifier_pattern)
] @constant
  (#match? @constant "^_*[A-Z][A-Z0-9_]+$"))

((identifier) @constant.builtin
  (#any-of? @constant.builtin "Infinity" "NaN"))

((identifier) @type
  (#match? @type "^_*[A-Z]"))

[
  (private_property_identifier)
  (property_identifier)
  (shorthand_property_identifier)
  (shorthand_property_identifier_pattern)
] @property

(statement_identifier) @label

(identifier) @variable

[
  "abstract"
  "accessor"
  "as"
  "assert"
  "asserts"
  "async"
  "await"
  "break"
  "case"
  "catch"
  "class"
  "const"
  "continue"
  "debugger"
  "declare"
  "default"
  "delete"
  "do"
  "else"
  "enum"
  "export"
  "extends"
  "finally"
  "for"
  "from"
  "function"
  "get"
  "global"
  "if"
  "implements"
  "import"
  "in"
  "infer"
  "instanceof"
  "interface"
  "is"
  "keyof"
  "let"
  "meta"
  "module"
  "namespace"
  "new"
  "of"
  "override"
  "private"
  "protected"
  "public"
  "readonly"
  "require"
  "return"
  "satisfies"
  "set"
  "static"
  "switch"
  "target"
  "throw"
  "try"
  "type"
  "typeof"
  "using"
  "var"
  "void"
  "while"
  "with"
  "yield"
] @keyword

(type_arguments
  [
    "<"
    ">"
  ] @punctuation.bracket)

(type_parameters
  [
    "<"
    ">"
  ] @punctuation.bracket)

[
  (conditional_type
    [
      "?"
      ":"
    ] @operator)
  (ternary_expression
    [
      "?"
      ":"
    ] @operator)
]

[
  "!"
  "!="
  "!=="
  "%"
  "%="
  "&"
  "&&"
  "&&="
  "&="
  "*"
  "**"
  "**="
  "*="
  "+"
  "++"
  "+="
  "-"
  "--"
  "-="
  "..."
  "/"
  "/="
  "<"
  "<<"
  "<<="
  "<="
  "="
  "=="
  "==="
  "=>"
  ">"
  ">="
  ">>"
  ">>="
  ">>>"
  ">>>="
  "??"
  "??="
  "^"
  "^="
  "|"
  "|="
  "||"
  "||="
  "~"
] @operator

[
  "("
  ")"
  "["
  "]"
  "{"
  "{|"
  "|}"
  "}"
] @punctuation.bracket

[
  (optional_chain)
  ","
  "."
  ":"
  ";"
  "?"
  "?."
  "?:"
] @punctuation.delimiter
