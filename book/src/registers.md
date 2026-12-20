## Registers

- [User-defined registers](#user-defined-registers)
- [Default registers](#default-registers)
- [Special registers](#special-registers)

In Helix, registers are storage locations for text and other data, such as the
result of a search. Registers can be used to cut, copy, and paste text, similar
to the clipboard in other text editors. Usage is similar to Vim, with `"` being
used to select a register.

### User-defined registers

Helix allows you to create your own named registers for storing text, for
example:

- `"ay` - Yank the current selection to register `a`.
- `"op` - Paste the text in register `o` after the selection.

If a register is selected before invoking a change or delete command, the selection will be stored in the register and the action will be carried out:

- `"hc` - Store the selection in register `h` and then change it (delete and enter insert mode).
- `"md` - Store the selection in register `m` and delete it.

### Default registers

Commands that use registers, like yank (`y`), use a default register if none is specified.
These registers are used as defaults:

| Register character | Contains              |
| ---                | ---                   |
| `/`                | Last search           |
| `:`                | Last executed command |
| `"`                | Last yanked text      |
| `@`                | Last recorded macro   |

### Special registers

Some registers have special behavior when read from and written to.

| Register character | When read              | When written             |
| ---                | ---                    | ---                      |
| `_`                | No values are returned | All values are discarded |
| `#`                | Selection indices (first selection is `1`, second is `2`, etc.) | This register is not writable |
| `.`                | Contents of the current selections | This register is not writable |
| `%`                | Name of the current file | This register is not writable |
| `+`                | Reads from the system clipboard | Joins and yanks to the system clipboard |
| `*`                | Reads from the primary clipboard | Joins and yanks to the primary clipboard |

When yanking multiple selections to the clipboard registers, the selections
are joined with newlines. Pasting from these registers will paste multiple
selections if the clipboard was last yanked to by the Helix session. Otherwise
the clipboard contents are pasted as one selection.


#### Numbering selections with the `#` register

The `#` register is most useful when you have multiple selections and want
each of them to get its own number. Pasting from it with `"#p` inserts the
selection indices (`1` for the first selection, `2` for the second, and so
on), one value per selection.

It also changes how the increment and decrement commands (`Ctrl-a` and
`Ctrl-x`) behave. Without a register, `Ctrl-a` adds the same amount to every
selected number. With the `#` register selected first, the amount grows by
one for each subsequent selection, which gives a progressive increment
similar to Vim's `g Ctrl-a`. For example, starting with three selections on
the `0`s in:

```text
item 0
item 0
item 0
```

pressing `"#` followed by `Ctrl-a` turns them into:

```text
item 1
item 2
item 3
```

The first selection is incremented by 1, the second by 2, and the third by
3. `"#` followed by `Ctrl-x` does the same in the other direction,
subtracting 1 from the first selection, 2 from the second, and so on. This
is handy for renumbering a list or generating a sequence without typing each
number by hand.
