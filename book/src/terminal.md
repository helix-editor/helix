## Terminal

The terminal is a pane below the editor that runs your shell. `Space-t` opens it and types into it, and hides it again. What runs in it goes on while it's hidden. `Ctrl-w` `T` goes back to typing into it from anywhere, and opens it if needed.

Its position, size and shell are set in the [`[editor.terminal-pane]`](./editor.md#editorterminal-pane-section) section.

### Insert mode

Keys go to the program, apart from the ones that go to normal mode:

- `Escape`, unless the program uses the alternate screen. Most full screen programs do, like Vim or `less`. Set `escape-to-normal-mode = false` if all programs should get it.
- `Ctrl-\`, always.

The mouse works in programs that support it. Hold `Shift` to select text in them. Elsewhere, dragging selects text and the scroll wheel scrolls back.

### Normal and select mode

The output is a buffer with everything that is on the screen and was scrolled off it. Movements, selections, multiple cursors, search, registers and `gf` work like anywhere else, but the text can't be edited. These keys are different:

| Key                                    | Description                                         |
| -----                                  | -----------                                         |
| `i`, `a`, `I`, `A`, `o`, `O`           | Type into the terminal                              |
| `p`, `P`, `R`                          | Paste the register into the terminal                |
| `Space-p`, `Space-P`, `Space-R`        | Paste the system clipboard into the terminal        |

Line breaks at the end aren't pasted, so that a single yanked line isn't run before you press `Enter`. Programs can treat line breaks within the text as `Enter`, if they don't know about pasting.

`y` and `Space-y` yank the output to a register or the system clipboard. Long lines are yanked in one piece, even if they are wrapped on the screen. Programs can also copy to the system clipboard (OSC 52), but not read it.

While the cursor is on the last line, the pane follows new output, also if another view has the focus. Move the cursor up to stay at a place.

### Closing

`:q`, `Ctrl-w` `q` and `Space-t` hide the pane. `:q!` and `:bc` end what runs in it. The pane also closes when the shell exits. Quitting Helix ends everything that runs in the terminal without asking.
