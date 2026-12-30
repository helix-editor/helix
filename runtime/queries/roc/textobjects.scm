(anon_fun_expr
  body: (_) @function.inside) @function.around

(argument_patterns
  ((_) @parameter.inside . ","? @parameter.around) @parameter.around)

(function_type
  ((_) @parameter.inside . ","? @parameter.around) @parameter.around
  (#not-eq? @parameter.inside "->"))

(function_call_pnc_expr
  args: ((_) @parameter.inside . ","? @parameter.around) @parameter.around)

(apply_type_arg) @parameter.inside

[
  (alias_type_def)
  (opaque_type_def)
  (nominal_type_def)
] @class.inside @class.around

(record_field_expr) @entry.inside @entry.around
(record_field_type) @entry.inside @entry.around
(match_branch
  expr: (_) @entry.inside) @entry.around

(expect
  body: (_) @test.inside) @test.around

(line_comment) @comment.inside
(line_comment)+ @comment.around
(doc_comment) @comment.inside
(doc_comment)+ @comment.around
