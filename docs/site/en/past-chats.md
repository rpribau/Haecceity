# Past chats

Every chat is saved while you work. In the page and the app the sidebar shows them, [each project's below its name](projects.md), and ⌘K finds one by its name. In the terminal:

```text
/resume
```

Type to filter the list by any word of a chat, and press Enter to open one. From the command line, `hae --continue` opens the most recent.

The terminal shows only the chats of the project you are in. It does not show the chats with no folder: open those in the page or the app.

## Find something you talked about

```text
/search rounding
```

It searches the words of every chat of this project, yours and the agent's, and prints an id for each hit. `/resume <id>` opens that chat. `/search --all rounding` searches all your projects.

The agent can search your past chats of this project too. It asks you before it searches other projects.

## Name a chat

```text
/rename CSV export
```

In the page, use **Rename** in the **…** menu of a chat. A chat without a name shows your first message.

## Branch

A branch is a copy of the chat that you continue separately. The first one stays as it is.

```text
/branch --at 1 try semicolons
```

This copies the chat up to turn 1 and names the copy. Without `--at` it copies everything. In the page, use **Branch from here** under an answer.

A branch copies the chat, not the files. Both chats work on the same folder.

## Move a chat into a project

A chat that began [with no folder](no-folder.md#move-it-into-a-project) can move into a project, once: **Move to a project…** in its **…** menu. A chat of a project stays there.

## Save a chat to a file

```text
/export
/export rounding.md
/export rounding.json
```

Without a name, the file is called `hae-<id>.md` and goes in the current folder. It holds your messages, the answers, and the calls with their results. Read it before you share it: it can contain pieces of your files.

## Where chats are

In `~/.local/share/hae/sessions/`, one file a chat, not encrypted. The agent's commands cannot read that folder while the [isolation](isolation.md) is on.

To delete a chat and what the map knows about it, use **Forget this chat…** in its **…** menu, or [`/knowledge forget`](knowledge-map.md#forget-a-chat). A chat with no folder has to be moved to a project first.
