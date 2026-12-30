# Your own commands and snippets

Both are a prompt you send with `/name`. A snippet is a text that you keep for yourself. A command is a file that a project can share, and it can do more.

## Save a snippet

```text
/snippet save errors Review $ARGUMENTS. List every error path that loses its cause, with file:line.
```

```text
    note     Saved as /errors.
```

Use it with what you want in place of `$ARGUMENTS`:

```text
/errors src/export.py
```

In the page, use **+ › New snippet…**, or **Save as snippet** on a message you already sent.

| Command | What it does |
|---|---|
| `/snippet` | Lists them |
| `/snippet save <name>` | Keeps your last message |
| `/snippet show <name>` | Shows one |
| `/snippet edit <name>` | Puts it in the message box to change it. Terminal only. |
| `/snippet delete <name>` | Deletes it |

A name has small letters, digits and `-`. If a command has the same name, the command wins. `@src/export.py` in a snippet attaches that file. Haecceity refuses to save something that looks like a key.

Snippets are files in `~/.config/hae/snippets/`.

## Write a command

Put a file in `.hae/commands/test.md` to share it with the project, or in `~/.config/hae/commands/test.md` for yourself:

```markdown
---
description: Run the tests and fix what fails
---
Run `python3 -m unittest -q`. If anything fails, fix it and run the tests again. $ARGUMENTS
```

Restart Haecceity. Then:

```text
/test only the export
```

It works in scripts too: `hae run "/test only the export"`.

| In the text | Becomes |
|---|---|
| `$ARGUMENTS` | Everything after the name |
| `$1` to `$9` | One word of it |
| `` !`git diff --stat` `` | The output of that command |
| `@docs/style.md` | The contents of that file |

A project's command that runs something with `` !`…` `` [waits for your approval](project-code.md).

In the part between the `---` lines you can also set `agent` and `model`, to run the command with another one.

A file in a subfolder gets its name: `commands/git/ship.md` is `/git:ship`. A project cannot replace a command of Haecceity.

Haecceity also reads the commands in `.claude/commands/` and `.opencode/commands/` of a project.
