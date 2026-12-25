[
  (block)
  (parameters)
  (type_parameters)
  (type_arguments)
  (brace_list)
  (list_expr)
  (repeat_expr)
  (unit)
  (tuple_expr)
  (tuple_type)
  (slice_type)
  (array_type)
  (match_expr)
  (construct_expr)
  (manifest_item)
  (call_expr)
  (generic_call_expr)
  (index_expr)
  (struct_item)
  (enum_item)
  (service_item)
  (trait_item)
  (all_expr)
  (race_expr)
  (interpolation_expression)
] @indent

; These delimiters belong directly to the enclosing construct, not a body node.
(impl_item "{") @indent
(layer_item "{") @indent
(variant ["{" "("]) @indent
(try_expr "catch" "{") @indent
(catch_expr "catch" "{") @indent
(continue_expr "(") @indent
(attribute "(") @indent
(fn_type "(") @indent
(closure_type "(") @indent

; The parent covers both the inline list and the following block. Cancel
; the block's own scope so `} {` or `) {` does not indent the body twice.
(provide_expr "{" body: (block) @outdent) @indent
(test_item "provide" "{" body: (block) @outdent) @indent
(loop_expr "(" body: (block) @outdent) @indent

["}" "]" ")"] @outdent
; A comparison operator does not close an indentation scope.
(type_parameters ">" @outdent)
(type_arguments ">" @outdent)

[(raw_string) (block_string)] @opaque
