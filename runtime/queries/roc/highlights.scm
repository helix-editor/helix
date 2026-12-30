; Broad string captures precede identifiers so interpolated names keep their
; variable face when later captures override strings.
(string) @string
(multiline_string) @string
(const_pattern (string_pattern_capture)) @string
(char) @constant.character

(identifier) @variable
(concrete_type) @type
(module) @namespace

; Parameters and bindings
(argument_patterns (identifier_pattern (identifier) @variable.parameter))
(argument_patterns (_ (identifier_pattern (identifier) @variable.parameter)))
(argument_patterns (_ (_ (identifier_pattern (identifier) @variable.parameter))))
(argument_patterns (_ (_ (_ (identifier_pattern (identifier) @variable.parameter)))))
(argument_patterns (_ (_ (_ (_ (identifier_pattern (identifier) @variable.parameter))))))
(argument_patterns (_ (_ (_ (_ (_ (identifier_pattern (identifier) @variable.parameter)))))))
(spread_pattern (identifier) @variable.parameter)
(match_branch pattern: (_ (identifier_pattern (identifier) @variable.parameter)))
(tag_pattern
  (_)*
  (identifier_pattern (identifier) @variable.parameter))

; Identifier patterns introduce bindings. Plain value declarations are
; overridden back to variables below; function declarations are overridden by
; the later, higher-priority function rules.
(identifier_pattern (identifier) @variable.parameter)

(field_name) @variable.other.member
(field_access_expr (identifier) @variable.other.member)
(variable_expr (module) (identifier) @variable.other.member)
(record_field_pattern (_ (identifier) @variable))
(record_field_type (field_name) @variable.other.member)

; Types
(inferred) @type.builtin
(bound_variable) @type.parameter
(tag_type name: (tag_name) @type.enum.variant)

((concrete_type) @type.builtin
  (#match? @type.builtin "^(Dec|F(32|64))$"))
((concrete_type) @type.builtin
  (#match? @type.builtin "^[IU](8|16|32|64|128)$"))
((concrete_type) @type.builtin
  (#match? @type.builtin "^(Bool|Box|Dec|Decode|Dict|Encode|Hash|Inspect|Int|List|Num|Result|Set|Str|Try)$"))

(alias_type_def name: (apply_type (concrete_type) @type))
(opaque_type_def name: (apply_type (concrete_type) @type))
(nominal_type_def name: (apply_type (concrete_type) @type))

; Packages, imports, headers
(package_uri) @string.special.url
(import_expr exposing: (exposes_list (ident (identifier) @variable)))
(import_expr exposing: (exposes_list (ident (module) @namespace)))
(module_header (module_exposes (ident (identifier) @variable)))
(module_header (module_exposes (ident (module) @namespace)))
(qualified_exposed_name (identifier) @variable)
(qualified_exposed_name (module) @namespace)
(renamed_exposed_item (identifier) @variable)
(renamed_exposed_item (module) @namespace)
(wildcard_exposed_item (module) @namespace)
(wildcard_exposed_item ".*" @operator)
(app_header (packages_list (platform_ref (identifier) @namespace)))
(app_header (packages_list (package_ref (identifier) @namespace)))
(import_ident (identifier) @namespace)
(import_path (identifier) @namespace)
(app_header (provides_list (identifier) @variable))

; Punctuation
[
  ","
  ":"
] @punctuation.delimiter

(arrow) @punctuation.delimiter

[
  "("
  ")"
  "{"
  "}"
  "["
  "]"
] @punctuation.bracket

(interpolation_char
  "${" @punctuation.special
  "}" @punctuation.special)

(string_pattern_capture
  "${" @punctuation.special
  "}" @punctuation.special)

(nominal_methods
  ".{" @punctuation.bracket
  "}" @punctuation.bracket)

; Operators
[
  "="
  "."
  "&"
  ".."
  "!"
  "*"
  "-"
  "^"
  (operator)
] @operator

(fat_arrow) @operator
(bin_op_expr (operator "->") @operator)
(alias_type_def ":" @operator)
(opaque_type_def (double_colon) @operator)
(nominal_type_def (colon_equals) @operator)
(value_declaration "=" @operator)
(disjunct_pattern "|" @operator)

(wildcard_pattern) @variable.builtin

; Keywords
"return" @keyword.control.return
(try_operator) @keyword.control.return

[
  "for"
  "while"
] @keyword.control.repeat

"import" @keyword.control.import
"crash" @keyword.control.exception
(todo_expr) @keyword.control.exception

[
  "else"
  "if"
  "match"
] @keyword.control.conditional

[
  "app"
  "as"
  (break_expr)
  "expect"
  "exposing"
  "exposes"
  "hosted"
  "in"
  "module"
  "package"
  "packages"
  "platform"
  "provides"
  "requires"
  "targets"
  "to"
  "var"
  "where"
] @keyword.control

"dbg" @function.builtin

; Value and function declarations
(annotation_type_def name: (annotation_pre_colon (identifier) @variable))
(value_declaration pattern: (decl_left (identifier_pattern (identifier) @variable)))
(value_declaration pattern: (decl_left (tuple_pattern (identifier_pattern (identifier) @variable))))
(value_declaration pattern: (decl_left (tag_pattern args: (identifier_pattern (identifier) @variable))))
(value_declaration pattern: (decl_left (nominal_constructor_pattern (identifier_pattern (identifier) @variable))))
(var_declaration name: (identifier) @variable)

(value_declaration
  pattern: (decl_left (identifier_pattern (identifier) @function))
  body: (anon_fun_expr))
(value_declaration
  pattern: (decl_left (identifier_pattern (identifier) @function))
  body: (function_call_pnc_expr caller: (anon_fun_expr)))
(value_declaration
  pattern: (decl_left (identifier_pattern (identifier) @function))
  body: (bin_op_expr part: (function_call_pnc_expr caller: (anon_fun_expr))))
(function_call_pnc_expr caller: (variable_expr (identifier) @function))
(function_call_pnc_expr caller: (field_access_expr (identifier) @function .))
(bin_op_expr (operator "->") (variable_expr (identifier) @function))

(inferred_associated_annotation
  name: (annotation_pre_colon (identifier) @variable))

((inferred_associated_annotation
  name: (annotation_pre_colon (identifier) @function))
  (#match? @function "^(is_eq|to_hash|parser_for|encoder_for|map|map!)$"))

(annotation_type_def
  name: (annotation_pre_colon (identifier) @function)
  (function_type))
(annotation_type_def
  name: (annotation_pre_colon (identifier) @function)
  (where_implements type: (function_type)))

(static_dispatch_target (identifier) @function.method)

; An explicit same-name definition wins over a possible derived method.
((nominal_methods
  (inferred_associated_annotation
    name: (annotation_pre_colon (identifier) @variable))
  . [(line_comment) (doc_comment)]*
  . (value_declaration
      pattern: (decl_left (identifier_pattern (identifier) @_definition))))
  (#eq? @variable @_definition))

; Tags and constructors
(tag (identifier) @constructor)
(nominal_constructor_expr (tag (identifier) @type))
(nominal_constructor_pattern (tag (identifier) @type))

; Literals & constants
(number_with_suffix) @constant.numeric
(float) @constant.numeric.float

((number_with_suffix) @constant.numeric.float
  (#match? @constant.numeric.float "^[+-]?[0-9][0-9_]*(\\.[0-9]|[eE])"))

[
  (int)
  (xint)
] @constant.numeric.integer

((number_with_suffix) @constant.numeric.integer
  (#not-match? @constant.numeric.integer "^[+-]?[0-9][0-9_]*(\\.[0-9]|[eE])"))

(escape_char) @constant.character.escape

[
  (literal_type_suffix)
  (record_builder_suffix)
] @type

(tag_expr
  (tag (module) @namespace "." (identifier) @constant.builtin.boolean)
  (#eq? @namespace "Bool")
  (#any-of? @constant.builtin.boolean "True" "False"))

; Comments
(line_comment) @comment.line
(doc_comment) @comment.line.documentation

(anon_fun_expr "|" @punctuation.bracket)
