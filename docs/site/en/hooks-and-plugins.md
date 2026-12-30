# Hooks and plugins

A hook is a shell command that Haecceity runs at a fixed moment, whatever the model does. Use it for a rule that must always hold.

## Block a command

Put this in `~/.config/hae/hae.jsonc`:

```jsonc
{
  "hooks": {
    "no-force-push": {
      "event": "pre_tool",
      "tools": ["bash"],
      "command": "grep -q 'git push.*--force' && { echo 'force-push is not allowed here' >&2; exit 2; }; exit 0"
    }
  }
}
```

Start a new chat. When the agent tries it:

```text
  ✗ run      git push --force origin main                                            failed · 0.1s
             Blocked by hook no-force-push: force-push is not allowed here
```

`/hooks` lists the hooks that are active.

To block or ask about a command, a [permission rule](permission-rules.md) is simpler. Use a hook when you need to look at more than the command.

## The four moments

| `event` | When | Exit code 2 |
|---|---|---|
| `session_start` | A chat starts | Same as 0: what it prints is added to the instructions of the chat |
| `pre_tool` | Before a tool runs | The tool does not run. The model gets the error text. |
| `post_tool` | After a tool ran | The model gets the error text with the result |
| `turn_end` | The turn is about to end | The model gets the error text and goes on, at most three times |

With exit code 0, nothing happens, except that `session_start` adds its text. Any other code is shown as an error and blocks nothing. A hook that must block has to exit with 2.

The hook receives one JSON object on its input:

```json
{"hook_event_name":"pre_tool","cwd":"/home/ana/billing","tool_name":"bash","tool_input":{"command":"git push --force origin main"}}
```

`tools` limits a hook to some tools, with `*` as a wildcard. `timeout_ms` is 60000 if you do not set it.

A hook cannot approve a call and cannot change it. Hooks run inside the [isolation](isolation.md).

A project's hooks [wait for your approval](project-code.md).

You can also add, change and turn off your own hooks in **Settings › Code helpers › Hooks**, in the page. It shows you the command before it saves it. A hook from a project or a plugin is only shown there.

## Plugins

A plugin is a folder with commands, agents, skills, hooks and servers together, so that you can copy one folder to share them.

```text
~/.config/hae/plugins/acme-python/
├── plugin.jsonc
├── commands/unit.md
└── hooks/syntax.sh
```

`plugin.jsonc` has the name and, under `config`, the hooks and servers:

```jsonc
{
  "name": "acme-python",
  "description": "Test command and a syntax check",
  "config": {
    "hooks": {
      "syntax": { "event": "post_tool", "tools": ["edit", "write"], "command": "\"$HAE_PLUGIN_DIR/hooks/syntax.sh\"" }
    }
  }
}
```

The folders `commands/`, `agents/` and `skills/` have the same files as [your own](commands-and-snippets.md).

Copy the folder to `~/.config/hae/plugins/`, restart, and check:

```text
$ hae extensions
KIND     NAME           SOURCE                                              STATUS
command  unit           ~/.config/hae/plugins/acme-python/commands/unit.md  ok (plugin acme-python)
hook     syntax         ~/.config/hae/plugins/acme-python/plugin.jsonc      trusted (plugin acme-python)
plugin   acme-python    ~/.config/hae/plugins/acme-python                   ok
```

There is no list of plugins and no command to install or update one. To turn one off: its switch in **Settings › Skills and plugins**, or `"plugins": { "disabled": ["acme-python"] }`.

A plugin in your home runs with your account, as if you had written it. Read it before you copy it. A plugin cannot change your permissions, your model or your keys.

Of a Claude Code plugin, Haecceity reads the agents, commands and skills. It does not load its hooks or servers.

## Errors from your compiler

Haecceity can ask a language server for errors after each edit and give them to the model. Turn it on in **Settings › Code helpers › Check the code after each edit**. In the same section you can turn one server off or add your own. It uses `rust-analyzer`, `clangd`, `pyright`, `typescript-language-server` or `gopls` if you have them installed, and downloads nothing. In our tests with C and C++ it made no measurable difference.
