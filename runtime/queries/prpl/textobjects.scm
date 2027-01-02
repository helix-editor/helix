(function_declaration
  body: (block) @function.inside) @function.around

(lambda_expression
  body: (_) @function.inside) @function.around

(struct_declaration
  body: (record_type) @class.inside) @class.around

(enum_declaration) @class.around

(test_declaration
  body: (block) @test.inside) @test.around

(parameter) @parameter.inside

(line_comment) @comment.around
(block_comment) @comment.around
(doc_comment) @comment.around
