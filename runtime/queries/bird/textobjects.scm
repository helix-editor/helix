(function_declaration body: (block) @function.inside) @function.around
(filter_declaration body: (block) @function.inside) @function.around

(protocol_declaration body: (block) @class.inside) @class.around
(template_declaration body: (block) @class.inside) @class.around

(comment) @comment.inside
(comment)+ @comment.around
