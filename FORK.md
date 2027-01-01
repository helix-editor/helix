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
- [x] Integrated terminal pane with helix binds, and helix clipboard support
  - [x] Docked pane (bottom, top, left or right) next to the file tree, the shell goes on while it's hidden
  - [x] Insert mode types into the program, normal and select mode work on the output as a read-only buffer
  - [x] Yank from it, paste registers and the system clipboard into it, programs can copy with OSC 52
  - [x] Colors, mouse, full screen programs
  - [ ] More than one terminal (idea)
  - [ ] Open `file:line:column` under the cursor (idea)
  - [ ] Ask before quitting while something runs in it (idea)
- [x] ACP Support, start with claude only
  - [x] Docked pane with the conversation and, below it, the message, which is a normal buffer with helix binds
  - [x] Runs Claude through its ACP adapter (`claude-agent-acp`), and can set its mode, model and other options
  - [x] Asks before the agent does something, and shows all of it first
  - [x] Mention files and selected lines, reload open files that the agent changed (and `u` undoes that)
  - [x] Complete `@files`, `/commands` and settings like `/mode plan` in the message, show the settings and the context in its statusline
  - [ ] Pick up an earlier conversation (idea, `session/list` and `session/load`)
  - [ ] Queue messages while the agent works (idea)
  - [ ] Other agents (idea, `command` can already be set, but nothing else was tried)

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

### Terminal pane
- `space t` opens/hides it, `ctrl-w T` types into it. `esc` goes to normal mode (to the program if it uses the alternate screen), `ctrl-\` always does. `:q` hides it, `:q!` ends the shell. Docs: `book/src/terminal.md`.
- Config: `[editor.terminal-pane]`. `[editor.terminal]` is something else, upstream uses it for the debugger.
- The emulator is the `alacritty_terminal` crate: it has the PTY, scrollback, reflow and Windows support. `Process` in `process.rs` is the only thing that talks to its thread.
- Code in `helix-term/src/ui/terminal/`: `process.rs` runs the program, `keys.rs` encodes keys, mouse and pastes, `content.rs` turns the grid into text and styles and draws it, `mod.rs` ties it to the editor. `EditorView` asks it first for keys, mouse, pastes and commands.
- In insert mode the emulator's screen is drawn directly. In the other modes the pane is a normal `Document`, which `sync_document` updates with a diff, so that selections stay on their text. It wraps exactly like the emulator (`Document::text_format`), so that nothing moves when the mode changes.
- `Document::apply` refuses changes to it. Only `Document::update_terminal` can change the text, without undo history.
- Reading the whole scrollback takes time, so with a lot of output the document is only updated now and then (`is_postponed`). There's no such work in insert mode or while it's hidden.
- Not done: the kitty keyboard protocol (so programs can't tell `shift-enter` from `enter`), images, clickable links. Windows should work but was never built or tried.

### Agent pane
- `space i i` opens/hides it, `ctrl-w i` goes to the message, `enter` sends, `ctrl-c` stops, `space i` shows the rest. Docs: `book/src/agent.md`.
- Needs `npm install -g @agentclientprotocol/claude-agent-acp`, a login from `claude`, and `:workspace-trust`, because the adapter runs the hooks of the project (`TrustQuery::Agent`).
- Config: `[editor.agent]`. The mode is what Claude's settings say unless `options = { mode = "default" }` makes it always ask.
- Code in `helix-term/src/ui/agent/`: `client.rs` runs the agent and does JSON-RPC over its stdin and stdout, `protocol.rs` has the types, `transcript.rs` renders the conversation as Markdown and works out the edits for the document, `message.rs` turns `@mentions` into content, `permission.rs` is the popup, `completion.rs` completes what is typed after `/` and `@`, `mod.rs` ties it to the editor. `Agent::sync` handles what the agent sent before each frame.
- It speaks version 1 of ACP with handwritten types. The official crate has lots of types that aren't needed and turns on features of `serde_json` for all of Helix. Unknown updates and values are ignored, as the adapter gets new ones all the time.
- It tells the agent that it has no capabilities, so there are no `fs/` or `terminal/` requests. Claude's adapter doesn't use `fs/` anyway: it reads and writes the disk itself. So Helix checks the time of open files after each tool call that can change something, and at the end of a turn.
- The conversation is `DockKind::Agent`, the message `DockKind::AgentPrompt`. The second one is cut out of the first one's area in `Tree::recalculate`, and counts as a part of it when moving between panes.
- Completion uses the normal completion menu with a provider of its own (`CompletionProvider::Agent`), and no other provider in the message. Its lists count as incomplete, so they are made again with every key. Helix handles `/clear` and the commands named like a setting itself (`Agent::run_command`), and sends everything else, also values that it doesn't know like `/model opus[1m]`.
- Claude's adapter sends the output of commands like `/context` twice, so a message that is the same as the one before it isn't shown.
- The popup for permission only opens with a key and has no default, so that typing can't allow anything.
- Trying it without an account: point `ANTHROPIC_BASE_URL` at a small server that streams canned answers of the Messages API. The adapter and Claude Code are the real ones then, only the model isn't.
- Not done: images, questions with a form (`elicitation`), MCP servers from Helix, paths with spaces in mentions.
- Not tried: a real Claude account, Windows.

Docks (`helix-view/src/tree.rs`): there can be one view per `DockKind`, the order of the enum is from the outermost to the innermost. For another pane, add a kind, its gutters in `pane_gutters`, and its size in `Editor::resize`. `Document::pane` has the kind and name, `is_pane()` is what buffer lists check.

### Building
- Set `HELIX_DISABLE_AUTO_GRAMMAR_BUILD=1` when running several cargo builds at once. Otherwise they fetch the same grammar repositories and can fail.
- `cargo integration-test` runs four binaries: `integration`, `file_tree`, `terminal` and `agent`. Plain `cargo test --workspace` runs none of them.
- Clippy is clean without features. With `--features integration` it also reports older problems in the upstream test helpers.

### Lessons
- **A pane should be a real view and document.** The first file tree had its own key handling, and every Helix feature had to be rebuilt or blocked. As a docked view it got modes, multicursor, search and undo for free. The terminal does the same for everything but typing.
- **Popups that ask something must open synchronously.** `cx.jobs.callback` runs later, so keys typed right after `:w` went to the pane instead of the popup. Typable commands can use `cx.jobs.after_event`, static commands `cx.callback`.
- **Undo history is a good place to hang extra state.** `History::revision` gives the parent and the changes of a revision, so state per revision survives undo and redo. Only committed changes are in there: in insert mode they aren't yet.
- **A document without a path is treated as a scratch buffer** by the buffer picker, bufferline, `gn`/`gp`, `:bca`, `:wa`, `:reload-all` and more. Each needs a check if a pane's document shouldn't show up there.
- **Last-view checks** have to count `Tree::traverse()`, not `views()`, or a docked pane keeps `:q` from noticing that it closes the last split.
- **Integration tests:** they end with `:q!`, so a test that leaves splits or a focused pane open has to quit with `:qa!` itself. The working directory is shared by all tests in a binary. Searches use smart case, so `/README` is case-sensitive.
- **Trying it by hand:** run `hx` in tmux with its own socket (`tmux -L name`), `send-keys` and `capture-pane -p`. Use a temporary directory for anything that changes files.

- **Tests that wait for something external** have to call `reset_idle_timer` before `event_loop_until_idle`, or it never returns when nothing happens. `:set` twice in one go loses the first one, as both start from the old config.
- **A test that runs every command** in a pane (`all_commands` in `tests/terminal.rs`) is a cheap way to find commands that don't cope with it.
- **Redraw requests were delayed by 33 ms**, which is noticeable when typing in a terminal. Now only series of them are.

### Known problems
- Debug builds panic in `helix-term/src/ui/text_decorations/diagnostics.rs` (add overflow) when the terminal shrinks to one row. It happens without the file tree too, and isn't fixed.
- Renaming in the file tree with a running language server hasn't been tried by hand. It uses the same code as `:move`.
