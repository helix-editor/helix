# Adding Conceal Queries

Helix can replace ranges of text with shorter replacement text, for example to
show LaTeX commands as symbols. This is called conceal. The feature is off by
default. Enable it with `conceal = true` in the `[editor]` section of
`config.toml`, or set `conceal = true` for a single language in
`languages.toml`.

Conceal is driven by tree-sitter queries. Query files should be placed in
`runtime/queries/{language}/conceal.scm` when contributing to Helix. You may
place them under your local runtime directory (`~/.config/helix/runtime` on
Linux, for example) while testing. Run `cargo xtask query-check` to check that
the queries compile.

## Query syntax

A query captures the text to conceal with the `@conceal` capture and sets the
replacement text with the `conceal` property:

```tsq
((command_name) @conceal
 (#eq? @conceal "\\alpha")
 (#set! conceal "α"))
```

The node names depend on the grammar. Use `:tree-sitter-subtree` to inspect the
syntax tree under the cursor while writing queries.

The replacement text must not contain line breaks. An empty replacement hides
the matched text. Nodes that span multiple lines are skipped. If two captured ranges overlap, Helix
keeps the first range in document order (the longer range if they start at the
same position).

## Behavior

Conceal ranges are computed for the whole document after the idle timeout, so
the editor does not run tree-sitter on every keypress. Queries for injected
languages apply to the injected regions. Edits are applied to the existing
ranges until they are recomputed. Lines with a cursor are never concealed: all
text on those lines is shown normally.

The replacement text uses the `ui.virtual.conceal` theme scope. Like other
theme scopes, it falls back to `ui.virtual` when the more specific scope is not
defined.
