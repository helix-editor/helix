; Function definitions
(value_declaration
  pattern: (decl_left (identifier_pattern (identifier) @name))
  body: (anon_fun_expr)) @definition.function

; Type definitions
(alias_type_def
  name: (apply_type (concrete_type) @name)) @definition.type

(opaque_type_def
  name: (apply_type (concrete_type) @name)) @definition.type

(nominal_type_def
  name: (apply_type (concrete_type) @name)) @definition.type
