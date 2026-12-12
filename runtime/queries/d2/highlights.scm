(identifier) @variable

((identifier) @variable.builtin
  (#eq? @variable.builtin "_"))

((identifier) @keyword
  (#any-of? @keyword
    "3d" "animated" "bold" "border-radius" "class" "classes" "constraint" "d2-config" "d2-legend"
    "direction" "double-border" "fill" "fill-pattern" "filled" "font" "font-color" "font-size"
    "grid-columns" "grid-gap" "grid-rows" "height" "horizontal-gap" "icon" "italic" "label" "layers"
    "left" "level" "link" "multiple" "near" "opacity" "scenarios" "shadow" "shape"
    "source-arrowhead" "steps" "stroke" "stroke-dash" "stroke-width" "style" "target-arrowhead"
    "text-transform" "tooltip" "top" "underline" "vars" "vertical-gap" "width"))

(method_declaration
  (identifier) @function.method)

(argument_name) @variable.parameter

(argument_type) @type

[
  (label)
  (label_codeblock)
  (label_array)
] @string

((label) @constant.builtin
  (#any-of? @constant.builtin "null" "Null" "NULL"))

((label) @keyword
  (#any-of? @keyword "suspend" "unsuspend"))

((label) @constant.builtin
  (#any-of? @constant.builtin
    "top-left" "top-center" "top-right" "center-left" "center-right" "bottom-left" "bottom-center"
    "bottom-right" "outside-top-left" "outside-top-center" "outside-top-right" "outside-left-center"
    "outside-right-center" "outside-bottom-left" "outside-bottom-center" "outside-bottom-right"))

((label_array) @constant.builtin
  (#any-of? @constant.builtin
    "primary_key" "PK" "foreign_key" "FK" "unique" "UNQ" "NULL" "NOT NULL"))

(escape) @constant.character.escape

(integer) @constant.numeric.integer

(float) @constant.numeric.float

(boolean) @constant.builtin.boolean

(import) @string.special.path

[
  "@"
  "...@"
] @keyword.control.import

[
  (glob)
  (recursive_glob)
  (global_glob)
] @operator

[
  (glob_filter)
  (inverse_glob_filter)
  (visibility_mark)
] @keyword.storage.modifier

(connection) @operator

(connection_identifier) @variable.other.member

[
  "["
  "]"
  "("
  ")"
  "{"
  "}"
  "|"
  "||"
  "|||"
  "|`"
  "`|"
] @punctuation.bracket

[
  "."
  ","
  ":"
  ";"
] @punctuation.delimiter

[
  "$"
  "...$"
] @punctuation.special

(variable
  [
    "{"
    "}"
  ] @punctuation.special)

(spread_variable
  [
    "{"
    "}"
  ] @punctuation.special)

(comment) @comment.line

(block_comment) @comment.block
