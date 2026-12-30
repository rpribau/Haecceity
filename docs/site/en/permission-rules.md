# Your own permission rules

Rules decide for good what you would otherwise answer each time. Add them in **Settings › Permissions › Your rules**, or write them in your [settings file](settings.md), `~/.config/hae/hae.jsonc`:

```jsonc
{
  "permission": {
    "bash": {
      "git status *": "allow",
      "npm test *": "allow",
      "git push *": "deny",
      "rm *": "ask"
    },
    "webfetch": "allow"
  }
}
```

They apply to new chats. `/permissions` shows the mode and every rule in force.

## The three answers

| Answer | Meaning |
|---|---|
| `allow` | Runs without asking |
| `ask` | Asks you, also in auto mode |
| `deny` | Never runs, in any mode, yolo included |

A denied call tells the agent so, and the agent goes on:

```text
[tool error] bash: Permission denied: bash git push origin main
```

## What you can name

| Name | Covers | The pattern is matched against |
|---|---|---|
| `bash` | Commands | Each command in the line. `git status && git push` is two. |
| `edit` | Creating and changing files | The path from the project's root |
| `read`, `list` | Reading a file, listing a folder | The path |
| `grep`, `glob` | Searching in files, finding files by name | What is searched for |
| `webfetch` | Opening a web page | The address |
| `web_search` | A web search | The words searched for |
| `external_directory` | Any file outside the project | The folder, for example `/etc/*` |
| `task` | Starting a [subagent](subagents.md) | The subagent's name |
| `skill` | Loading a [skill](skills.md) | The skill's name |
| `<server>_<tool>` | A tool of an [MCP server](mcp.md) | Always `*` |
| `*` | Everything | |

`"edit": "deny"` is short for `"edit": { "*": "deny" }`.

## How patterns work

`*` stands for any text, slashes included. `?` stands for one character. A pattern that ends in a space and `*`, such as `git status *`, also matches the command with nothing after it.

When several rules match, the last one in the file wins. Put the general rule first:

```jsonc
{ "permission": { "bash": { "*": "ask", "git log *": "allow" } } }
```

## Let the agent use a .env file

`.env` files are closed to the agent. To open the ones of a project, write the full path:

```jsonc
"permission": {
  "read": {
    "/home/ana/shop/*.env": "allow",
    "/home/ana/shop/*.env.*": "allow"
  }
}
```

With this rule the agent can read those files and every command can too. What a program can read, it can print, and what it prints goes to the model.

## Side effects to know

- "For this chat" is not offered for your home folder, a folder above it, a folder of keys or one that holds it, or a folder with `*`, `?` or `\` in its name. A rule of yours for `external_directory` still opens them.
- Looking into a hidden folder of your home, such as `~/.cargo`, asks each time too. A rule of yours for `external_directory` opens it.
- A pattern with a relative path counts from the project. In [a chat with no folder](no-folder.md) it never applies: write the full path.
- With `"edit": "ask"`, Haecceity keeps no copy of the files it changes, so [going back](go-back.md) cannot restore them.
- A `deny` on a command is about its words. `"rm *": "deny"` does not stop a script that deletes files.
- A project can have rules in its own `hae.jsonc`. They can only make things stricter. Haecceity ignores a rule that would loosen yours, and says so when it starts.

## Where rules can be changed

In the page, **Settings › Permissions**, or in the settings file. In the page, add a rule under **Add a rule**, move it up or down, or remove it. A change that makes Haecceity ask less waits for you to confirm it. A change there writes the whole list again, so notes written between your rules in the file are not kept.

**Rules of an agent**, on the same page, holds the rules of one agent. An agent of your own can carry [its own rules](subagents.md#your-own-agent).
