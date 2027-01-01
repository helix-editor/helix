## File tree

The file tree is a pane beside the editor that stays open while you edit. `Space-E` opens and focuses it, and closes it again. It shows the workspace, with the cursor on the file of the current buffer if it's in there. `Ctrl-w` `e` focuses the pane, and opens it if needed.

The pane is on the left by default. Its side and width are set in the [`[editor.file-tree]`](./editor.md#editorfile-tree-section) section, and the files it lists in the [`[editor.file-explorer]`](./editor.md#editorfile-explorer-section) section. It's hidden while the terminal is too small for it.

The listing is a buffer, so all movements, selections, multiple cursors, searches, registers, macros and undo work like anywhere else. Only these keys are different in normal and select mode, unless you mapped them to something else:

| Key                                         | Description                                                |
| -----                                       | -----------                                                |
| `Enter`                                     | Open the file, or open or close the directory              |
| `-`                                         | Go to the directory above                                  |
| `gf`                                        | Open the selected files                                    |
| `Ctrl-w` `s`, `Ctrl-w` `v`                  | Open the selected files in horizontal or vertical splits   |

A double click does the same as `Enter`. `Ctrl-w` `h`, `l` and `w` move between the pane and the splits, and `Ctrl-w` `q` closes the pane.

### Changing files

Edit the text to change the files. Nothing happens on the disk until you write the changes with `:w` and confirm them.

| Edit                                                         | Change                                           |
| -----                                                        | -----------                                      |
| Change a name                                                | Rename the file or directory                     |
| Delete a line                                                | Delete it, with everything in it if it's a directory |
| Add a line                                                   | Create a file, or a directory if the name ends with `/`. `a/b/c` creates the directories above it too |
| Delete a line and paste it below another directory           | Move it                                          |
| Yank a line and paste it, then change its name or directory  | Copy it                                          |

A line belongs to the closest line above it that is indented less. Each level is two spaces, which `>` and `<` add and remove. So to put something into a closed directory, add an indented line below it. The order of the lines doesn't matter.

For example, to rename several files, select their lines, put a cursor on each name with `s` and edit them at once. Names can also be swapped.

`:w` lists every change and asks for confirmation:

- `y` makes the changes.
- `n` or `Escape` goes back to editing. Your edits are kept.
- `d` drops the changes, if you were closing the pane.

**Deleting is permanent**, the files don't go to a trash. Undo only works until the changes are made.

`:q`, `:wq` and `Ctrl-w` `q` close the pane, and ask the same if there are changes. `:q!` drops them. `:qa` and `:wa` refuse to go on while there are changes, and auto-save leaves them alone.

Everything is checked before the first change is made. An existing file is never overwritten, also if it isn't listed or if it was created in the meantime. If something fails along the way, what was done before is taken back. Buffers follow files that are moved, and language servers are told about all changes. A buffer with unsaved changes stays open if its file is deleted.

### Limits

- Only lines that were yanked or deleted in the pane are recognized when they are pasted. If you type the name of another file, or paste it from elsewhere, you create an empty file.
- A directory with changes in it can't be closed until they are written or undone. What is in the copy of a directory can only be changed once the copy was made.
- Moving to another file system isn't possible.
- Changes on the disk are picked up when the pane gets focus, and with `:reload`, but not while there are changes in the pane.
