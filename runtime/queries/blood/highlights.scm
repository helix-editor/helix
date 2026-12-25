; Identifiers are contextual in Blood. More specific roles below take precedence.
[
  (identifier)
  (raw_identifier)
] @variable

(shebang) @comment
(line_comment) @comment.line
(doc_comment) @comment.line.documentation

[
  (string)
  (raw_string)
  (block_string)
  (bytes_string)
  (c_string)
] @string

(char) @constant.character
(number) @constant.numeric
(boolean) @constant.builtin.boolean

[
  (escape_sequence)
  (string_dollar)
] @constant.character.escape

[
  "namespace"
  "impl"
  "for"
  "test"
  "prop"
  "where"
  "requires"
  "ensures"
  "from"
  (quote_open)
] @keyword

[
  "struct"
  "enum"
  "trait"
  "type"
  "service"
  "layer"
  "bundle"
  "let"
] @keyword.storage.type

[
  (visibility)
  "const"
  "shareable"
  "extern"
  "default"
  "linear"
  "dyn"
  "mut"
  "move"
  "view"
] @keyword.storage.modifier

"fn" @keyword.function
["as" "is" "in"] @keyword.operator
["if" "else" "match"] @keyword.control.conditional
["loop" "while"] @keyword.control.repeat
(for_expr "for" @keyword.control.repeat)
(comprehension "for" @keyword.control.repeat)
["continue" "return" "break"] @keyword.control.return
["try" "catch" "fail"] @keyword.control.exception

[
  "needs"
  "fails"
  "provide"
  "assert"
  "defer"
  "errdefer"
  "scope"
  "fork"
  "all"
  "race"
  "race_ok"
  "with_timeout"
] @keyword.control

(self) @variable.builtin
[(scalar_type) (self_type)] @type.builtin

(namespace_item [(identifier) (raw_identifier)] @namespace)

(struct_item name: [(identifier) (raw_identifier)] @type)
(enum_item name: [(identifier) (raw_identifier)] @type.enum)
(trait_item name: [(identifier) (raw_identifier)] @type)
(type_item name: [(identifier) (raw_identifier)] @type)
(service_item name: [(identifier) (raw_identifier)] @type)
(layer_item name: [(identifier) (raw_identifier)] @type)
(bundle_item name: [(identifier) (raw_identifier)] @type)
(type_parameter name: [(identifier) (raw_identifier)] @type.parameter)
(type_segment [(identifier) (raw_identifier)] @type)
((type_segment (identifier) @type.builtin)
 (#any-of? @type.builtin "simd" "buf"))

; Effect clauses use paths rather than type nodes.
(needs_clause (brace_list [(identifier) (raw_identifier)] @type))
(fails_clause
  [
    (brace_list [(identifier) (raw_identifier)] @type)
    (path (path_segment name: [(identifier) (raw_identifier)] @type))
  ])

(const_item name: [(identifier) (raw_identifier)] @constant)
(parameter name: [(identifier) (raw_identifier)] @variable.parameter)
(closure_parameter name: [(identifier) (raw_identifier)] @variable.parameter)
(closure_type_parameter name: [(identifier) (raw_identifier)] @variable.parameter)
(block_params name: [(identifier) (raw_identifier)] @variable.parameter)

(field name: [(identifier) (raw_identifier)] @variable.other.member)
(field_initializer name: [(identifier) (raw_identifier)] @variable.other.member)
(member_expr property: [(identifier) (raw_identifier) (tuple_index)] @variable.other.member)
(applied_member_expr property: [(identifier) (raw_identifier) (tuple_index)] @variable.other.member)

; Plain dotted paths can name namespaces or values; only specialize the
; last segment when the enclosing node identifies its role.
(fn_item name: [(identifier) (raw_identifier)] @function)
(call_expr
  function: (primary (path (path_segment name: [(identifier) (raw_identifier)] @function) .)))
(generic_call_expr
  function: (primary (path (path_segment name: [(identifier) (raw_identifier)] @function) .)))
(call_expr
  function: [
    (member_expr property: [(identifier) (raw_identifier)] @function.method)
    (applied_member_expr property: [(identifier) (raw_identifier)] @function.method)
  ])
(generic_call_expr
  function: [
    (member_expr property: [(identifier) (raw_identifier)] @function.method)
    (applied_member_expr property: [(identifier) (raw_identifier)] @function.method)
  ])

(construct_expr (path (path_segment name: [(identifier) (raw_identifier)] @constructor) .))
(construct_expr (member_expr property: [(identifier) (raw_identifier)] @constructor))
(construct_expr (applied_member_expr property: [(identifier) (raw_identifier)] @constructor))
(construct_expr
  (applied_head
    (primary (path (path_segment name: [(identifier) (raw_identifier)] @constructor) .))))
(manifest_item ["Package" "Workspace"] @constructor)
(variant name: [(identifier) (raw_identifier)] @type.enum.variant)
(implicit_variant [(identifier) (raw_identifier) (tuple_index)] @type.enum.variant)

(attribute ["@" (identifier) (raw_identifier)] @attribute)
(pin) @attribute
(dollar_hole "$" @punctuation.special)

[
  "+" "-" "*" "/" "%"
  "&" "|" "^" "!" "~"
  ".." "..=" "..."
  "->" "=>"
  "==" "!=" "<=" ">=" "<" ">"
  "<<" ">>" "&&" "||" "??"
  "+=" "-=" "*=" "/=" "%=" "&=" "|=" "^=" "<<=" ">>="
  "=" "?"
] @operator

["(" ")" "[" "]" "{" "}"] @punctuation.bracket
["," ";" ":" "::" "."] @punctuation.delimiter
(type_parameters ["<" ">"] @punctuation.bracket)
(type_arguments ["<" ">"] @punctuation.bracket)
(closure "|" @punctuation.bracket)
(pipe_closure_type ["|" "||"] @punctuation.bracket)

; The opening `${` has no queryable node in this grammar.
(interpolation_name) @embedded
(interpolation_expression
  "}" @punctuation.special) @embedded
