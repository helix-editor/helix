# Helix Fork

> edit this file to add sub-goals to Goals, and to mark items as completed.
> also write down the most important info regarding the fork here at the bottom

## Goals
- [x] File tree pane (on the left or right), supporting native helix keybinds (hjkl nav etc)
  - [x] Docked pane that stays open and shrinks the splits, with `position` and `width` options
  - [x] Edit it like dired: the listing is a real buffer with normal/insert/select mode, multicursor, search, registers, undo
  - [x] Rename, move, copy, create and delete files by editing the text, applied on `:w` after a confirmation
  - [x] Mouse: click to place the cursor, double click to open, scroll wheel
  - [ ] Move deleted files to the trash instead (idea)
  - [ ] Pick up changes on disk by itself, and follow the current buffer (idea)
  - [ ] Resize with the mouse (idea)
- [ ] Integrated terminal pane with helix binds, and helix clipboard support
- [ ] ACP Support, start with claude only

## Notes
### File tree pane
- `space E` opens/closes it, `ctrl-w e` focuses it, `enter` opens a file or directory, `-` goes to the directory above. Everything else is normal Helix. `:w` lists the changes and asks (`y`/`n`). Docs: `book/src/file-tree.md`.
- Deleting is permanent, there is no trash.
- Config: `[editor.file-tree]` with `position = "left"` or `"right"` and `width = 30`. What it lists comes from `[editor.file-explorer]`, shared with the `space e` popup.
- The listing is a `Document` without a path (`Document::file_tree`) in a view that is docked in `helix-view/src/tree.rs`. `Tree::views()` includes the dock, `Tree::traverse()` only the splits. Code that goes through all documents usually has to skip `is_file_tree()`.
- Code in `helix-term/src/ui/file_tree/`: `listing.rs` traces lines back to files through the undo history and turns the difference into operations, `apply.rs` checks and makes them (through a temporary `.helix-file-tree-*` directory in the root, so that it can roll back), `confirm.rs` is the popup, `mod.rs` ties it to the editor. `EditorView` calls `FileTree::sync` around every event.
- If Helix is killed while it makes the changes, what it was working on is in that `.helix-file-tree-*` directory.
- Tests: unit tests in `listing.rs` and `apply.rs`, and `helix-term/tests/file_tree.rs`. That is a binary of its own because the tests change the working directory.

### Building
- Set `HELIX_DISABLE_AUTO_GRAMMAR_BUILD=1` when running several cargo builds at once. Otherwise they fetch the same grammar repositories and can fail.
