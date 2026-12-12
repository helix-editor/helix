; |md # Title|, |go fmt.Println()|, |||latex \frac{1}{2}|||
(label_codeblock
  (codeblock_language) @injection.language
  (codeblock_content) @injection.content)

; A code block without a language tag is Markdown
((label_codeblock
  .
  (codeblock_content) @injection.content)
  (#set! injection.language "markdown"))

([
  (comment)
  (block_comment)
] @injection.content
  (#set! injection.language "comment"))
