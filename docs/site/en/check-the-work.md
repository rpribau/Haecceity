# Check what a turn did

Every turn ends with a line that Haecceity writes, not the model:

```text
  ✓ checked  python3 exited 0
```

| The line says | What happened |
|---|---|
| **verified** | The check that you declared ran and passed. |
| **checked** | A program ran after the last change and ended without an error. The model chose that program. |
| **unchecked** | Files changed, and nothing ran after the last change. |
| **failing** | The last program after the change failed, or your check did. |
| **no change** | No file changed. |

`checked` is not proof that the work is right. It says only that something ran and passed. Look at what ran. Ctrl+G in the terminal, or the line itself in the page, opens the evidence:

```text
  ✓ checked  python3 exited 0
    change   step 3 · src/export.py · exit 0
    run      step 3 · src/export.py · exit 0
    check    none
    changed  1 file
```

## Declare your own check

A check is one command that must pass when a turn ends. Haecceity runs it itself. Set it in **Settings › Checks**, or in your [settings file](settings.md):

```jsonc
{
  "verify": {
    "command": "npm test",
    "protected": ["tests/*"]
  }
}
```

`protected` lists files that a turn should not touch. Haecceity does not stop the change; it marks the turn, so that you notice when the agent "fixed" a test instead of the code.

The check has 5 minutes. `timeout_ms` changes that.

A project can declare a check too. It then [waits for your approval](project-code.md), like any other code of the project.

To have the model reminded when it forgets to check, turn on **Settings › Checks › Remind the model to check**.

## See the changes

| Command | Shows |
|---|---|
| `/diff` | Changes you have not staged in git |
| `/diff all` | Staged changes too |
| `/diff session` | Every edit the agent made in this chat |
| `/diff --stat` | Only the names and the line counts |

## Ask for a review

```text
/review
```

The model reads your uncommitted changes and lists problems. It cannot edit. `/review main` reviews everything since the branch `main`. `/security-review` looks for vulnerabilities only.

A review by the same model that wrote the code can miss the same mistakes. Choose another model with `/model` first if you can.

## The trace

Haecceity writes a trace of each chat in `~/.local/share/hae/traces/`: the kind of each call, the paths, the commands with secrets removed, and how each one ended. It holds no output and no text of the model. `/trace` shows the last turn, and `hae trace show <id>` a whole chat.
