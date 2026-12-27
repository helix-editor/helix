[
  (class_definition)
  (method_definition)
  (expression)
  (list)
  (body)
  (parameters)
  (annotation_directive)
  (subannotation_directive)
  (annotation_value)
  (packed_switch_directive)
  (sparse_switch_directive)
  (array_data_directive)
  (catch_directive)
] @rainbow.scope

[
  "{"
  "}"
  "("
  ")"
  "["
  ; No "]" token exists in the smali grammar: array descriptors are
  ; written "[I" / "[Ljava/lang/String;" with no closing bracket.
] @rainbow.bracket
