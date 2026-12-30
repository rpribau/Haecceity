# Go back in a chat

To take back the last turn, type:

```text
/undo
```

The turn leaves the chat, the files the agent edited go back, and your message returns to the box so that you can change it:

```text
  Took back turn 1. 1 file put back.
    commands 1 ran, and what it did stays.
  ctrl+z or /redo brings it back until you send a message.
```

## Go further back

Type `/rewind`, or press Esc twice in the terminal. Choose a message. Haecceity shows what will change before it does anything:

```text
  Go back to before turn 2: "fix the rounding of the total"

  1 turn leaves this chat.
    put back src/export.py

  Going back does not undo
    commands 1 ran. What it did stays.

▌ go back: the chat and the files
  enter goes back · ←→ chat only, files only · esc the list
```

With ← and → you can go back in the chat and keep the files, or put the files back and keep the chat.

In the page, each message of yours has **Edit** and **Go back**.

## The four commands

| Command | What it does |
|---|---|
| `/undo` | Takes back the last turn and its edits |
| `/rewind` | Goes back to before any message you choose |
| `/redo` | Brings back what you took back, until you send a message |
| `/retry` | Replaces the last answer with a new one. In the page, **Try again**. |

After you send the next message, the turns you took out are gone. `/retry` replaces the answer at once. To keep both, [make a branch](past-chats.md#branch) first.

## Which files go back

Only files that the agent changed with its edit tools. Haecceity copies each one before the change and keeps the copy with the chat, up to 256 MB a chat, until 30 days after you last used it.

These stay as they are:

- what a command did: files it wrote or deleted, commits, packages it installed
- anything sent to another service
- a file that you or a command changed after the agent. In the page you can choose **Put these back too**.
- `.env` files, files inside `.git`, and files that decide what runs later, such as a hook or a config
- files outside the project and files over 4 MB

In [a chat with no folder](no-folder.md) every file is outside a project. There going back takes the messages out and puts no file back, and the question before each change says so.

If your rules say `"edit": "ask"`, Haecceity keeps no copies and puts no file back.

For anything important, commit before you let the agent work. Git covers what this does not.

A chat in which you went back can only be opened by version 0.3.2 or newer.
