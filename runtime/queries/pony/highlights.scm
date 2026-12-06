; Comments
(line_comment) @comment.line
(block_comment) @comment.block

(character) @constant.character
(escape_sequence) @constant.character.escape
(number) @constant.numeric.integer
(float) @constant.numeric.float
(boolean) @constant.builtin.boolean

; strings and docstrings

(string) @string

(source_file (string) @string.special)
(actor_definition (string) @string.special)
(class_definition (string) @string.special)
(primitive_definition (string) @string.special)
(interface_definition (string) @string.special)
(trait_definition (string) @string.special)
(struct_definition (string) @string.special)
(type_alias (string) @string.special)
(field (string) @string.special)

(constructor
  [
   (string) @string.special
   (block . (string) @string.special)
  ])

(method
  [
   (string) @string.special
   (block . (string) @string.special)
  ])

(behavior
  [
   (string) @string.special
   (block . (string) @string.special)
  ])

(this) @variable.builtin
(location) @preproc

; Fields
(field name: (identifier) @variable.other.field)

; Includes
[
  "use"
] @keyword.control.import

; Keywords
[
  "consume"
  "recover"
  "end"
  "where"
  "with"
] @keyword

[
  "type"
  "actor"
  "class"
  "primitive"
  "interface"
  "trait"
  "struct"
  "object"
] @keyword.storage.type

[
  "embed"
  "let"
  "var"
] @keyword.storage

[
  "fun"
  "be"
  "new"
] @keyword.function

[
  "in"
  "is"
] @keyword.operator

[
  "return"
  "break"
  "continue"
  (error)
  (compile_error)
  (compile_intrinsic)
] @keyword.control.return

; Qualifiers

[
  "iso"
  "trn"
  "ref"
  "val"
  "box"
  "tag"
  "#read"
  "#send"
  "#share"
  "#alias"
  "#any"
] @type.qualifier

; Conditionals

[
  "if"
  "ifdef"
  "iftype"
  "then"
  "else"
  "elseif"
  "match"
] @keyword.control.conditional

(if_statement "end" @keyword.control.conditional)

(iftype_statement "end" @keyword.control.conditional)

(match_statement "end" @keyword.control.conditional)

; Repeats

[
  "repeat"
  "while"
  "for"
  "continue"
  "do"
  "break"
  "until"
] @keyword.control.repeat

(do_block "end" @keyword.control.repeat)

(repeat_statement "end" @keyword.control.repeat)

; Exceptions

[
  "try"
  (error)
  "compile_error"
] @keyword.control.exception

(try_statement "end" @keyword.control.exception)

; Operators

(unary_expression
  operator: ["not" "addressof" "digestof"] @keyword.operator)

(binary_expression
  operator: ["and" "or" "xor" "is" "isnt"] @keyword.operator)

[
  "="
  "?"
  "|"
  "&"
  "-~"
  "+"
  "-"
  "*"
  "/"
  "%"
  "%%"
  "<<"
  ">>"
  "=="
  "!="
  ">"
  ">="
  "<="
  "<"
  "+~"
  "-~"
  "*~"
  "/~"
  "%~"
  "%%~"
  "<<~"
  ">>~"
  "==~"
  "!=~"
  ">~"
  ">=~"
  "<=~"
  "<~"
  "+?"
  "-?"
  "*?"
  "/?"
  "%?"
  "%%?"
  "<:"
] @operator



; Attributes

(annotation) @attribute

; Constructors

(constructor "new" @constructor (identifier) @constructor)

; Methods

(method (identifier) @function.method)

(behavior (identifier) @function.method)

(ffi_method (identifier) @function.method)

((ffi_method (string) @string.special))

(call_expression
  callee:
    [
      (identifier) @function.method
      (ffi_identifier (identifier) @function.method)
      (member_expression "." (identifier) @function.method)
    ])

; Parameters

(parameter name: (identifier) @variable.parameter)
(lambda_parameter name: (identifier) @variable.parameter)

(variable_declaration (identifier) @variable)
(with_elem (identifier) @variable)
(for_statement (tuple_expression (identifier) @variable))
(for_statement (identifier) @variable)

; Types

(type_alias (identifier) @type.definition)

(base_type name: (identifier) @type)

(generic_parameter (identifier) @type)

(lambda_type (identifier)? @function.method)

((identifier) @type
  (#match? @type "^_*[A-Z][a-zA-Z0-9_]*$"))



; Punctuation

[ "{" "}" ] @punctuation.bracket

[ "[" "]" ] @punctuation.bracket

[ "(" ")" ] @punctuation.bracket

[
  "."
  ","
  ";"
  ":"
  "~"
  ".>"
  "->"
  "=>"
] @punctuation.delimiter

[
  "@"
  "!"
  "^"
  "..."
] @punctuation.special



; Errors

(ERROR) @error
