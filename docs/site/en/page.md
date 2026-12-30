# The page

In a project's folder, run:

```sh
hae serve --open
```

Your browser opens on a new chat in that project. The terminal shows this and stays busy while the page is in use:

```text
Haecceity 0.3.2 · web UI (alpha) · project billing
Serving on http://127.0.0.1:29760 (this machine only)
Open this link once to pair your browser (valid 5 minutes):
  http://127.0.0.1:29760/#pair=…
Press p then Enter for a new link. Ctrl+C stops the server and saves every session.
```

Press Ctrl+C in that terminal to stop. Every chat of every project is saved.

If you run it in your home folder, the page opens on [a chat with no folder](no-folder.md) instead.

## The link

The link lets one browser in. It works once, for five minutes. After that the browser stays connected for as long as `hae serve` runs, also when you reload the page.

If the page says **That pairing link was already used or has expired**, press `p` and Enter in the terminal and open the new link. After you restart `hae serve`, open the new link too.

If the terminal says `paired a browser` and it was not you, stop the server.

## What is on the page

<!-- figure: the page with a finished turn: sidebar on the left, the chat, the outcome line, the message box with mode and model under it -->

- **The sidebar**: **Go to anything**, your [projects](projects.md) with their chats, the chats with **No folder**, and the places: **Knowledge**, **Team**, **Settings**, and **Review** when something waits for you.
- **The chat**: your message, the work under it, and a line that says [what was observed](check-the-work.md).
- **The message box**: with **+** to [attach](attach.md), and under it the folder the chat works in, the mode, the agent, how full the context is, and the model.

A question from Haecceity opens inside the chat, at the line that waits. Haecceity never moves your typing into it.

## Keys

| Key | What it does |
|---|---|
| Enter | Send. While the agent works, put the message in the queue. |
| Shift+Enter | New line |
| ⌘Enter (Ctrl+Enter) | [Steer](steer-and-queue.md): the agent follows the message now |
| Esc | Stop the turn, or leave a place |
| Shift+Tab | Next [mode](permission-modes.md), when the box is empty |
| `/` | Commands |
| `@` | Files and subagents |
| ⌘K (Ctrl+K) | Go to anything: a chat, a project, a file on the map, a setting, a command |
| Ctrl+\` | Open or close [the terminal](terminals.md) |
| F6 | Next part of the page |

The page follows the light or dark setting of your system. ⌘K has commands to change it for this browser.

## Several chats and windows

Each browser tab can show a different chat, and two tabs can show the same one. Up to four chats can be live at once in each project; `--max-sessions` changes that number. Up to four projects can [work at once](projects.md#several-projects-at-once). A chat you leave keeps running and is saved.

If the connection drops, the page says **Reconnecting to** `hae serve` and catches up by itself. Your draft stays.

## On another computer

The page listens on your own computer only. To use a remote one, start it there with a fixed port:

```sh
hae serve --port 29765
```

From your computer, forward the port, then open the link that the remote terminal printed:

```sh
ssh -L 29765:127.0.0.1:29765 you@host
```

Without `--port`, Haecceity takes the first free port from 29760 to 29775. The agent's commands cannot connect to those sixteen. With another port they can. There the page has no terminals and shows only the project you started it in. The server warns about it when it starts.

Whoever has your paired browser and can reach the port can use Haecceity as you: the chats of every project, the names of your folders, and terminals. Do not put the port behind a public proxy. To keep the page from looking through your folders, turn off **Folders in the page** in **Settings › Isolation**.
