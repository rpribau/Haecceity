# Instructions and memory

Haecceity starts every chat from zero, except for what you put in a few files. You decide what goes in each one.

| File | For | Who reads it |
|---|---|---|
| `AGENTS.md` in the project | How to build, test and find things in this project | Everyone who opens the project |
| `~/.config/hae/AGENTS.md` | What you want in every project | You |
| `.hae/learned.md` in the project | Short lessons from chats that went wrong | Everyone who opens the project |
| Memory | Facts the model proposed and you approved | You, in every project |

All of them are sent to the model with every message, so keep them short.

`/memory` shows which ones are loaded.

## Write an AGENTS.md

```text
/init
```

The agent reads the project and proposes the file. You approve it like any other edit. If the file exists, `/init` proposes changes to it. `/init the tests and the release steps` tells it what to look at.

A good one is a page of facts that the code does not show:

```markdown
# Billing

- Run the tests with `python3 -m unittest -q`. They need no network.
- Amounts are whole cents everywhere. Only `src/export.py` turns them into text.
- Never edit files in `migrations/` that are already on `main`.
```

You can also have one in a subfolder. It is read when you start Haecceity inside that folder. Haecceity does not read `CLAUDE.md`.

To load other files, add them in **Settings › Memory and context › More instruction files**, or list them in your settings file. They are files inside the project. A web address is not accepted:

```jsonc
{ "instructions": ["docs/style.md"] }
```

## Memory

In the terminal, the model can propose a fact to keep. Nothing is saved until you approve it:

```text
  /memory pending

    note     1 pending memory writes (written by the model; nothing is saved until you approve):
               1. add to MEMORY.md: "The export keeps two decimals because of the tax form."
             /memory approve <n> saves one for later sessions; /memory reject <n> drops it
```

`/memory approve 1` saves it, and the next chat has it. In the page, approve it in **Review**.

The files are in `~/.local/share/hae/memory/`: `MEMORY.md` for notes about the work, up to 2,200 characters, and `USER.md` about you, up to 1,375. You can edit or delete them.

## Lessons from a chat

When a chat repeated the same mistake, type:

```text
/learn
```

The agent proposes one to three lines for `.hae/learned.md`, and you see the change before it is saved. Reject a line that is general advice. Only the first 4 KB of the file are used.

`hae learn` prints counts of what went wrong for each model: failed tools, refusals, turns that did not finish. It holds no text from your chats.

## Tone

To change how Haecceity writes to you, create `~/.local/share/hae/memory/SOUL.md` with a few lines, for example `Answer in Spanish. Keep it to one paragraph unless I ask for more.` It affects tone and style, not tools or permissions. How well models follow it was not measured.
