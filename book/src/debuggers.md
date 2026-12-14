# Debuggers

Helix speaks the [Debug Adapter Protocol][dap] — the same protocol VS Code uses
— but it ships no debug adapter itself. Like a language server, an adapter is a
separate program you install and point Helix at. `hx --health <language>` reports
whether the configured adapter was found.

Debugging is newer and smaller than the rest of the editor: stepping, breakpoints
and a variables popup exist, while watches, an expandable variable tree and a
persistent debug panel do not yet.

## Configuration

Debuggers are configured per language in `languages.toml`:

```toml
[[language]]
name = "rust"

[language.debugger]
name = "lldb-dap"
transport = "stdio"
command = "lldb-dap"

[[language.debugger.templates]]
name = "binary"
request = "launch"
completion = [{ name = "binary", completion = "filename" }]
args = { program = "{0}" }
```

### `[language.debugger]`

| Key         | Description |
| ----        | ----------- |
| `name`      | Adapter name, sent to the adapter as `adapterID` when the session is initialized |
| `transport` | `stdio` — the adapter speaks DAP on its stdin/stdout; or `tcp` — Helix spawns the adapter, waits half a second, and connects to the port |
| `command`   | Program to spawn. Required for `stdio`, where it is the adapter itself; for `tcp` it is the adapter's launcher |
| `args`      | Extra arguments for `command` |
| `port-arg`  | `tcp` only: the argument that tells the adapter which port to listen on, with `{}` replaced by a free port (`"--listen=127.0.0.1:{}"`). The string is split on spaces. `tcp` adapters get a null stdin/stdout/stderr, so they must not rely on a terminal |
| `templates` | Launch/attach configurations offered when a session is started |
| `quirks`    | Adapter workarounds; currently `absolute-paths = true` |

### Templates

Every template is an entry in the `Space-G l` picker, and can be named on the
command line instead.

| Key          | Description |
| ----         | ----------- |
| `name`       | Shown in the picker and used to select the template from `:debug-start`. Names with spaces are awkward there, since the command line splits on spaces |
| `request`    | `launch` or `attach` |
| `args`       | Table sent as the request arguments. Helix substitutes `{0}`, `{1}`, … with the parameters collected from the prompt, and always adds `cwd`, the directory Helix was started in — not the root of the file being debugged. Relative paths in `args` resolve against it |
| `completion` | Prompts for one parameter per entry, before the request is sent. Either a string (`"filename"`) or a table `{ name = "…", completion = "filename", default = "bin/app" }`: `completion` is `filename` or `directory` (path completion; the value is made absolute), `name` labels the prompt, and `default` is used when the prompt is submitted empty — it is not pre-filled |

A parameter that happens to parse as an integer is sent as a number rather than a
string, and `{n}` placeholders inside nested tables or arrays are substituted
too.

Two pitfalls are easy to hit:

* **A bare `:debug-start` does not open the picker.** It runs the *first*
  template with no parameters at all, so a template whose `args` contain `{0}`
  launches with the literal string `"{0}"` as the program and the adapter
  usually fails with "Expected process to be stopped". Either put a template
  that needs no input first, or start the others with
  `:debug-start <template> <params…>` or through `Space-G l`. See
  [helix#7637].
* Adapters that take the program on their own command line and ignore the
  `program` field of the launch request (Ruby's `rdbg`, for example) cannot be
  configured directly: `stdio` spawns a fixed command line before the launch
  request exists, and `tcp` adds only a port. The escape hatch is a small stdio
  adapter that answers `initialize` itself, spawns the real adapter with the
  program from the launch request, and relays DAP in both directions.

## Running a session

| Action | Default key / command |
| --- | --- |
| Start — template picker | `Space-G l` |
| Start — first template, or a named one | `:debug-start`, `:debug-start <template> <params…>` |
| Attach, or connect to an adapter you started | `:debug-remote <address> [template] [params…]` |
| Toggle breakpoint | `Space-G b` |
| Breakpoint condition / log message | `Space-G C-c` / `Space-G C-l` |
| Continue / pause | `Space-G c` / `Space-G h` |
| Step over / into / out | `Space-G n` / `Space-G i` / `Space-G o` |
| Switch thread / stack frame | `Space-G s t` / `Space-G s f` |
| List variables | `Space-G v` |
| Evaluate an expression | `:debug-eval <expression>` |
| Restart / end the session | `Space-G r` / `Space-G t` |

Breakpoints belong to a file and live for the session. The gutter shows `●` for a
breakpoint the adapter has verified and `◯` while it is still pending;
conditional breakpoints are drawn in the `error` colour and log breakpoints in
`info`. The line execution is paused at is marked through the `ui.debug.active`
theme scope, breakpoints use `ui.debug.breakpoint`.

While stopped, `Space-G v` lists the scopes the adapter exposes, one
`name: type = value` per line. Values cannot be expanded or edited. Program and
adapter output is reported in the status line.

The `Space-G l` picker refuses to start a second session while one is running
("Debugger is already running"); end the current session first.

## When it does not work

* `hx --health <language>` — checks the adapter binary and the language
  configuration.
* `~/.cache/helix/helix.log` — the DAP conversation is logged; lines tagged
  `helix_dap` are the protocol traffic, and the adapter's stderr appears there
  too.
* A session that starts and immediately reports "Terminated debugging session
  and disconnected debugger." ran the program to completion without a breakpoint
  taking effect. For compiled languages that usually means the binary has no
  debug information: build with `-g` (or the compiler's equivalent), keep the
  symbols next to the binary, and check that the breakpoint can be resolved:

  ```sh
  lldb --batch -o "breakpoint set -f main.c -l 10" ./build/app
  ```

  `no locations (pending)` means the debug information does not cover that line,
  so no adapter can stop there.

[dap]: https://microsoft.github.io/debug-adapter-protocol/
[helix#7637]: https://github.com/helix-editor/helix/issues/7637
