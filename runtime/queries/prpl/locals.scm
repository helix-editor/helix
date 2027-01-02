; Scopes
[
  (source_file)
  (function_declaration)
  (lambda_expression)
  (block)
  (for_statement)
  (while_statement)
  (match_statement)
] @local.scope

; Definitions
(function_declaration
  name: (identifier) @local.definition.function)

(parameter
  pattern: (identifier) @local.definition.variable.parameter)

(parameter
  name: (identifier) @local.definition.variable.parameter)

(let_statement
  pattern: (identifier) @local.definition.variable)

(const_declaration
  name: (identifier) @local.definition.constant)

; References
(identifier) @local.reference
