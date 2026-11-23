[
  (block)
  (tree_body)
  (kind_body)
  (match_block)
  (import_list)
  (list)
  (map)
  (arguments)
  (parameters)
  (lambda_parameters)
  (parameter_types)
  (type_arguments)
] @indent

[
  "}"
  "]"
  ")"
] @outdent

; Triple-quoted strings span lines and their whitespace is content.
[
  (string)
  (raw_string)
  (block_comment)
] @opaque
