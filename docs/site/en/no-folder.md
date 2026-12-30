# A chat with no folder

Use one for work that belongs to no project: sort your downloads, read a contract, ask a question. The desktop app opens on such a chat. In [the page](page.md), click the plus at the top of the sidebar, **New chat**.

The chat works from your home folder. Below the message box you see `~`, and in the sidebar the chat stands under **No folder**.

<!-- figure: the empty chat with no folder: the sign ~, the two sentences, and Manual under the message box -->

## What it asks

Nothing in your home folder is open to the agent at the start. It asks as it goes:

| What it wants | What you see | Can you allow it for the whole chat? |
|---|---|---|
| Look into a folder | **Look into this folder?** | Yes. That covers the folder and everything in it. |
| See what is in your home folder | **List your home folder?** It gets the names only, not what is inside the folders. | No, it asks every time |
| Look where keys are, such as `~/.ssh` or `~/.config` | **Look into the folder of your keys?** or **Look into this folder?**, with the reason | No, it asks every time |
| Change a file | The folder first, then the change with its lines | No. Every change is shown to you and asked. |
| Use a tool of one of your servers | The tool and what it sends | No, it asks every time |
| Run a command | **Run this command?** with the command and the folder it runs in | For some commands, such as `ls` or `mkdir`. In a new folder it asks again. |

The agent cannot search your whole home folder. It has to name a folder, and you are asked about that one.

What you allowed for the chat ends when the chat closes. A chat that no page shows closes after ten minutes without work, and what you allowed is asked again when you open it.

## What an allowed command can do

A command you allow can read and change files anywhere in your home folder, not only in the folder it runs in. It runs in your home folder unless it names another. The question shows the command and the folder: read both. `rm -r *` in `~` deletes your files, not one project's.

[The isolation](isolation.md) keeps it from your saved keys, your chats, your `.env` files and your browsers' folders, as in a project. It does not keep it from `~/.ssh`.

## What it does not have

- **Accept edits and Auto.** Only the [modes](permission-modes.md) **Manual** and **Plan** are there. If your settings start chats in another mode, this one starts in Manual and says so.
- **A copy of the files it changes.** [Going back](go-back.md) takes the messages out and puts no file back. The question says so under each change.
- **The knowledge map, the project's memory and the team.** **Knowledge** and **Team** are off in the sidebar.
- **Instructions from your home folder.** An `AGENTS.md`, a `hae.jsonc` or an `.mcp.json` in `~` is not read. Your own settings, servers, commands and skills are there, and so is `~/.config/hae/AGENTS.md`.
- **Commands about a repository.** `/init`, `/diff`, `/review` and `/security-review` answer `this chat has no folder`.
- **Your rules with a relative path.** A [rule](permission-rules.md) such as `"edit": { "src/*": "allow" }` counts from a project, so it does not apply here.
- **Forget this chat.** Move the chat to a project first, and forget it there.

## Move it into a project

1. In the sidebar, open the **…** menu of the chat and choose **Move to a project…**. It is off while the chat works or waits for you.
2. Choose the project, or **Open a folder…** for a new one.
3. Click **Move**.

From your next message on, the agent works in that folder, with that project's rules. What you allowed in the chat is asked again. The files it made stay where they are.

A chat moves once. It cannot go back, or on to another project.

## In the terminal

`hae` started in your home folder is something else. There your home folder is the project: the agent reads everything in it without asking, `~/.ssh` included. Start `hae` in a project folder, or use the page or the app for a chat with no folder.
