; Scopes
[
  (file)
  (body_expression)
  (expr_body)
  (anon_fun_expr)
  (match_branch)
  (for_expr)
  (while_expr)
  (expect)
  (nominal_methods)
] @local.scope

; Definitions
(argument_patterns (identifier_pattern (identifier) @local.definition.variable.parameter))
(argument_patterns (_ (identifier_pattern (identifier) @local.definition.variable.parameter)))
(argument_patterns (_ (_ (identifier_pattern (identifier) @local.definition.variable.parameter))))
(argument_patterns (_ (_ (_ (identifier_pattern (identifier) @local.definition.variable.parameter)))))
(argument_patterns (_ (_ (_ (_ (identifier_pattern (identifier) @local.definition.variable.parameter))))))
(argument_patterns (_ (_ (_ (_ (_ (identifier_pattern (identifier) @local.definition.variable.parameter)))))))

(value_declaration
  pattern: (decl_left (identifier_pattern (identifier) @local.definition.variable)))

(value_declaration
  pattern: (decl_left (identifier_pattern (identifier) @local.definition.function))
  body: (anon_fun_expr))

(var_declaration
  name: (identifier) @local.definition.variable)

(for_expr
  pattern: (identifier_pattern (identifier) @local.definition.variable))

(match_branch
  pattern: (_ (identifier_pattern (identifier) @local.definition.variable)))

(spread_pattern
  (identifier) @local.definition.variable)

; References
(identifier) @local.reference

; Discard captures for non-local field names, module members, and tag names
(field_name) @_
(field_access_expr (identifier) @_)
(variable_expr (module) (identifier) @_)
(tag (identifier) @_)
