; Scopes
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

  (if_statement)
  (iftype_statement)
  (elseif_block)
  (elseiftype_block)
  (else_block)
  (then_block)
  (for_statement)
  (while_statement)
  (try_statement)
  (with_statement)
  (repeat_statement)
  (recover_statement)
  (match_statement)
  (case_statement)
  (parenthesized_expression)
  (tuple_expression)

  (array_literal)
  (object_literal)
] @local.scope

; Definitions

(field
  name: (identifier) @definition.field)

(use_statement
  (identifier) @definition.import)

(constructor
  (identifier) @definition.method)

(method
  (identifier) @definition.method)

(behavior
  (identifier) @definition.method)

(actor_definition
  (identifier) @definition.type)

(type_alias
  (identifier) @definition.type)

(class_definition
  (identifier) @definition.type)

(primitive_definition
  (identifier) @definition.type)

(interface_definition
  (identifier) @definition.type)

(trait_definition
  (identifier) @definition.type)

(struct_definition
  (identifier) @definition.type)

(variable_declaration (identifier) @local.definition.variable)
(with_elem (identifier) @local.definition.variable)
(for_statement (tuple_expression (identifier) @local.definition.variable))
(for_statement (identifier) @local.definition.variable)
(parameter
  name: (identifier) @local.definition.variable.parameter)

(lambda_parameter name: (identifier) @local.definition.variable.parameter)

; only lower case identifiers are references
(
  (identifier) @local.reference
  (#match? @local.reference "^[a-z_][a-zA-Z_]*")
)
