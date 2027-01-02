; Fallback identifier (placed first because Helix resolves last match wins)
(identifier) @variable

; Comments
(doc_comment) @comment.line.documentation
(line_comment) @comment.line
(block_comment) @comment.block

; Decorators / attributes
(decorator
  "@" @attribute
  name: (identifier) @attribute)

; Keywords
[
  "test" "prove" "proof" "contract" "defer" "assert" "cap"
] @keyword
["use" "export"] @keyword.control.import
["type" "struct" "enum" "let"] @keyword.storage.type
["mut" "const" "extern"] @keyword.storage.modifier
["fn"] @keyword.function
["return" "yield" "exit"] @keyword.control.return
["if" "else" "match"] @keyword.control.conditional
["for" "while"] @keyword.control.repeat
(skip_statement) @keyword.control.repeat
(stop_statement) @keyword.control.repeat
["is" "or" "in" "as" "xor"] @keyword.operator

; Literals
(string_literal) @string
(string_content) @string
(escape_sequence) @constant.character.escape
(interpolation "{" @punctuation.special "}" @punctuation.special)
(integer_literal) @constant.numeric.integer
(hex_literal) @constant.numeric.integer
(binary_literal) @constant.numeric.integer
(octal_literal) @constant.numeric.integer
(float_literal) @constant.numeric.float
(decimal_literal) @constant.numeric.float
(unit_suffix) @type.builtin
(boolean_literal) @constant.builtin.boolean
(null_literal) @constant.builtin

; Types
(primitive_type) @type.builtin
(type_identifier) @type
(enum_variant name: (identifier) @type.enum.variant)

; Functions & calls
(function_declaration name: (identifier) @function)
(extern_declaration name: (identifier) @function)
(call_expression function: (primary_expression (identifier) @function))
(call_expression function: (field_expression field: (identifier) @function.method))

; Parameters, fields, bindings
(parameter pattern: (identifier) @variable.parameter)
(parameter name: (identifier) @variable.parameter)
(lambda_parameter pattern: (identifier) @variable.parameter)
(field_expression field: (identifier) @variable.other.member)
(record_field key: (identifier) @variable.other.member)
(record_type_field name: (identifier) @variable.other.member)
(const_declaration name: (identifier) @constant)
(use_declaration alias: (identifier) @namespace)

; Operators & punctuation
[
  "|>" "=>" "..." "..=" ".." "==" "!=" "<=" ">=" "&&" "||"
  "+=" "-=" "*=" "/=" "<<" ">>>" ">>" "+" "-" "*" "/" "%" "^"
  "=" "<" ">" "!" "~" "?" ":" "|" "&"
] @operator
["(" ")" "[" "]" "{" "}"] @punctuation.bracket
["," "."] @punctuation.delimiter
