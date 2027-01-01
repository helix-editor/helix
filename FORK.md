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

How changes are worked out and made:
- A line keeps its file if most of its name survived the edit, or its line break did. Otherwise, a line with the text of a missing or yanked entry is a move or copy, and N lines replaced by N others are renames. Anything else is a delete and a create.
- Order on the disk: make copies in the temporary directory, move everything that is moved or deleted in there (deepest first), put things in their new places (top first), then really delete. That is why swaps and chains work, and why a failure can be rolled back: nothing is deleted before everything else succeeded.
- After applying, the pane gets a new document, so undo can't go back to a listing that no longer matches the disk.

Why it is like this:
- The popup has no default answer and Enter does nothing, so that a habit can't delete files. Before applying, the changes are checked again and compared with what was shown.
- Deletion is permanent to keep the first version simple. Using the system trash hasn't been tried or looked into. The popup warns about it.
- `:wa`, `:qa` and auto-save never apply changes, as only the popup may do that.

Limits: copies and moves are only recognized for lines yanked or deleted in the pane, a directory with pending edits can't be collapsed, moving to another file system fails and rolls back, and big copies block the editor.

### Building
- Set `HELIX_DISABLE_AUTO_GRAMMAR_BUILD=1` when running several cargo builds at once. Otherwise they fetch the same grammar repositories and can fail.
- `cargo integration-test` runs two binaries: `integration` and `file_tree`. Plain `cargo test --workspace` runs neither.
- Clippy is clean without features. With `--features integration` it also reports older problems in the upstream test helpers.

### Lessons
- **A pane should be a real view and document.** The first file tree had its own key handling, and every Helix feature had to be rebuilt or blocked. As a docked view it got modes, multicursor, search and undo for free. Probably the right start for the terminal pane too: the dock in `tree.rs` holds only one view so far, so a second pane needs that extended.
- **Popups that ask something must open synchronously.** `cx.jobs.callback` runs later, so keys typed right after `:w` went to the pane instead of the popup. Typable commands can use `cx.jobs.after_event`, static commands `cx.callback`.
- **Undo history is a good place to hang extra state.** `History::revision` gives the parent and the changes of a revision, so state per revision survives undo and redo. Only committed changes are in there: in insert mode they aren't yet.
- **A document without a path is treated as a scratch buffer** by the buffer picker, bufferline, `gn`/`gp`, `:bca`, `:wa`, `:reload-all` and more. Each needs a check if a pane's document shouldn't show up there.
- **Last-view checks** have to count `Tree::traverse()`, not `views()`, or a docked pane keeps `:q` from noticing that it closes the last split.
- **Integration tests:** they end with `:q!`, so a test that leaves splits or a focused pane open has to quit with `:qa!` itself. The working directory is shared by all tests in a binary. Searches use smart case, so `/README` is case-sensitive.
- **Trying it by hand:** run `hx` in tmux with its own socket (`tmux -L name`), `send-keys` and `capture-pane -p`. Use a temporary directory for anything that changes files.

### Known problems
- Debug builds panic in `helix-term/src/ui/text_decorations/diagnostics.rs` (add overflow) when the terminal shrinks to one row. It happens without the file tree too, and isn't fixed.
- Renaming in the file tree with a running language server hasn't been tried by hand. It uses the same code as `:move`.
