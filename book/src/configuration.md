# Configuration

To override global configuration parameters, create a `config.toml` file located in your config directory:

- Linux and Mac: `~/.config/helix/config.toml`
- Windows: `%AppData%\helix\config.toml`

> 💡 You can easily open the config file by typing `:config-open` within Helix normal mode.

Example config:

```toml
theme = "onedark"

[editor]
line-number = "relative"
mouse = false

[editor.cursor-shape]
insert = "bar"
normal = "block"
select = "underline"

[editor.file-picker]
hidden = false
```

You can use a custom configuration file by specifying it with the `-c` or
`--config` command line argument, for example `hx -c path/to/custom-config.toml`.
You can reload the config file by issuing the `:config-reload` command. Alternatively, on Unix operating systems, you can reload it by sending the USR1
signal to the Helix process, such as by using the command `pkill -USR1 hx`.

Finally, you can have a `config.toml` and a `languages.toml` local to a project by putting it under a `.helix` directory in your repository.
Its settings will be merged with the configuration directory and the built-in configuration.

To share project settings across repositories, pass the directory containing
`.helix` to `--project-config-dir`. For example, from a repository subdirectory:

```sh
hx --project-config-dir ~/projects/shared main.rs
```

Helix looks for `~/projects/shared/.helix/config.toml` and
`~/projects/shared/.helix/languages.toml` instead of searching the current
workspace. The directory must exist. Relative paths are resolved from where
you launch Helix, before `--working-dir` takes effect. The choice persists
across `:cd` and `:config-reload`. It doesn't change the working directory,
file arguments, or language server root detection. `--config` still selects
the user configuration that project settings override.

[Workspace trust](./workspace-trust.md) applies to the selected directory.
To trust it after inspecting its contents, open a file in that workspace
with Helix and run `:workspace-trust`. Trusting the repository you're editing
doesn't grant trust to a separate configuration directory.
