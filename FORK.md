# Helix Fork

> edit this file to add sub-goals to Goals, and to mark items as completed.
> also write down the most important info regarding the fork here at the bottom

## Goals
- [x] File tree pane (on the left or right), supporting native helix keybinds (hjkl nav etc)
  - [x] Docked pane that stays open and shrinks the splits, with `position` and `width` options
  - [x] Helix keys: hjkl, gg/ge, ctrl-d/u, counts, `/` with n/N, ctrl-w movement, open in splits
  - [x] Mouse: click to open, scroll wheel
  - [ ] Create, rename and delete files from the tree (idea)
  - [ ] Pick up changes on disk by itself, and follow the current buffer (idea)
  - [ ] Remappable tree keys, resize with the mouse (idea)
- [ ] Integrated terminal pane with helix binds, and helix clipboard support
- [ ] ACP Support, start with claude only

## Notes
### File tree pane
- `space E` opens/closes it, `ctrl-w e` focuses it, `esc` goes back to the editor. All keys: `book/src/file-tree.md`.
- Config: `[editor.file-tree]` with `position = "left"` or `"right"` and `width = 30`. What it lists comes from `[editor.file-explorer]`, shared with the `space e` popup.
- Code: `helix-term/src/ui/file_tree.rs`. It's a field of `EditorView` (`ui/editor.rs`), not a compositor layer or a split: `EditorView::render` takes its columns off the area before the splits are laid out.
- Keys the tree doesn't bind go through the normal mode keymap, but only commands in `FILE_TREE_COMMANDS` (`ui/editor.rs`) run, so that nothing edits the unfocused document. New commands that should work from the tree go there.
- Tests: `helix-term/tests/test/file_tree.rs`, and unit tests in `file_tree.rs`.

### Building
- Set `HELIX_DISABLE_AUTO_GRAMMAR_BUILD=1` when running several cargo builds at once. Otherwise they fetch the same grammar repositories and can fail.
