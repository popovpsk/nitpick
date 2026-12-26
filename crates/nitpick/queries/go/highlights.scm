(comment) @comment

[
  (interpreted_string_literal)
  (raw_string_literal)
  (rune_literal)
] @string

(escape_sequence) @string.escape

[
  (int_literal)
  (float_literal)
  (imaginary_literal)
] @number

[
  (true)
  (false)
] @boolean

[
  (nil)
  (iota)
] @constant.builtin

(const_spec
  (identifier) @constant)

(call_expression
  function: (identifier) @type
  (#any-of? @type
    "any" "bool" "byte" "complex128" "complex64" "error" "float32" "float64" "int" "int16" "int32"
    "int64" "int8" "rune" "string" "uint" "uint16" "uint32" "uint64" "uint8" "uintptr"))

(call_expression
  function: (identifier) @function)

(call_expression
  function: (selector_expression
    field: (field_identifier) @function.method))

(function_declaration
  name: (identifier) @function.definition)

(method_declaration
  name: (field_identifier) @function.definition)

(method_elem
  name: (field_identifier) @function.method)

(type_conversion_expression
  type: (generic_type
    type: (type_identifier) @function))

(type_conversion_expression
  type: (generic_type
    type: (qualified_type
      name: (type_identifier) @function.method)))

(type_parameter_declaration
  name: (identifier) @type)

((type_identifier) @constant.builtin
  (#eq? @constant.builtin "nil"))

(type_identifier) @type

(keyed_element
  key: (literal_element
    (identifier) @property))

(field_identifier) @property

(label_name) @label

[
  (blank_identifier)
  (identifier)
  (package_identifier)
] @variable

[
  "break"
  "case"
  "chan"
  "const"
  "continue"
  "default"
  "defer"
  "else"
  "fallthrough"
  "for"
  "func"
  "go"
  "goto"
  "if"
  "import"
  "interface"
  "map"
  "package"
  "range"
  "return"
  "select"
  "struct"
  "switch"
  "type"
  "var"
] @keyword

[
  "!"
  "!="
  "%"
  "%="
  "&"
  "&&"
  "&="
  "&^"
  "&^="
  "*"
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
  ":="
  "<"
  "<-"
  "<<"
  "<<="
  "<="
  "="
  "=="
  ">"
  ">="
  ">>"
  ">>="
  "^"
  "^="
  "|"
  "|="
  "||"
  "~"
] @operator

[
  "("
  ")"
  "["
  "]"
  "{"
  "}"
] @punctuation.bracket

[
  ","
  "."
  ":"
  ";"
] @punctuation.delimiter
