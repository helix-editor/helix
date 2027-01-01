## Agent

The agent is a pane beside the editor to talk to a coding agent, over the [Agent Client Protocol](https://agentclientprotocol.com) (ACP). Only Claude was tried so far.

### Setup

Install the [adapter for Claude](https://github.com/agentclientprotocol/claude-agent-acp), which needs Node.js:

```sh
npm install -g @agentclientprotocol/claude-agent-acp
```

It uses the login of Claude Code. If you aren't logged in yet, run `claude` in a terminal once. To start the adapter in another way, set `command` in the [`[editor.agent]`](./editor.md#editoragent-section) section.

The agent can run what a project sets up for it, like hooks in `.claude/settings.json`. That's why it only starts in a [trusted workspace](./workspace-trust.md). Run `:workspace-trust` to trust it.

### Writing messages

`Space-i` `i` opens the pane, and hides it again. The agent goes on while it's hidden. `Ctrl-w` `i` goes to the message from anywhere. The conversation is at the top, and the message below it.

The message is a normal buffer with all modes. `Enter` sends it in insert mode, and `Ctrl-j` starts a new line. Set `enter-sends = false` if `Enter` should start a new line instead. `Enter` in normal mode and `:w` always send it. `u` gets a message back that was sent.

Typing `@` completes the files and directories of the project, by any part of their path. `@src/main.rs` in a message mentions a file, and `@src/main.rs#L3-7` lines of it. `Space-i` `a` adds such a mention for the selected lines, or for the whole file if nothing is selected. Paths with spaces aren't recognized.

The agent reads files from the disk, so save them first. There is a message if there are buffers with unsaved changes. Mentioned lines and mentioned files with unsaved changes are sent like they are in the buffer.

Typing `/` at the start completes the commands of the agent, such as `/compact`, and the ones for its settings. `/clear` starts a new conversation.

`Enter` accepts the completion at the top, or the one picked with `Tab`. If the command is already complete, it sends the message.

### Settings and context

The statusline of the message shows the mode, how much of the context window is used, and the model. The context appears once the agent has answered. For Claude, `/context` shows what it is made of.

There are several ways to change a setting:

- `/mode`, `/model`, `/effort` and the like in the message. With a value, such as `/mode plan`, it's changed right away, otherwise a picker opens. The values are completed too.
- `Shift-Tab` in the message goes to the next mode. It leaves out `Bypass permissions`.
- `Space-i` `o` opens a picker with the values of all settings.

These last for the conversation. To have them in each new one, set `options` in the [`[editor.agent]`](./editor.md#editoragent-section) section, such as `options = { mode = "plan", model = "opus" }`.

### Permissions

When the agent needs permission for something, it shows in the conversation what it wants to do. `Enter` in normal mode opens the possible answers, and the number before an answer picks it. `Space-i` `p` does the same from anywhere.

Which things it asks for depends on its mode. The mode is one of its [settings](#settings-and-context). Modes like `Bypass permissions` don't ask for anything.

### The conversation

The conversation is a buffer that can't be edited. Movements, selections, search and yanking work like anywhere else, and `i` goes back to the message. `Enter` on a tool call opens the file that it's about. While the cursor is at the end, the pane follows what the agent writes.

`…` is a tool call that is running, `?` one that needs permission, `✓` is done, `✗` failed or wasn't allowed, and `-` was stopped.

When the agent changes a file that is open, the buffer is reloaded, and `u` undoes the change. Buffers with unsaved changes stay as they are, and there is a message about it.

### Keys

| Key                | Description                                                         | Command             |
| -----              | -----------                                                         | -------             |
| `Space-i` `i`      | Open the pane and write a message, or hide it                       | `toggle_agent`      |
| `Space-i` `a`      | Mention the selected lines or the file in the message               | `agent_mention`     |
| `Space-i` `p`      | Answer whether the agent may use a tool                             | `agent_permission`  |
| `Space-i` `o`      | Change the mode, the model and other options                        | `agent_options`     |
| `Space-i` `c`, `Ctrl-c` in the pane | Stop what the agent does                           | `agent_stop`        |
| `Space-i` `n`      | Start a new conversation                                            | `agent_new_session` |
| `Shift-Tab` in the message | Go to the next mode                                         |                     |
| `Ctrl-w` `i`       | Write a message, opening the pane if needed                         | `focus_agent`       |

`:q`, `Ctrl-w` `q` and `Space-i` `i` hide the pane. `:q!` ends the agent and the conversation, as does quitting Helix.
