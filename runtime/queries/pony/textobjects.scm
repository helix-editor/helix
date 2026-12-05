;; Queries for helix to select textobjects: https://docs.helix-editor.com/usage.html#textobjects
;;  function.inside
;; function.around
;; class.inside
;; class.around
;; test.inside
;; test.around
;; parameter.inside
;; comment.inside
;; comment.around

;; Queries for navigating using textobjects

[
  (line_comment)
  (block_comment)
] @comment.inside

(line_comment)+ @comment.around
(block_comment) @comment.around

(class_definition (members)? @class.inside) @class.around
(actor_definition (members)? @class.inside) @class.around
(primitive_definition (members)? @class.inside) @class.around
(interface_definition (members)? @class.inside) @class.around
(trait_definition (members)? @class.inside) @class.around
(struct_definition (members)? @class.inside) @class.around
(object_literal (members)? @class.inside) @class.around

(method
  (block)? @function.inside
) @function.around
(behavior
  (block)? @function.inside
) @function.around
(constructor
  (block)? @function.inside
) @function.around
(lambda_expression
  (block)? @function.inside
) @function.around

(parameters
  ((_) @parameter.inside . ","? @parameter.around) @parameter.around
)
(lambda_parameters
  ((_) @parameter.inside . ","? @parameter.around) @parameter.around
)
(type_args
  ((_) @parameter.inside . ","? @parameter.around) @parameter.around
)
(generic_parameters
  ((_) @parameter.inside . ","? @parameter.around) @parameter.around
)
(arguments
  positional: (((_) @parameter.inside . ","? @parameter.around)? @parameter.around)
)
(named_arguments ((_) @parameter.inside . ","? @parameter.around)? @parameter.around)
