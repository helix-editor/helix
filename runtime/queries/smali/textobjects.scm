; The smali grammar has no single "body" node, so `inside` captures each
; statement/directive (statement granularity), `around` the whole construct.

; Methods: `maf` selects the whole method, `mif` the statement under cursor.
(method_definition
  (_) @function.inside) @function.around

; Classes: `mac` / `mic`.
(class_definition
  (_) @class.inside) @class.around

; Comments.
(comment)+ @comment.around
