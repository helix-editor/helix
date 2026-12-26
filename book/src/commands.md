# Commands

- [Typable commands](#typable-commands)
- [Named sessions](#named-sessions)
- [Static commands](#static-commands)

## Typable commands

Typable commands are used from command mode and may take arguments. Command mode can be activated by pressing `:`. The built-in typable commands are:

{{#include ./generated/typable-cmd.md}}

### Named sessions

Use `:session-write project` to remember open files, then `:session-read project` to return to them in a later run. Press `Tab` after `:session-read ` to complete a saved name. Use 1–64 ASCII letters, digits, hyphens or underscores, without a leading hyphen. Writing the same name again replaces the previous session.

Helix keeps the absolute paths and primary cursor positions in `sessions/` under the user's Helix data directory. A session does not contain unsaved edits, scratch buffers, split layouts, register contents or undo history. Save your changes separately before quitting.

Reading a session leaves other buffers open, keeps modified buffers and their selections intact, and skips missing files. Helix opens the most recently focused available file in the current view. Press `ga` to switch to the previous file in the session. Nothing is saved or loaded automatically.

## Static Commands

Static commands take no arguments and can be bound to keys. Static commands can also be executed from the command picker (`<space>?`). The built-in static commands are:

{{#include ./generated/static-cmd.md}}
