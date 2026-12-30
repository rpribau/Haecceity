# Permission modes

A mode says what runs without asking you. Press Shift+Tab on an empty message to go to the next one, or type `/mode accept-edits`. In the page you can also click the name of the mode under the message box.

| Mode | Runs without asking | Asks first |
|---|---|---|
| **manual** | Reading and searching the project | Every edit, command, web request and server tool |
| **accept-edits** | The same, and edits to the project | Commands, web requests, server tools |
| **auto** | Almost everything | Only [the cases below](#what-always-asks) |
| **plan** | Reading, and commands that only read | Nothing is changed. It ends with a plan for you to approve |
| **yolo** | Everything but a short list | [That list](#yolo) |

[A chat with no folder](no-folder.md) has only manual and plan.

A new chat starts in **manual**. To start in another mode, use **Settings › Permissions** in the page, or the command line:

```sh
hae --permission-mode plan
```

## Answer an ask

When something needs your yes, the line that wants to run opens and waits:

```text
  ? run      waits for you
    runs     ┃ rm -r old/
    why      ┃ remove the old folder
  o run once   r don't run   f don't run, say why                                    tab to answer
```

In the terminal, press Tab to move the keys to the question. Then:

| Key | Answer |
|---|---|
| `o` | Yes, once |
| `a` | Yes, and do not ask again for this kind of thing in this chat. Not every ask offers it: a yes to your home folder, or to a folder of keys such as `~/.ssh`, is always for once. The line `always` says exactly what it would allow. |
| `r` | No. The turn ends. |
| `f` | No, with a reason. The agent reads the reason and goes on. |

What you type before you press Tab goes into your message, not into the answer. After Tab the terminal may show `wait…` for a moment: it ignores the keys until then, so that a key you were already pressing does not approve anything.

In the page, the buttons are **Run once** (or **Edit once**, **Fetch once**), **Allow** `…` **for this chat** and **Don't run…**.

To take back an "always", type `/permissions`. It lists them with numbers; `/permissions revoke 1` removes one.

## Plan first

Type `/plan` and the task:

```text
/plan make the export keep two decimals
```

The agent reads and searches, changes nothing, and ends with numbered steps. You then choose how the work starts:

```text
  1. Round to two decimals in src/export.py
  2. Run the tests

  ? plan     ready · the plan above, 2 lines · nothing changed while planning
    m        start, asking before edits and commands
    e        start, accepting edits, asking for commands
    a        start in auto: no asks, the guards stay
    r        keep planning
    f        keep planning, and say what to change
```

In plan mode a command runs only when Haecceity can tell that it reads and nothing else, such as `ls`, `rg` or `git log`. Anything else is refused.

## What always asks

These ask in every mode except yolo:

- reading or changing a file outside the project. In [a chat with no folder](no-folder.md) that is every file.
- reading or changing a `.env` file, unless [a rule of yours](permission-rules.md) allows it
- a command that feeds code to an interpreter, such as `cat <<EOF | sh`, or whose shell syntax Haecceity cannot read
- a web address that did not come from a search or from a page the agent read, and that could carry your data out
- loading a skill you installed from somewhere else
- changing a file in a folder of keys, such as `~/.ssh`, a file your shell runs when it starts, such as `~/.zshrc`, or anything under a file or folder of your home whose name starts with a dot, such as `~/.config`. You see the lines of the change, and "for this chat" is not offered. A project that itself lies under a hidden folder works normally inside itself.

These ask in every mode, yolo included:

- changing Haecceity's own settings, a project's `hae.jsonc`, or the git files that make later commands run code (`.git/config`, `.git/hooks/`, `.gitattributes`)
- a call that the agent repeats without getting anywhere
- saving a note to the agent's memory, or a snippet it proposes
- searching the chats or the maps of your other projects
- a plan, and a question the agent asks you

No mode runs [code that a project brings](project-code.md) before you approve it.

## Yolo

Yolo approves everything outside the second list above: commands, files outside the project and `.env` files. You can only start it from the command line, in a git repository, and not as root:

```sh
hae --yolo
```

For the page it is `hae serve --yolo`. The desktop app does not offer it, and no chat without a folder has it.

## Auto mode is not a sandbox

In auto mode a command runs with your account and no question. [The isolation](isolation.md) keeps it from your saved keys, your `.env` files and a few other places. It can still change or delete your other files and use the network. In a repository you do not trust, stay in manual or plan.
