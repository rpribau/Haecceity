# Past chats

Every chat is saved while you work. In the page they are in the sidebar. In the terminal:

```text
/resume
```

Type to filter the list by any word of a chat, and press Enter to open one. From the command line, `hae --continue` opens the most recent.

You see only the chats of the project you are in.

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

## Save a chat to a file

```text
/export
/export rounding.md
/export rounding.json
```

Without a name, the file is called `hae-<id>.md` and goes in the current folder. It holds your messages, the answers, and the calls with their results. Read it before you share it: it can contain pieces of your files.

## Where chats are

In `~/.local/share/hae/sessions/`, one file a chat, not encrypted. The agent's commands cannot read that folder while the [isolation](isolation.md) is on.

To delete what the map knows about a chat, use [`/knowledge forget`](knowledge-map.md#forget-a-chat).
