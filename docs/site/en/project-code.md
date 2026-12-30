# Code a project brings

A repository can carry its own MCP servers, hooks, commands and plugins. They are programs that someone else wrote and that would run on your computer. Haecceity finds them and does not run them until you approve each one.

You can start working right away. The agent works without the things that wait.

## See what waits

In the terminal, an empty chat lists it, and the last line counts it (`2 waits`):

```text
  Waiting for you
  ?  Project code: docs            not run yet, /trust
  ?  Project code: fmt             not run yet, /trust
```

In the page, **Review** appears in the sidebar with a count.

Type `/trust`, choose an item and press Enter:

```text
  ? mcp      docs · from hae.jsonc · 1 of 2
    runs     ┃ MCP server docs from hae.jsonc
             ┃ command: npx -y docs-mcp
             ┃ mcp_project_server: docs
             ┃ content not bound: updates are not checked
    read     all 4 lines shown; the choice is open

▌ don't run it   run for this session   approve and remember
```

<!-- figure: Review in the page, one hook open with its command, its file and the three buttons -->

## Decide

Open an item and read it to the end. It shows the command, the folder it runs in, the files it names and the variables it gets. Values of variables and headers are not shown.

| Terminal | Page | Effect |
|---|---|---|
| **don't run it** | **Don't run it** | It does not run. This is the choice you start on. |
| **run for this session** | **Run in this session** | It runs until you leave. |
| **approve and remember** | **Approve and remember** | It runs every time you open this project. |

In the terminal, move with ← and → and press Enter. The approve choices work only after the whole item was on screen.

An approval is for exactly what you saw. If the command or one of its files changes, the item waits again and says what changed. When you read `content not bound: updates are not checked`, the item downloads code each time, as `npx` does, and that code can change without Haecceity noticing.

## What counts as project code

- MCP servers in the project's `hae.jsonc`, `.mcp.json`, `.cursor/mcp.json` or `.vscode/mcp.json`
- hooks and language servers in the project's `hae.jsonc`
- the project's own check command, `verify.command`
- project commands that contain a shell command
- plugins in `.hae/plugins/`
- skills you installed with `hae skills install`

Your own settings, hooks and skills do not wait.

## What a project can never do

A project's files cannot set a provider or its address, read a key variable, loosen a permission rule, turn off the isolation or choose the agent you start with. Haecceity ignores such a setting and prints a warning.

Text is different from code. A project's `AGENTS.md` and its other instructions reach the model without a question, because they are only words. A repository you do not trust can use them to try to mislead the agent. For such a repository, stay in manual mode, and set this in your own settings file so that its agents, commands, skills and plugins are not read at all:

```jsonc
{ "extensions": { "project": false } }
```

## Without a person

`hae run` never approves project code, with or without `--auto`. It says what was left out, and what you approved before with "remember" still counts:

```text
[trust] pending hook fmt (approve it in the TUI: /trust, or allow it in a non-project config)
```

`hae trust list` prints what you have approved for the project you are in.
