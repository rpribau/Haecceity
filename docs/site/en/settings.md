# Change a setting

Open **Settings** in the page. Each row says what it does and has its own control. **Find a setting** searches them by name or by meaning.

<!-- figure: the Settings place with the list of sections and one section open -->

Most changes are saved at once and apply to the next chat. The row says when the open chat keeps its old value, or when Haecceity has to start again. **Reset** goes back to the built-in value.

A change that makes Haecceity less careful, or that sends more somewhere, asks first.

**Isolation** has two switches for what the page itself may do: **Terminals in the page**, and **Folders in the page**, which lets a browser [show the names of your folders](projects.md#choose-a-folder-in-a-browser) and open one as a project. With either off, a browser can only open folders that already have chats.

**About**, the last section, has the version you run, the [updates](updating.md) and the switch **Tell me when a new version is out**.

**Recent changes**, on the first section, lists what was changed, when and from where, with **Undo**.

## The file

The page writes `~/.config/hae/hae.jsonc`. You can edit it yourself. It is JSON with comments:

```jsonc
{
  "model": "openai/gpt-5.6",
  "permission": { "bash": { "git push *": "ask" } },
  "verify": { "command": "npm test" }   // must pass when a turn ends
}
```

The page keeps your comments and changes only the value you changed. After you edit the file, start a new chat, or start Haecceity again for the settings marked so in the [list of settings](config.md).

Your MCP servers are in a file of their own, `~/.config/hae/mcp.json`.

If the file has a mistake, Haecceity does not start with it:

```text
hae: /home/ana/.config/hae/hae.jsonc: unexpected end of input on line 1 column 1
```

A name it does not know is ignored, and `hae doctor` tells you:

```text
warn  config      unknown config key `nosuch` in /home/ana/.config/hae/hae.jsonc is ignored
                  fix: /config shows where each value comes from
```

## Settings of a project

The title of the page says whose settings you see: **Settings · billing** in a chat of that project, **Settings · your own** in a chat with no folder. What you change is always your own file.

A project can have its own `hae.jsonc` at its root. It is read after yours, so it wins, but only for some things. It can choose a model of the provider you already use, name its test command, add servers and hooks that [wait for your approval](project-code.md), and make rules stricter. It cannot loosen your rules, choose a provider, or change the web, the team or the isolation.

What it may not set is ignored with a warning, which `hae extensions` shows.

The order, from first to last. The last one wins:

1. The built-in values
2. Your `~/.config/hae/hae.jsonc`
3. The file that the variable `HAE_CONFIG` names
4. The project's `hae.jsonc`, from the root of the repository down to the folder you are in
5. The text in the variable `HAE_CONFIG_CONTENT`
6. The options of the command, such as `--model`

`/config` shows the result, and the files it came from.

## From the terminal

`/config set` changes a few settings without the file:

```text
/config set tui.permission_mode "plan"
/config set model "openai/gpt-5.6"
```

It works for the model, the models to try next, the first agent, the starting mode, the map, automatic summaries, code helpers and the reminder to check.

## Only in the file

The page shows these but does not change them: a provider's address while its key is held, a provider's headers, a language server's variables and start options, the folder your Claude login is read from, the Claude Code form of messages, turning the isolation off, and how a forge with a token variable is reached.

## Variables

| Variable | What it does |
|---|---|
| `HAE_CONFIG` | One more settings file to read |
| `HAE_CONFIG_CONTENT` | Settings as text, for scripts |
| `HAE_ISOLATION=off` | Runs without the isolation this time |
| `HAE_SCREEN_READER=1` | Terminal output for a screen reader |
| `HAE_REDUCED_MOTION=1` | Less movement in the terminal |
| `HAE_NO_UPDATE_CHECK=1` | Does not ask whether [a new version](updating.md#switch-the-check-off) is out |
| `HAE_LOG=debug` | Writes more to the log in `~/.local/state/hae/log/` |

`XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_STATE_HOME` move the three folders.
