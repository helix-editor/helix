[
  (use_statement)
  (actor_definition)
  (class_definition)
  (primitive_definition)
  (interface_definition)
  (trait_definition)
  (struct_definition)

  (constructor)
  (method)
  (behavior)

  (parameters)

  (if_block)
  (then_block)
  (elseif_block)
  (else_block)
  (iftype_statement)
  (elseiftype_block)
  (do_block)
  (match_statement)
  (parenthesized_expression)
  (tuple_expression)

  (array_literal)
  (object_literal)
] @indent

(try_statement (block) @indent)

(repeat_statement (block) @indent)

(recover_statement (block) @indent)

(return_statement (block) @indent)

(continue_statement (block) @indent)

(break_statement (block) @indent)

[
  "end"
  "}"
  "]"
  ")"
  "|"
] @outdent

[ "{" "}" ] @branch

[ "[" "]" ] @branch

[ "(" ")" ] @branch

[
  (ERROR)
  (string)
  (line_comment)
  (block_comment)
] @auto

; queries for helix to do automatic indentation upon hitting enter

(case_statement (block) @indent)
; ffi_call and call
(arguments positional: (_) @indent)
(named_arguments) @indent
(assignment_expression (block) @indent)

[
  (parameters)
  (object_literal)
  ("if")
] @extend
(lambda_parameters (_) @extend)
