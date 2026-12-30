; Comments
(comment) @comment.line

(block_comment) @comment.block

; Identifiers (generic fallback placed before keyword rules)
(ident) @variable

; Keywords (field names and section kinds)
(variable
  name: (ident) @keyword)

(section
  kind: (ident) @keyword)

; Filter scope constants
(filter_ident) @constant.builtin

; Strings
(string) @string

(escape_sequence) @constant.character.escape

(interpolation
  "%{" @punctuation.special
  (interpolation_content)? @variable
  "}%" @punctuation.special)

; Numbers
(int) @constant.numeric.integer

; Booleans
(bool) @constant.builtin.boolean

; Operators
[
  (relop)
  (pfxop)
  (envop)
  "&"
  "|"
] @operator

; Punctuation
[
  "{"
  "}"
  "["
  "]"
  "("
  ")"
] @punctuation.bracket

":" @punctuation.delimiter
