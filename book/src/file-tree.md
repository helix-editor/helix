## File tree

The file tree is a pane beside the editor that stays open while you edit. `Space-E` opens and focuses it, and closes it again. It shows the workspace, with the file of the current buffer selected if it's in there. `Ctrl-w` `e` focuses the pane, and opens it if needed.

The pane is on the left by default. Its side and width are set in the [`[editor.file-tree]`](./editor.md#editorfile-tree-section) section, and the files it lists in the [`[editor.file-explorer]`](./editor.md#editorfile-explorer-section) section. It's hidden while the terminal is too small for it.

### Keys

These keys work while the file tree has focus. Remapping them is currently not supported. Movements take a count.

| Key                            | Description                                                             |
| -----                          | -----------                                                             |
| `j`, `Down`                    | Next entry                                                              |
| `k`, `Up`                      | Previous entry                                                          |
| `h`, `Left`                    | Close the directory, or go to the directory above                       |
| `l`, `Right`                   | Open the directory or file, or go to the first entry of an open directory |
| `Enter`                        | Open the file, or open or close the directory                           |
| `Ctrl-s`, `Ctrl-w` `s`         | Open the file in a horizontal split                                     |
| `Ctrl-v`, `Ctrl-w` `v`         | Open the file in a vertical split                                       |
| `gg`, `Home`                   | First entry, or entry `<n>` with a count before `gg`                    |
| `ge`, `End`                    | Last entry                                                              |
| `G`                            | Entry `<n>`                                                             |
| `Ctrl-d`, `Ctrl-u`             | Half a page down or up                                                  |
| `Ctrl-f`, `Ctrl-b`             | A page down or up                                                       |
| `/`                            | Search the names of the listed entries with a regex                     |
| `n`, `N`                       | Next or previous match                                                  |
| `R`                            | Read the directories again                                              |
| `Escape`, `Ctrl-w` `w`         | Return to the editor                                                    |
| `Ctrl-w` `q`                   | Close the file tree                                                     |

`Ctrl-w` `h` and `Ctrl-w` `l` move between the editor and the file tree like between splits. Other keys use the normal mode keymap, for commands that don't act on the document: command mode, the command palette, macros, and the file, buffer, jumplist and diagnostics pickers and the global search.

A click on an entry opens it, and the scroll wheel scrolls the list.

The search only covers what is listed, so not the contents of closed directories. The directories are read when they are opened, when the pane gets focus and with `R`. Changes on the disk don't show up by themselves.
