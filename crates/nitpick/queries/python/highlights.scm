(comment) @comment

[
  (string_start)
  (string_content)
  (string_end)
  (format_specifier)
  (type_conversion)
] @string

[
  (escape_sequence)
  (escape_interpolation)
] @string.escape

(interpolation
  [
    "{"
    "}"
  ] @punctuation.special)

(format_expression
  [
    "{"
    "}"
  ] @punctuation.special)

[
  (integer)
  (float)
] @number

[
  (true)
  (false)
] @boolean

[
  (none)
  (ellipsis)
] @constant.builtin

(decorator
  "@" @attribute)

(decorator
  (identifier) @attribute)

(decorator
  (attribute
    attribute: (identifier) @attribute))

(decorator
  (call
    function: (identifier) @attribute))

(decorator
  (call
    function: (attribute
      attribute: (identifier) @attribute)))

(function_definition
  name: (identifier) @function.definition)

(class_definition
  name: (identifier) @type)

(class_definition
  superclasses: (argument_list
    (identifier) @type))

(class_definition
  superclasses: (argument_list
    (attribute
      attribute: (identifier) @type)))

(type
  (identifier) @type)

(type
  (attribute
    attribute: (identifier) @type))

(generic_type
  (identifier) @type)

(member_type
  (identifier) @type)

(call
  function: (identifier) @variable.special
  (#eq? @variable.special "cls"))

(call
  function: (identifier) @type
  (#match? @type "^_*[A-Z]"))

(call
  function: (identifier) @type
  (#any-of? @type
    "bool" "bytearray" "bytes" "complex" "dict" "float" "frozenset" "int" "list" "object" "set"
    "str" "tuple" "type"))

(call
  function: (attribute
    attribute: (identifier) @type)
  (#match? @type "^_*[A-Z]"))

(call
  function: (identifier) @function)

(call
  function: (attribute
    attribute: (identifier) @function.method))

(attribute
  attribute: (identifier) @constant
  (#match? @constant "^_*[A-Z][A-Z0-9_]+$"))

(attribute
  attribute: (identifier) @type
  (#match? @type "^_*[A-Z]"))

(attribute
  attribute: (identifier) @property)

(keyword_argument
  name: (identifier) @property)

(keyword_pattern
  .
  (identifier) @property)

((identifier) @variable.special
  (#any-of? @variable.special "self" "cls"))

((identifier) @constant
  (#match? @constant "^_*[A-Z][A-Z0-9_]+$"))

((identifier) @type
  (#match? @type "^_*[A-Z]"))

((identifier) @type
  (#any-of? @type
    "bool" "bytearray" "bytes" "complex" "dict" "float" "frozenset" "int" "list" "object" "set"
    "str" "tuple"))

(identifier) @variable

[
  "and"
  "as"
  "assert"
  "async"
  "await"
  "break"
  "case"
  "class"
  "continue"
  "def"
  "del"
  "elif"
  "else"
  "except"
  "except*"
  "exec"
  "finally"
  "for"
  "from"
  "global"
  "if"
  "import"
  "in"
  "is"
  "is not"
  "lambda"
  "match"
  "nonlocal"
  "not"
  "not in"
  "or"
  "pass"
  "print"
  "raise"
  "return"
  "try"
  "type"
  "while"
  "with"
  "yield"
] @keyword

[
  "!="
  "%"
  "%="
  "&"
  "&="
  "*"
  "**"
  "**="
  "*="
  "+"
  "+="
  "-"
  "-="
  "->"
  "/"
  "//"
  "//="
  "/="
  ":="
  "<"
  "<<"
  "<<="
  "<="
  "<>"
  "="
  "=="
  ">"
  ">="
  ">>"
  ">>="
  "@"
  "@="
  "^"
  "^="
  "|"
  "|="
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
