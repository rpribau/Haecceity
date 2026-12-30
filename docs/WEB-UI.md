# The web UI (alpha)

`hae serve` serves a chat page for your projects, built into the `hae` binary: nothing else to install. Started in a project's
folder it opens a chat there; started in your home folder it opens [a chat with no folder](#a-chat-with-no-folder). It runs the same engine as the TUI, with the same permission rules, trust rules and sessions. This guide
is for using it. Labels, keys and messages below are the ones the page and the binary print; where the page has a
button, its name is in **bold**.

Status: **alpha**. It is tested in Chrome on macOS (the automated suite of `ui/e2e/real-*.spec.ts` and the mock suite);
Firefox, Safari and other systems have not been checked by a person yet. On macOS the same page is also a
[desktop app](#the-desktop-app-macos).

## Start

In a project's folder, or in your home folder for a chat with no folder, with your provider's key in the environment as for the TUI (README "API key", docs/PROVIDERS.md),
or with none: then `hae serve` prints `No key for <provider>: the page opens on the set-up.` before its banner and the
page opens on **The set-up** (below). `hae serve --stdio`, `hae run` and `hae acp` still stop without a key.

```sh
hae serve --open        # serve on 127.0.0.1 and open the pairing link in your default browser
hae serve               # the same; open the printed link yourself
```

It prints (to stderr):

```
Haecceity <version> · web UI (alpha) · project my-project
Serving on http://127.0.0.1:29760 (this machine only)
Open this link once to pair your browser (valid 5 minutes):
  http://127.0.0.1:29760/#pair=…
Press p then Enter for a new link. Ctrl+C stops the server and saves every session.
```

Options (`hae serve --help`):

| Flag | What it does |
|---|---|
| `--port <PORT>` | Port on 127.0.0.1 (0: any free one). By default the first free of 29760 to 29775, which the commands the agent runs cannot connect to (below) |
| `--open` | Open the pairing link in the default browser |
| `--stdio` | Speak the wire on stdin/stdout: no web UI, no pairing (see "Scripts and editors") |
| `--permission-mode <MODE>` | The mode new chats start in: `manual`, `accept-edits`, `plan` or `auto` (instead of the one in your settings) |
| `--yolo` | Allow yolo mode, with the TUI's refusals (root, a git repository). It is judged for each project; one it refuses runs without it and the terminal says why. A chat with no folder never has it |
| `--max-sessions <MAX_SESSIONS>` | Live sessions at most in each project [default: 4] (1-16) |
| `--model <MODEL>`, `--agent <AGENT>` | As for the TUI, for the place `hae serve` was started in alone |

**Stop** with Ctrl+C: it prints `Stopping: closing every session…`, saves every session and exits 0. Open pages show
the reconnecting banner until you start it again.

**The port.** Your browser keeps the page's sign-in in a file of yours, which a command of the agent can read. So with
[the isolation](PROVIDERS.md#the-isolation-of-the-agents-commands) on, no command of any `hae` can connect to the ports 29760
to 29775, and `hae serve` takes one of them. With another `--port` it works, and says at start: `port N is not one the
agent's commands are kept from: terminals are off, and a command that reads your browser's files can act as the page.`
There the page also shows **one place alone**, the project `hae serve` was started in (in the home folder, the chats with no folder), and
opens no other folder: a command holding the page's sign-in would else read the chats of your other projects.
A program of yours that connects for whoever asks (a proxy, a port forward, a browser with a debugging port) still leads there.

**On another machine**: the server listens on 127.0.0.1 only. Start it with a fixed port there
(`hae serve --port 29765`), forward the port from your machine (`ssh -L 29765:127.0.0.1:29765 host`), then open
the printed link on your machine.

## Pairing: what the link is

The link carries a one-time secret after `#pair=` (the part after `#` never leaves your browser in a request line).
Opening it trades the secret for a token the page keeps in this browser's storage; the address bar then drops the
secret. The link works **once** and for **5 minutes**. The terminal says `paired a browser (<your browser>). If that
was not you, stop the server.`

- A used or expired link shows: "That pairing link was already used or has expired. Print a new one: p and Enter in
  the terminal running hae serve."
- `p` then Enter in the terminal prints `New pairing link (the old one no longer works):` and a new link. (Only when
  stdin is a terminal.)
- A reload, or the printed address without `#pair=…`, stays paired in the same browser while the server runs.
- After a restart of `hae serve` every pairing ends: the page says "This browser's pairing ended (hae serve
  restarted?). Open a new link." Open the new link it printed.
- Without a pairing the page shows **Open the link hae serve printed**.

## The screen

One place at a time beside the sidebar: the **chat**, **Knowledge**, **Team** (always, where the build has `/team`), **Review** or **Settings**. The header names the
place; in the chat it is the chat's title (click it to rename: **Chat title**, Enter saves). Esc in a place goes back
to the chat.

- **Sidebar** (**Chats and places**): **Go to anything** (⌘K, Ctrl+K elsewhere), the folder icon (**Open a folder…**), the plus (**New
  chat**, with no folder), [your projects](#projects-in-the-sidebar) with their chats, **No folder**, and at the foot
  [a line when a new version is out](#a-new-version), **Knowledge** and **Team** with the project's name, **Review** (only while something
  waits, with its count) and **Settings**. Where the page serves one place alone the sidebar has the project's name, **New chat**, and the
  chats under Today, Yesterday and Earlier. **Rename** is in the **…** menu of a chat's row, or F2 on the row; the chat need not be open (Enter keeps, Esc leaves). At 860 px or narrower the sidebar is a sheet
  from the header's menu button; Esc or a tap outside closes it, and choosing anything in it closes it.
- **The chat** (the transcript): each turn reads **Request → Work → Outcome**. Your request is the turn's heading; the
  work is a quiet indented log, one line per call ("Read", "Edited", "Ran", …; a run of reads or searches folds into
  one line that opens; a failed or refused call keeps its own line); the last edit's diff is open; answers are
  markdown (tables, code with its language and **Copy**), reasoning folds under "Thinking". Every turn that changed
  something ends with its **outcome** (below). Model and project text is always shown as text: raw HTML is not
  rendered, an image a text links to is not fetched, `javascript:` links are not opened, invisible and bidirectional characters are
  shown escaped (`\u{202e}`). **Jump to latest** appears when you scrolled up.
- **The empty chat**: the project's name, "Haecceity knows N things in this project: F files and S past sessions." (the
  link opens the map; absent when the map is off or empty) and **Waiting for you** with Review's count when project
  code waits.
- **Composer**: "Tell Haecceity what to do". Beside it **+** (attach, or a snippet: below). Below it the place of the chat (the project's name, or `~`; its tip is the folder), **Mode: …**, **Agent: …** (hidden on narrow windows), the context
  used by the last call, **Model and thinking: …**, and **Send** or **Stop**. Under it, where they act, the keys:
  ↵ send · ⇧↵ new line · / commands · @ files and subagents · ⇧⇥ next mode · Esc stop (hidden at 860 px or narrower).
- **Status** (above the composer, only when there is something to say): "Retrying in N s (attempt N): …",
  "Compacting…", **Queued prompts**.

There is no rail and no status bar: each fact lives once (mode and model in the composer, the connection only when it
is broken).

Keys: Enter send · Shift+Enter new line · `/` commands (↑ ↓ to choose, Tab to complete, Enter to run, Esc to close) ·
Shift+Tab next mode (when the editor is empty) · Esc stop the running turn (when no menu is open) · ⌘Enter (Ctrl+Enter
elsewhere) steer while a turn runs · Ctrl+` the terminal · ⌘K go to anything ·
F6 / Shift+F6 next / previous region (the sidebar, the transcript, an open ask or card question, the status, the
composer). A message over 4 MiB (the limit of one `hae serve` message) is not sent: an error says so and the
text stays in the composer.

### Go to anything (⌘K)

One box finds a chat of any project by its name, a project, a thing in the map (of the project on screen), a Settings section or row (by its
name or its config key), and the page's actions (**New chat**, **Open the knowledge map**, **Review what waits to
run**, **Settings**, the theme choices, **Third-party licences**) and the commands by what they do, `/name` on the
right. ↑ ↓ move, Enter opens, Esc closes. The highlighted row stays the one you saw while later results arrive. A
project's own command is never offered here (type it in the composer). A command that takes arguments is put in the
composer to finish.

### New chat

**New chat** at the top of the sidebar and in the palette starts a chat with no folder; the plus beside a project's name starts one in
that project, and so does `/new` where you are. Each has the config as it is now: a
setting you saved in Settings applies to it. The chat you leave stays in the list and keeps the settings it started
with.

### Projects in the sidebar

Every folder you open is a **project**, with its chats under its name, newest first, and the chats that belong to none stand apart under
**No folder**. The app and the browser share the list (`~/.local/state/hae/projects.json`). It starts with the folders the app had
remembered, or empty.

- **Open a folder.** In the app the icon and **File › Open Folder…** open the system's picker. In a browser the icon opens
  [the page's own chooser](#open-a-folder-from-a-browser). `hae app` and `hae serve` started in a folder add it too. A folder inside a git
  repository is the repository. No path is typed, and opening a folder approves nothing in it (Review).
- **What cannot be a project:** your home folder and the ones above it; a folder of keys, or one that holds it; your browsers' folders; Haecceity's own.
- **A project's name** folds it; a chat in it that waits, runs or is open is still shown. The plus starts a chat in it. **…** has **New chat here**,
  **Find a chat…**, **Move up**, **Move down** and **Take off the list** (its folder and chats stay; the toast has **Undo**; not while a chat of it runs).
- **Five chats** show under a project and three under **No folder**; "195 more" shows twenty more a press.
- **A chat's dot** says "waits for you", "running" or "failed". Its **…** menu has **Rename** (F2), **Move to a project…** (a chat with no folder) and
  **Forget this chat…**; the last two are off while it runs or waits ("Stop it first").
- **Several projects work at once**, at most four beside the chats with no folder. For a fifth: "Four projects are working, and that is the most at
  once. Wait for one, or stop one." A project where nothing runs rests after a minute and wakes at your next click. Going to another project stops nothing.
- **Knowledge, Team, Review, the terminals and Settings** are the open chat's project's; the title says whose ("Settings · tamarind").
- **When a project's engine stops** ("stopped" beside its name), the others go on; **Start again** starts that one.
- **A folder that is gone**: "folder not found". Its chats can be read and take no message. **Find the folder…** says where it is now: its chats go with it;
  the map is read again and what you trusted there is asked again, because both are kept by the folder's path.

### A chat with no folder

It works from your home folder, and nothing there is open at the start. The agent asks for each folder the first time (**Look into this folder?**, once
or for this chat), then for each change and each command, whose ask shows the folder it runs in.

- **Asked every time, never "for this chat":** your home folder itself, a folder above it, a folder of keys (`~/.ssh`, `~/.aws`, …), one that holds such a folder
  (`~/.config`), and one with `*`, `?` or `\` in its name. This holds in a project's chats as well. Listing the home gives its names only, and a search of the whole home is refused: the agent has to name a folder.
- **Modes: Manual and Plan.** The others are greyed ("Needs a project"). A chat whose settings say another mode starts in Manual and says so.
- **What an allowed command can do**, in the words of the empty chat: "A command you allow can read and change files anywhere in your home folder, and runs in
  your home folder unless it names another. The ask shows the command and the folder it runs in. Going back does not put files back here."
- **A yes to a change for this chat** covers every later change in the folders you allowed.
- **It has no** map, project memory, team, language server, nor `AGENTS.md`, `hae.jsonc` or `.mcp.json` from the home: nothing in the home speaks as a project's. Your own
  config, agents, commands, skills, servers and hooks are there; hooks run in the home. `/init`, `/learn`, `/diff`, `/review` and
  `/security-review` say "this chat has no folder". A rule of yours with a relative pattern does not apply.
- **Going back** takes the messages out and puts no file back; each edit's ask says so before.
- **It cannot be forgotten** until it is moved to a project: forgetting is the map's work, and it has none.
- **Move to a project…** moves it once, at rest, and not back. From your next message on the agent works there by that project's rules; what you allowed is
  asked again; the files it made stay where they are. The chat keeps a line where it moved.
- What you allowed for the chat ends when it closes: ten minutes after no page shows it and nothing runs in it.

The chats that `hae` in a terminal made in your home folder stand under **No folder** too. Opened and used in the page, such a chat becomes one with no
folder, by these rules, and `hae --continue` in `~` no longer finds it (`hae --session <id>` does). `hae` in `~` in a terminal has **not** these rules: there the home is the project, read without asking.

### Open a folder from a browser

The chooser shows folders of the machine `hae serve` runs on, and starts with that machine's name ("On marlin"), so that a page over a port forward
shows whose folders they are. Folders with chats come first. Letters narrow the list, ↑ ↓ move, Enter goes in, ⌫ goes one folder up, and **Open this folder** opens the
one you are in.

- **It gives names of folders, one level at a time, and nothing else:** no file, no size, no hidden folder, no folder of keys, nothing outside your home and your disks. No
  model, chat or log gets them. The terminal of `hae serve` says each folder that a page opens: `opened ~/code/new-thing as a project, from the page`.
- At most 200 names at a time ("1,040 more. Type some letters to find one."), and 2 seconds a folder: a disk that does not answer says so, with **Try again**.
- macOS may ask once before Haecceity looks into Desktop, Documents or Downloads, in the name of the program that started `hae serve`.
- **It is there where terminals are.** With **Settings › Isolation › Folders in the page** (`folders.browse`) or **Terminals in the page** off, only folders that have
  chats are offered and opened. To add another: `hae` in it once, and a message. Where a command can reach the port there is none ([the port](#start)).

### Prompts, queue and Stop

Enter sends. While a turn runs, a new prompt waits under **Queued prompts** ("They run in order, each when the turn
before it ends.") and runs next. Each one has **Edit** (the pencil: its words turn into a field in their place; Enter
or **Keep** keeps, Esc or **Cancel** leaves it as it was) and **Remove from the queue** (the cross). It keeps its place and
what was attached to it, and every window of the chat sees the change. If it had already started, nothing changes: a line
says so, and what you typed goes back into the composer. **Stop** (or Esc) interrupts the running turn: it
ends "interrupted".

**Steer.** While a turn runs and you have typed something, there are two buttons: **Queue** (Enter) sends the message after
the turn, **Steer** (⌘Enter, Ctrl+Enter elsewhere, or `/steer <text>`) stops what is running and makes the agent follow it now,
in the same turn. What was finished is kept; a call it stopped says "stopped by you", one that had not started "not run: you
steered". A command that was stopped may have finished or stopped half-way, and the agent is told to check. Only a person can
steer.

### Attach files, folders, pictures and pages

**+** opens **Attach**: **Files** (from this project or your computer), **Folder** (with what Haecceity knows of it), **Images**
(or paste or drop one on the chat) and **URL** (a web page, read when you send). `/attach` opens the same finder, and `@path` written in
the message attaches that file or folder. A web address pasted alone offers **Attach this page**.

- What is attached stands above your text with its size, and stays with the draft when you change chats or reload the page. In
  a sent message it says what went with it and what did not, with the reason; the message is sent all the same.
- One message carries at most ten things. A text goes up to its first 2,000 lines or 50 KB, as the agent's own `read` does, and
  says what is missing. A picture is PNG, JPEG, GIF or WebP, up to 3.75 MB; the page makes a larger one from your computer
  smaller first. PDF, office files, sound and video cannot be attached.
- A folder goes as a card of the map: its entries, packages, most connected files, documents and last changes. A folder outside
  the project goes as a list of names, and asks first. A folder cannot be dropped from your computer, because a browser does not
  say where it is: find it, or type its path.
- A page follows the chat's web settings and limits; private and local addresses are refused, and with the web off no page is read.
- A file named like a secret is refused from your computer, and what looks like a key in a text is hidden before it is kept.
- What you attach and do not send waits in the memory of `hae serve`, at most 30 MB in a chat, and is gone when it stops.
- `@server:` lists what a connected MCP server can give ([MCP.md](MCP.md)).

**Pictures.** The chat shows the pictures you sent and the ones the agent read or a server's tool returned; click one to see it
whole or at its real size, with the arrow keys for the next. A model that reads no pictures gets their names, and a line says so
before you send, with **Change model**; the model list says which models read them ([PROVIDERS.md](PROVIDERS.md)). A photo's own
metadata (place, time) goes with it when it is sent as it is.

### Prompt snippets

A snippet is a prompt you send often, kept under a name and sent with `/<name>`. **+** lists the first five; choosing one puts its
text in the message, after what you had written, and sends nothing. **New snippet…**, **All snippets…** (or `/snippet`) and **Save as
snippet** beside a message of yours make, change and delete them. The agent can propose one: you see the whole text and save it or
not, each time. What a snippet's file holds: [EXTENSIONS.md](EXTENSIONS.md#prompt-snippets).

### Going back in a chat

Each of your messages has **Edit** and **Go back**, every answer has **Branch from here**, and the last answer has **Try again**.

- **Go back** shows first what will change: the messages that leave, the files that are put back, the ones that stay and why,
  and what going back does not undo (commands, commits, other services). Choose **The chat and the files**, **The chat only** or **The
  files only**. **Redo** brings all of it back until you send your next message; then it is gone.
- **Edit** puts the message in the editor. Nothing happens until you send; then the chat goes back and the new words go. There
  is no Redo after it. Esc gives back what you were writing.
- **Try again** replaces the last answer, and asks first when it ran a command or reached another service. To keep the answer you
  have, use **Branch from here** first: a new chat that starts as a copy up to there; this chat and your files stay as they are.
- Typed: `/rewind` lists your messages, `/undo` takes back the last turn, `/redo`, `/retry`.

Only files the agent's `write` and `edit` changed are put back, from copies Haecceity keeps for the chat (30 days after its last
use, at most 256 MB a chat, files up to 4 MB). A file that you or a command changed afterwards stays, unless you choose **Put these back
too**. Never put back: a `.env` file, anything in `.git`, a config or hook that runs something later, a file your own rules deny or
ask about, a file with a second name, and anything outside the project. With `"edit": "ask"` in your rules no copy is kept, so no file
goes back. A chat you went back in cannot be opened by Haecceity 0.3.1 or older.

If going back stopped in the middle, or another window went back in the same chat, the chat takes no message until you
choose what the page offers; your words stay in the editor.

### A terminal under the chat

The terminal icon in the lower right corner of the chat, Ctrl+`, `/terminal` or **New terminal** in ⌘K opens a real shell of your account, in the project's folder (your home folder in a chat with no folder), in a pane under the
chat. The pane shows the terminals of the project on screen; those of the others go on. The first time in a browser the page says what it is and asks: **Open terminal**, **Not now**. The icon closes the pane too, and
is not there where terminals are off.

- Up to eight, in tabs you can rename. Drag the pane's edge to size it. Hiding it, or loading the page again, keeps what runs and
  shows the last output (at most the last megabyte). A terminal that no page shows ends after 15 minutes, and all end when `hae
  serve` stops. A program that detaches itself (`nohup`, a daemon) lives on, as from any terminal.
- **The agent cannot type in it or read it.** No tool or command of the agent leads to one, and its output is written to no
  file. The shell does not get the model keys `hae serve` was started with.
- **Send to chat**: select text in a terminal; the page shows the exact lines, and **Attach** puts them with your next message (at
  most 50 KB). They are kept with the chat, so check them for passwords and keys.
- **Put in terminal**, beside a shell command of an answer or one the agent ran, writes it at your prompt. Nothing runs until
  you press Enter: read it first. It is greyed, with the reason, for more than one line, more than 400 characters or a hidden
  character, and while your terminal runs a program.
- A link opens only with ⌘ (Ctrl elsewhere) held, after its real address was shown. Pasted text loses its control characters.
- While a terminal has the focus the page keeps only Ctrl+`, ⌘K, F6 and Shift+F6. Ctrl+K is the shell's. In a browser tab, Ctrl+W, Ctrl+T
  and Ctrl+N stay the browser's.
- When the project's git settings or hooks would start a program at your prompt, the page names them and asks before the terminal
  opens there: **Start in my home folder**, **Start here anyway**, **Cancel**.

**Settings › Isolation › Terminals in the page** switches them off and on, at once. With the isolation on, they are there only when
`hae serve` listens on 29760 to 29775 ([the port](#start)); on a system the isolation does not support there are none.

What to know before you use one:

- It is a shell of your account. It is not limited as the agent's commands are, and nothing asks before a command runs in it.
- **Nothing asks at the server before the first terminal.** Whoever holds a paired page's sign-in and can reach the server's port
  can open a shell as you. `hae serve` says in its own terminal, once for each pairing, that a page opened a terminal.
- The agent can change files your shell reads when it starts, where its permissions allow; a new terminal then runs them as you,
  as any terminal would. Your shell's history file is open to the agent's commands as before.
- With the isolation off, the agent's commands are not kept from a terminal.
- There is no search in the output, no split view, and no on-screen key row for a phone.

### Slash commands

`/` opens the list of every command and ready skill; project-defined ones are marked `project` and need a second
Enter. Engine commands (`/status`, `/doctor`, `/usage`, `/context`, `/tools`, `/version`, `/export`, …) answer inline
as in the TUI; `/config` and `/doctor` never show a key. `/permissions` lists what you answered "always", each with
**Take back**, `/context` shows what fills the window as a table (estimates), and `/tasks` shows the subagents and the
background commands of the chat, each command with **Stop**. `/btw <question>` asks a side question while the agent works:
the answer is a row marked **aside** with the tokens it cost, the agent never sees it, and it is gone on reload.
The page's own commands:

| Command | In the page |
|---|---|
| `/model [id]` | Without an id opens the model picker; with one switches the model |
| `/thinking` | Opens the model picker |
| `/agent [name]` | Without a name opens the agent picker |
| `/compact [focus]` | Compacts now (with a focus: keeps what it names) |
| `/copy [<n> \| code]` | Copies the last answer as its markdown source; `/copy 2` the one before, `/copy code` the last code block of the last answer. Control characters and marks that turn the direction of text are left out, and it says how many. It is still text the model wrote: a pasted shell line runs what it says, so read it first. The terminal has the same command |
| `/attach [text or address]` | Opens the finder (with a text: searches for it); an `https://` address is attached as a page |
| `/snippet` | Opens your prompt snippets |
| `/steer <text>` | Stops what runs and makes the agent follow the text now |
| `/rewind [n]`, `/undo`, `/redo`, `/retry` | Going back in a chat (above) |
| `/terminal` | Opens or hides the terminal; where there is none it says why |
| `/resume [id]` | Without an id opens the chats; with one opens that chat |
| `/new` | A new chat (as **New chat**) |
| `/queue` | Says what waits |
| `/stop` | Stops the running turn ("Nothing is running." otherwise) |
| `/trust`, `/mcp`, `/skills`, `/memory`, `/knowledge`, `/config`, `/team`, `/kanban` | Without arguments open their place (`/trust` → Review, `/mcp` → Settings › Connections, `/skills`, `/memory` → their Settings section, `/config` → Settings, `/knowledge` → the map, `/team` → Team, `/kanban` → Team › Board); with arguments the engine answers (`/config set …` saves, see "In the terminal only") |
| `/exit`, `/quit` | "Close the tab to leave; the session is saved and hae serve keeps running." |

`hae commands` lists every command with where it runs.

### Model and thinking

**Model and thinking: …** (the model's name, `Sonnet 5.5 · high`; the id is the tooltip) opens the picker. The search
field has the focus; it matches a model's name, id or alias and its provider. Without a search the list is:
**Favourites** (starred models, in the order starred), **Recent** (the models of the latest chats), then one group per
provider ("NVIDIA", "Claude subscription", …), each row the model's name, its context window and note. A model is
listed once. ↓ from the search goes to the rows, ↑ ↓ move, Home/End jump, → reaches a row's star and ← comes back,
Enter in the search picks the first match. The model in use is ticked.

The star (★) adds a model to your favourites or takes it out: it saves the list in your own settings (a person's
click or key only, as every Settings control), so the TUI, other tabs and Settings › Models ›
Favourite models see the same list.

At the foot, **Thinking for <model>** shows the levels of the model in use only: `off`, `low` and `medium` where the
profile has them, `high`, and on Claude Code's models `xhigh` and `max` (Haiku 4.5: `off` and `high`). A press applies
the level at once. Picking another model keeps the level when it has it, else `high`. Esc closes the picker and the
focus goes back to the button. Typing `/model <id>` with the full id (or an alias such as `claude-subscription/sonnet`)
still works; ⌘K finds models too ("Use Sonnet 5.5").

### Modes

**Mode: …** opens the mode menu; Shift+Tab in the empty composer goes to the next one in this order: manual → accept
edits → auto → plan mode → manual (with `--yolo`: manual → accept edits → auto → YOLO → plan mode). The button says
what the mode means beside its name.

| Mode | What runs without asking |
|---|---|
| manual | asks before edits and commands |
| accept edits | edits run unasked; commands ask |
| auto | runs tools unasked, except trust and repeated failures |
| plan mode | reads and plans; changes nothing until you approve the plan |
| YOLO | approves every tool call, .env and outside the project included (only with `hae serve --yolo`) |

A chat with no folder has manual and plan mode alone.

Even YOLO still asks about repeated failing calls and hae's own config files, and no mode runs project code that
waits for trust (see Review).

## The ask, in place

When Haecceity needs you, the work line that waits ("waits for you") opens into the ask, at the live end of the
transcript, with the agent's reason and where it runs. It is said once to a screen reader ("Haecceity waits for you:
…"). An ask never takes the focus and no global key answers it; click its buttons, or Tab to it from the composer.
When several wait, the first is whole and the others one line each ("1 of N waiting"). Answered, the line says who
decided ("allowed once by you", "you said don't run it: …"); if another tab answered first it says "Answered in
another window." Offline, every answer is off with "Answers wait until the connection is back".

- **A permission** ("Run this command?", "Edit this file?", "Write this file?", "Fetch this page?", …): what would run,
  the diff for an edit, then **Don't run…** (with an optional reason the model reads), **Allow `<pattern>` for this
  chat** (only when the ask offers one: never for your home folder or a folder of keys), and the primary, named by what it does: **Run once**, **Edit once**, **Write
  once**, **Apply once**, **Fetch once**, **Search once**, **Start once** (else **Allow once**). A refusal without a
  reason ends the turn; with one the model reads it and continues.
- **Plan ready: N steps**: the steps numbered with the files each names, **Then:** how it runs after (Ask each time,
  Accept edits, Auto; YOLO only with `--yolo`; arrow keys move), **Keep planning…** (what should change) and **Approve
  and start**.
- **A question** (the model's `ask_user`): the options as rows with their number (1-9 answer while the ask has the
  focus, never from its field), **Or answer in your own words** with **Send**, and **Skip, end the turn**.

A failed turn ends with what happened, that nothing changed, and the actions (**Retry the turn**, **Choose another
model**). A model without a key says **No key for <provider>**, **Set it up here** (the set-up, below) and a model that
has a key; the block itself has no field for the key.

## The set-up

The page opens on it by itself when the main model's provider has no key (`initialize` says `setup_needed`), and from
**Settings › Providers and keys › Set up a model** at any time. A person whose environment works never sees it. It is
the terminal's five steps (`hae setup`):

1. **Choose how to talk to a model.** NVIDIA, OpenAI, Anthropic, OpenRouter, **A local server**, and **Claude plan,
   through the Claude Code CLI · experimental** (last, never the first choice), then the providers of your own settings
   that need a key. Each row says its state before anything is asked (`Key provided by this computer (NVIDIA_API_KEY)`,
   `Key saved 21 Dec`, `Key written in your settings file`, `Needs a key`, `claude found` / `claude not found`); what is usable now
   stands first under **Ready now**. Under the sentence, the reading of the project: `Reading <project> · Files 412 of
   1,003` with a meter, then the phase's word alone (Git history, Memory files), `Past sessions 12 of 38`, then nothing
   (the knowledge map needs no model). **A local server** asks first: **Look** asks the usual ports of Ollama, LM Studio,
   vLLM and llama.cpp on this machine, one second each, no key. **Not now** opens the chat.
2. **A key for <provider>**: a password field that draws no character, not even dots; beside its label, the count
   (`41 characters`). Where keys of that provider are made, where the key will be kept (the key file, readable by you
   only) and that the environment variable, when set where `hae serve` runs, wins.
3. **Check this key with <host>?** It asks the provider for its model list; no prompt is sent. The host is the one the
   request goes to, and when it is not the provider's own address the page says which layer set it. A key that starts
   like another provider's is pointed out first. **Check** (the default) or **Save without checking**; for a ready
   provider, **Skip the check**. The buttons wait 300 ms after the step appears, so the Enter that ended the field never
   answers the question. A failed check says why in the provider's words behind a rule (`[key]` where it echoed the
   key): refused (401, 403), no credit (402), limited (429), a proxy (407), an untrusted certificate, no network.
   Nothing is saved; **Try again**, **Type another key**, and **Save anyway** for the network kinds and 429 only. A
   list the provider gives to anyone saves the key and says it proves nothing: your first message will.
4. **Choose a model · <provider>**: the provider's own list (or the one Haecceity knows, when the check was skipped),
   the measured models first and marked, a rule, the rest; the filter narrows a long list (60 drawn, the rest
   counted); any id typed is offered as itself. **Use for new chats** saves it as the model for new chats (a click or a
   key of yours; an id the picker does not know is refused there, and the page says so).
5. **Ready**: `New chats use <model>, saved in your settings`, and **Start the first chat**. No restart: the key is used by
   the next request.

Esc goes one step back (on the first step it leaves). The key lives only in that field while its three steps are
open: it is cleared when a key is saved, when you leave the step, and when the tab was hidden for more than a minute.
It is never in the page's storage, a URL, a toast or the console, and nothing the server sends carries it.

Afterwards **Settings › Providers and keys** shows each provider with its key's source in words: `This
computer already provides a key for OpenAI. …` (a restart of `hae serve` picks up a changed variable), or `Saved here on
21 Dec.` with **Replace** (the set-up at that key) and **Remove** (it asks once). No character of a key is ever shown, because
none is ever sent back.

## The outcome

Every turn that changed something ends with one line: the verdict word in its colour (**Verified** green, **Failing**
red, **Checked**, **Unchecked**, **No change**) and one sentence ("Something changed and nothing ran after it."). Under
it, **Evidence and what it touched** opens in place: only the facts that exist (Changed, Last run with its exit,
Checked by, Looked at, Outside calls, Flags, Time) and **In the map**: the things of the map the turn touched, each a
link into the explorer, with **Show in map** on a work line. No drawer.

## Review

**Review** (the sidebar shows it, with a count, only while something waits; or bare `/trust`) is one queue: project
code that has not run yet, and the memory writes the model asked for. Esc goes back to the chat.

Project code (a project's MCP servers, hooks, language servers, `verify.command`, commands with `` !`cmd` ``, project
plugins, installed skills) never runs until you approve it. **Not run yet** means: Haecceity found it, it has not run,
and it will not run until you approve this exact definition. The first prompt does not wait for it.

1. Open the item: every field is shown as text; environment and header **values are never shown**, only the variable
   names "(values not shown)" and the file they come from. "Changes without asking. Not bound to its code" means its
   code can change without a new approval (a fetched package, an unchecked file); "Changed since it was approved:"
   names what changed. An installed skill shows its files and the scanner's findings.
2. Read to the end ("End of details"). The approve buttons open only then, 300 ms after the detail last changed, while
   the window is visible and focused. The focus starts on **Don't run it**.
3. Decide: **Don't run it**, **Run in this session**, or **Approve and remember** (kept across restarts for this
   definition). For an approved item: **Keep**, **Don't run it in this session**, **Stop trusting it**. The list says
   Not run yet, This session, Approved, Allowed by a rule, Won't run.

An approved MCP server starts at once. If the item changed while you looked, the decision is refused and said in words
(for example "hook fmt: changed while you were looking: …; not approved"); look again.

**Memory: N writes** opens the writes, each with the file and the words it adds (a replace shows Before and After),
with **Save it** and **Don't save it**. Nothing reaches a later session's prompt until you save it.

## Settings

**Settings** (the sidebar, the palette, or bare `/config`) is where you change how Haecceity works. No file to edit and
no name to remember: each row says what it does in words and has its own control. On the left are the sections, in
groups; **Find a setting** above them (and the palette, ⌘K) finds a row by its name, its meaning or its name in the
settings file. On a narrow screen the sections come first and one opens on its own, with **‹ Settings** to go back.

| Section | What you change there |
|---|---|
| **Overview** | Nothing: what needs you, the settings at a glance, and **Recent changes** |
| **Models** | The model for new chats and how much it thinks, the models to try when it is not available, favourites |
| **Providers and keys** | Set up a model, replace or remove a saved key; the waits, the tries after a failure, requests a minute |
| **Permissions** | How a new chat starts (Manual, Accept edits, Plan, Auto). YOLO is never set from the page |
| **Isolation** | Turn the isolation of the agent's commands back on; take a program off the list started outside it; terminals in the page, and folders in the page |
| **Connections** | The MCP servers: add one, use or stop one in this project, its waits and tools, remove it |
| **Web** | Web search on or off, only these sites, never these sites, the searches in a turn and a chat, where it searches |
| **Knowledge and chats** | The map, what a model describes and may spend, chats on the map, what is read and left out |
| **Memory and context** | Shortening long chats, long tool results, learning from calls that failed |
| **Team and forges** | What is published and when, sharing from a chat, what is never published, your own Gitea |
| **Checks**, **Code helpers** | Remind the model to check; check the code after each edit |
| **Agents and commands** | How new chats work (the agent they start in), when the model may hand a search to a helper and how many work at once |
| **Appearance**, **Terminal** | The page's theme (this browser only), the terminal for a screen reader; the terminal's theme, motion, plain characters, thinking, mouse |
| **Skills and plugins** | What is installed; **Reload skills** makes this chat see a skill you installed, removed or edited, and approves nothing |
| **Server and data** | Nothing: the address, **Export this chat**, **Check the setup** (what `hae doctor` checks) |
| **Settings file** | The files in the order they apply, with their notes |
| **About** | **Tell me when a new version is out**, on or off. It shows the version and the build that run (each with a button to copy it), the [updates](#a-new-version), the project's licence, and **Documentation**, which opens in your browser |

**A row** shows its value in words and, only when it is not the built-in one, where it comes from (you, this project,
how Haecceity was started). **Reset** goes back to the built-in value. **Details** has the rest: the setting's name in
the settings file, the built-in value, the file the value comes from and who can change it. A key or another secret is
shown as **Set** or **Not set**, never its value.

**What happens when you change one.** There are three kinds of change:

- **Most are saved at once.** The row says so and offers **Undo**. A change is used by new chats (**New chat** is right
  there); where the open chat still has another value the row says "This chat still uses …". A few apply when Haecceity
  starts again, and the row says that.
- **A change that makes Haecceity less careful, sends more somewhere or runs something asks first**: Auto for every new
  chat, reading more sites, publishing without asking, a new server, a Gitea on your own network. `hae serve` itself
  writes what the question shows (now, after, what it means); the button works once the end has been on screen for a
  moment, for your own click or key only, and the question lapses after two minutes. Going the careful way never asks.
- **A few are never changed from the page**, and the row says why: turning the isolation off, starting a program
  outside it, YOLO, the variable a key is read from. They stay in the settings file or the command line, by hand.

**Recent changes** (on the Overview) lists every change to your settings, from the page, the terminal or a command: when,
the values before and after, from where, and **Undo**. An undo that makes Haecceity less careful asks like any other
change. A change nobody at this page made since you last looked is shown at the top with **Undo** and **Keep it**. The
list is kept in `~/.local/state/hae/settings-log.jsonl`, on this machine, with no secret in it.

**When your settings cannot be read** (a hand edit left a mistake, other accounts can write the file, it is a link), a
line says so on every section, new chats go on with the settings Haecceity had, and nothing is saved over the file.
**Settings file** shows where the mistake is; **Make it private to me** closes a file other accounts can change.

**What the page shows and does not change** says why on its row: a provider's address while its key is held, a
provider's headers, a language server's variables and start options, and turning the isolation off. Those are changed in
the settings file (next), or with the commands under "In the terminal only".

### The settings file

The page writes `~/.config/hae/hae.jsonc` (or `hae.json` when that is the one you have) and, for servers,
`~/.config/hae/mcp.json`. You can edit them yourself instead: the names are in each row's **Details** and in the guide of
each subject ([PROVIDERS](PROVIDERS.md), [WEB](WEB.md#config), [KNOWLEDGE](KNOWLEDGE.md#settings), [TEAM](TEAM.md),
[MCP](MCP.md), [VERIFY](VERIFY.md#5-config-keys), [EXTENSIONS](EXTENSIONS.md#13-config-keys)). The page changes only the
value you changed: your comments, the order and the formatting stay. It never writes a project's files; where a project
sets or limits a value, the row says so and keeps your own choice for your other projects.

### Connections: add a server

**Add a server**, under the list, has three ways:

- **From the registry**: search the public list of servers (below).
- **At an address**: a server someone gave you an address for: its name and its address.
- **A program on this computer**: a name, the program and its arguments, one per field. It runs as you.

Each ends with the question of `hae serve` ("Add the server …?"), and the server starts in your next chat. A server's
name in the list opens its own sheet: the tools it offers, whether a chat stops when it cannot start, its waits, and
**Remove**. The switch in the list uses or stops it in this project only.

**What it needs to sign in**, in the same sheet, takes a token or a key the server needs: **Add its value**, type it once,
**Save as a secret**. It is kept on this computer, sent only to that server and never shown again; **Replace** and
**Remove** are beside it, and a new name is asked about first ([MCP.md](MCP.md#a-servers-secret-typed-in-the-page)). A
server with a sign-in page of its own has **Sign in**: Haecceity shows the address, names it first when it is not on the server's own
host, and opens it in a new tab only when you click it. **Cancel** and **Sign out** are beside it. The token never reaches the page,
and closing the window ends a sign-in that is not finished.

**From the registry.** The catalog opens in place of the section (the section list stays; "‹ Connections" goes back).
Nothing is asked until you submit a search (three to 64
characters; the line under the box names the registry your words go to). Each result reads who published it first
(the GitHub account or the domain the registry checked, a letter tile instead of any icon), then the registry name,
the version and its age, then the publisher's title and description behind a rule, then the host; the ones that
cannot be added from here follow under "Not addable from here" with the reason, and those that need a program on
this machine are only counted. Opening one shows its recipe: the registry name as the heading (never the publisher's
title), **where your requests go** in large type with the whole address under it, the publisher's words behind the
rule as plain text (escaped, no link, no image), and for each header, in the page's own words, "Its value is sent
to <host> with every request". You type the values once the server is added. **Use a variable of this computer** is for
a value you keep in an environment variable: its name (the host's suggestion first), **Set** or **Not set** where `hae
serve` runs; one that already holds another credential is refused before any click.
"What will be written" is the host's own entry; **Add this server** is at the end, enabled once the end of the
details has been on screen and 300 ms have passed, from your click or a key whose focus arrived by Tab (a script's
click adds nothing). A refusal says why in words; a record the registry changed in between is read again. After an
add: **What it needs to sign in** (each value typed once, as above), the file, the entry, **Undo** and **New chat** (this chat goes on without it). Connections then lists it ("Starts in your next chat" until a new chat loads it)
with "From the registry: <name> <version>" (its recipe, which says when the registry's record changed since) and
**Remove**; any other server of yours is removed in its sheet.

### Team and forges: your own Gitea

**Add your own Gitea** takes three short steps: its address, **It is on my own network**, and **It uses our own
certificate** (choose the certificate file your administrator gives you). Then `hae serve` asks once with all three.
The host's row opens the same two answers later; a host you are signed in to cannot be changed until you sign out. Its
sheet also takes the **sign-in app** your administrator registers for Haecceity ([TEAM.md](TEAM.md#on-your-own-gitea)), and then
**Sign in**. github.com needs no app: **Sign in** gives a code to type there.

### Knowledge and chats: the store

The section also shows the store (counts, size, path, last build) with **Open the map** and **Rebuild…** (it asks
first). Turning off chats on the map, or emptying the text of older chats, says how many chats it reaches before it
does it.

## Knowledge

The explorer of the project's knowledge map ([`KNOWLEDGE.md`](KNOWLEDGE.md)): the sidebar's **Knowledge**, the
palette, bare `/knowledge`, an outcome's **In the map** or a work line's **Show in map**.

- **The map** opens on five concepts, sized by what they hold, with the links between them: **Code**, **Documents**,
  **Conversations**, **History**, **Fixtures and examples**. "N drawn of M in the store" says how much is on screen.
- **Open in place**: click a thing (or select it and press Enter): its members unfold where it is, among the others.
  Below a package the view is a spine of where you are (**Where you are**: Map › Code › hae-core › src › …) with
  the file's symbols on a ring; **Open lines** shows the lines a thing cites, read-only. Esc goes one level up; at the
  map, Esc goes back to the chat.
- **The outline** beside the map is the same tree as a list (arrow keys, Enter); **Show the outline** / **Show the
  map**. At 390 px the outline comes first and the map is one tap away.
- **The inspector**: what it is, **Came from** (the files, git, a conversation, or the model, with the turn and the
  cited lines), its **Connections** by relation, **Talked about in** (the chats; **Open chat**), and **Ask about it**,
  which puts the thing's reference in the composer.
- **Find in the map** (`/`): results say where each hit lives; Enter lands on it in place. **Path** (P) between two
  things reads top to bottom with each relation.
- **Filter** what is shown by where it came from; **Only what your sessions added**.
- **Reject** on a thing the model named (a person's click only): it leaves at once and an **Undo** bar holds for 6 s
  before the store forgets it.

Every label and line is project or model text, shown as text with hidden characters escaped. When the core is off or
the project has no map yet, the engine's words are shown ("No knowledge map for this project yet.").

When this machine holds more than one project's store (`/knowledge me`), the map has a sixth concept, **Me**: your
projects, each with its repository, the branches you worked on and your cards, and a line between two projects when one
uses or names the other or both are one repository ([the rule](KNOWLEDGE.md#what-links-two-projects)); a project's
inspector says it in words. The map on screen is that of the open chat's project: for another project's own map, open a chat of it. In a chat with
no folder **Knowledge** is off.

## Team

**Before there is a team** (0.3.1): **Team** is always in the sidebar, and with no team open it is the **start page**,
one important thing per state: "A team follows work in a git repository" (this folder is in none), "This repository
has no remote" (with `git remote add origin <address>` to copy), "Teams do not work on <host>" (your own Gitea is
added first, in Settings › Team and forges), "GitHub Enterprise is not supported for teams", "Start a team for <owner>/<name>" with "Sign in
to <host> first" (with **Sign in** right there; **Check again** reads this machine only), "Start a team for
<owner>/<name>" (signed in: the team repository's address, suggested beside the working one and editable, a link to
the forge's page for a new repository, **Look at this repository**), and "Join the team your settings name"
(named there, never joined: **Look at this team**). **Invited to a team? Join it** opens **Join a team**
from every state (the address, an optional lead fingerprint). Under it, **People in this repository** "from this
clone's history": the author names as git has them, their commits and last day, never an e-mail address; "They are
not members". **Ask GitHub who can push here** (or Gitea) lists the forge's collaborators in a separate list, on
that click only.

**Look** sends `/team start|join <address> --plan` (the forge is asked about the repository, your role there, and
whether it is empty or holds a team; nothing is written) and draws the engine's plan: the facts, each step with where
it lands (**On this machine**, **On <host>**, **In your settings**) and its files, **Not done**, **End of the plan**.
**Start the team ↵** / **Join the team ↵** opens only after the end was on screen and 300 ms passed, from your own
pointer or a key whose focus arrived by Tab (as Review's approve); it sends `--confirm <hash>`. A repository that
already holds a team offers **Join this team**; one that is missing, holds other files or gives you read access only
says so ("Nothing was written anywhere"). A refused write says what happened at each place (on the forge, on this
machine, your settings); the result lists what to do next (the fingerprint to read out, the key to add, the branch
protection, how to invite: Haecceity sends no invitation) and **New chat ↵**, whose chats open the team. The host
takes the two writing verbs only from a paired browser a person uses (as `/config set`); [`TEAM.md`](TEAM.md)
"Signing in and joining" says what each step writes. Every name, login and forge sentence is shown as text.

With a team ([`TEAM.md`](TEAM.md) says what leaves your machine and what never does); bare `/team` or `/kanban` opens it too. The head says the team, your role, the last sync with **Sync
now**, work records waiting for your answer and files withheld with their reason. The views are tabs (arrow keys move
between them):

- **Map**: the explorer above with the team's five concepts, **People**, **Repositories**, **Cards**, **Concepts**
  and **Directives**. A person opens to repositories and cards, a repository to branches, cards and people, a card to
  sessions, branches and pull requests. The inspector says "Published to the team"; there is no Reject, Path or Open
  lines here, and **Find** searches what is loaded.
- **Board**: five lanes with their counts; chips `maybe N` (dashed: proposed, not confirmed), `stalled` (amber),
  `pinned by …`, `PR #88`; the **Unplanned** sessions per repository. Drag a card to a lane, or open it and use **Move
  to** and **Pin**: both send `/card pin <n> <lane>` (a person's own gesture only). The open card shows its lane
  history and **Show in map**.
- **Triage**: sessions grouped by repository and branch with the top proposal and its reasons; **Confirm**,
  **Another card…**, **No card**; the proposer's accuracy. Who may act is the engine's rule; a refusal is shown in its
  words.
- **Directives**: state (New, Live, Muted, Expired, Held), priority, author, dates; **Open as text**, **Mute**,
  **Allow** a held one; a lead's **New directive** (title, body, this repository or the whole team, Important).
- **Ontology**: concepts with lock and sessions; a lead's **Rename**, **Merge**, **Retire**, **Lock** (each
  confirmed in place) and the proposals and topics to approve; **Propose a concept** for anyone.

**The card question in the chat.** When the proposer suggests a card for a chat whose branch names none, a card
appears at the end of the chat after the first turn: `On card #42 "…"?`, its share of the vote and reasons, and
**Later**, **No card**, **Yes, link this chat**. It never takes the focus; Tab from the empty composer (or F6) reaches
it, and there Enter is Yes, `n` is No card, Esc is Later. A script's click or key answers nothing. Sending another
message takes it away and leaves a notification with the `/card <n>` that answers later.

A person's name opens their page in place: only what they published (repositories, cards, files, decisions, the day
of their last work record), never timing or usage; Esc goes back. Every title, label, login and directive is shown as
text; a directive is never rendered as HTML or Markdown.

## The desktop app (macOS)

On macOS the install line also puts **Haecceity** in the Applications folder of your home (`~/Applications`). It is this same page in
a window of its own, with no port, no link and no pairing. Open it from its icon, or with `hae app` in a project's folder.

- **The start.** From its icon the app opens on a new [chat with no folder](#a-chat-with-no-folder) and asks for no folder; `hae app` in a project opens a new chat there. It no longer
  opens the last project: the folders you had open are in [the sidebar](#projects-in-the-sidebar).
- **One window for all projects.** **File › Open Folder…** (⌘O), **Open Recent** (ten folders) and `hae app` while the app runs open the project in the window in
  front. **New Window** (⌘N) is a second view of the same projects, with a new chat of its own. A chat open in the other window has a mark, and a click on it brings that window
  forward. The title bar shows no text; the Dock and Mission Control name every window Haecceity.
- **Your keys.** Opened from the icon, the app asks your login shell once for its settings, so keys and programs such as `npx` are
  there. When it could not, a new chat and the set-up say so: quit, and run `hae app` in a terminal.
- **Closing the last window**, or quitting, while a turn runs or a terminal is open asks first and names the project ("A turn is running in tamarind.", "Something is running in 3 projects."); Enter
  and Esc keep the window. Closing another window stops nothing. Every chat is saved.
- **When an engine stops**, the page says "The engine stopped. Your chats are saved up to the last step." with **Start again**, for that project alone.
  **View › Reload** loads the page again and stops nothing.
- Links of an answer open in your browser, web and mail links only.
- **To update it**, click **Update** ([A new version](#a-new-version)). If the app and `hae` are of two versions, the page says "Haecceity was
  updated. Quit it and open it again.", with the install line and **Copy** for when that does not help.

Limits: the window saves no files, so export the team's board with `hae team export`. The app is not signed by Apple, so there is no
app to download with a browser; the install line is the only way to get it, and **Update** renews it. After an update macOS may ask again for access to
Documents, Desktop or Downloads. Opened with `hae app`, it may show a plain icon in the Dock. An app moved out of `~/Applications` is no
longer updated, by **Update** or the script, nor removed by the script. YOLO is not offered in the app. On Linux there is no app yet: `hae app` says so, and `hae serve
--open` is the way.

## A new version

Once a day Haecceity asks GitHub whether a newer stable version is out. The page never asks: `hae serve` or the app's engine does, when a page
connects, and says what it learned at the next connection (a reload, or the next start). At the foot of the sidebar there is then one line:

| Where | What the line has |
|---|---|
| The desktop app | **0.3.3 is out**, **Update** and **What changed** (the release's page, in your browser) |
| A browser | **0.3.3 is out**, **What changed**, and "To update, run `hae update` in a terminal." with a button to copy the command |

**The button is in the app only.** A browser's page is whoever holds its pairing, which need not be you; whoever started `hae serve` has a
terminal. `hae serve` refuses the request itself, so a changed page gains nothing.

**Update** in the app asks once: "The new version is downloaded and checked. Then Haecceity closes and opens again with your projects.
Your chats are kept." It names the turns that run and what is not kept (the message you are typing, messages that wait for the turn to end).
After **Update and open again** you can go on working while the line says **Updating to 0.3.3…**. Then the window looks for itself whether `hae` and
the app are both of the new version, asks before it stops a terminal or anything in another window, and opens again with your projects, not on the chat that was open.

| The line or About says | Meaning and what to do |
|---|---|
| **Not updated. Run `hae update` in a terminal to see why.** | The old version is still there. **Settings › About** shows the installer's last lines |
| **Could not check for a new version. Try again later.** | GitHub did not answer. **Update** is there for another try |
| **0.3.3 is installed. Quit and open Haecceity to use it.** | You kept the window, or the app itself was not renewed |
| **Haecceity was already updated. Quit it and open it again.** | A terminal's `hae update` was first |
| **No newer version is known. Haecceity asks once a day.** (About) | Nothing newer was heard of; it is not a promise that there is none |

- **The first start** shows, in the line's place, what is asked and how to switch it off, with **OK**. Nothing is asked for a day. When `hae serve` is the first
  to start, its terminal says it and the page does not.
- **Closing or reloading the window that updates stops the update.** A new `hae` with an old app can be left; then use the install line.
- **To switch it off:** **Settings › About**, **Tell me when a new version is out**, or `HAE_NO_UPDATE_CHECK=1` where Haecceity starts. `hae update` in a
  terminal works all the same.
- A Haecceity built from source asks nothing and has no line; About shows the install line.

The request goes to github.com, carries the name `Haecceity` and no version, key or sign-in; GitHub sees your network address. The same in short,
with `hae update`: [Updating](site/en/updating.md).

## Themes

The page follows the system's light or dark setting. The palette (⌘K) offers the other two of **Switch to the dark
theme**, **Switch to the light theme** and **Follow the system theme** (kept in this browser).

## Several tabs and windows

Every tab of a paired browser can open a chat: a new tab opens a new chat, a link from the sidebar (or
`?session=<id>`) opens that one. Two tabs on the same chat show the same transcript, including a prompt sent from the
other tab and a turn already running; an ask answered in one tab closes in the other. At most `--max-sessions` chats
of a project are live at once (default 4): past that an idle one is closed (saved), or the server answers "too many live sessions;
close one first".

## Reconnecting

If the connection drops, one banner says "Reconnecting to `hae serve`, next in N s. Your session keeps running
there; nothing is lost." with **Retry now**; when it is back, "Connected again. Nothing was lost." and the page replays
what it missed (nothing lost, nothing twice). The draft stays editable. After a server restart the pairing ends (see
Pairing).

## In the terminal only

The page takes two kinds of secret: a model provider's key, in the set-up, and the value a server needs, in
**Settings › Connections**. Each is sent once to `hae serve` on this machine over the paired connection (not encrypted;
it does not leave this machine), written to a file only you can read and never sent back. Signing in to a server or a forge is in
the page too, and `hae mcp login` and `hae forge login` still do the same. In the terminal only:

- `hae mcp import`: copy the servers of another tool.
- The other `skills` commands (`check`, `update`, `uninstall`, `search`). A skill is installed in **Settings › Skills and
  plugins** as with `hae skills install`, except that the page takes a folder's whole path and never installs a skill the
  scan found something dangerous in. It waits in **Review** either way.
- Provider keys from the environment: set them where `hae serve` runs and restart it (a key typed in the set-up needs
  no restart). `hae key set|list|remove` manages the key file from a terminal.

**Who can change a setting.** Only a person: a paired browser (from a real click or key, like a trust decision) or the
terminal. `hae run`, `--auto`, an editor over ACP, a `hae serve --stdio` client and anything a model does (its answer, a
subagent, a skill or a project command's text) cannot. The page never writes a project's files, the trust store, the
memory files or a path that comes from what it sends, and a file that is a link, writable by other users or not valid is
left byte for byte as it was. The registry has a switch of its own (**Look for servers in the registry**).

**In the terminal UI**, `/config` shows the settings, and `/config set <key> <json>` changes these:

| Key | Values |
|---|---|
| `model`, `knowledge.model.model` | a model the model picker lists (`knowledge.model.model` also `null`: the chat's model) |
| `ui.favorite_models` | a list of at most 64 model ids (the picker's star writes it) |
| `fallback_models` | up to 8 such models |
| `default_agent` | an agent you can start in (`/agents`) |
| `tui.permission_mode` | `manual`, `accept-edits`, `plan` or `auto` (the mode new chats start in); **never `yolo`** |
| `knowledge.model.mode` | `turn_end` or `off` |
| `knowledge.enabled`, `compaction.auto`, `learn.ledger`, `lsp.enabled`, `verify.remind` | `true` or `false` |

Everything else is changed in the page or in the settings file.

## Security, in plain words

- **This machine only**: the server listens on 127.0.0.1 and refuses any other `Host` or `Origin` (open `http://localhost:PORT/`
  and it answers `open http://127.0.0.1:PORT`).
- **A one-time link**: pairing takes the printed secret, once, within 5 minutes; anyone else needs a new link from your
  terminal, and the terminal tells you each time a browser pairs.
- **No cookies**: the token is sent by the page itself; another website you visit cannot ride on it, open the socket or
  show the page in a frame.
- **A paired page reaches all your projects**: the titles and chats of each project on the list, the names of your folders (and any of them as a project, whose
  code still waits for trust), and a shell. **Folders in the page** and **Terminals in the page** take the last two away; on a port the agent's commands can reach, the
  page has one project and neither.
- **The page is not the gate**: `hae serve` checks every answer and every trust decision itself (who sent it, once,
  for the item and hash shown); the page only shows them.
- **Trust needs your own click** on a page you opened (a real pointer or key, after reading to the end): no script,
  `--stdio` client, editor or URL can approve project code.

`--open` gives your browser a small file with the link in it, not the link itself, because every user of the computer can
list the arguments of a program. The file is in `pairing/` of the data folder, readable by you alone, closed to the
agent's commands, and removed after ten seconds. If the browser comes later than that, or may not read hidden folders (a
browser installed as a snap), open the printed link.

Known limits: a program running as your user can read the printed link (or the file of `--open`) and pair
first; the "paired a browser" line is the signal. The token lives in the page's storage, so the page allows no inline
or remote script (CSP). No TLS: loopback only, by design.

## What is alpha, known limits

- Look and wording may still change. Tested in Chrome on macOS only (see Status).
- Not shown because the engine does not send it: tool durations, per-message times, a trust item's "first seen" date.
- A chat that is open in a terminal gets the terminal's title back when the terminal saves it next.
- A command line (`/review …`) appears only in the tab that sent it; a turn a command starts can mark a waiting prompt
  as started one turn early until the turn ends (the transcript is right afterwards).
- What is attached to a queued prompt cannot be changed, and a queued prompt cannot be turned into a steer. A window opened
  while prompts wait shows them without the number of attachments.
- A steer does not start the turn's step limit again. Search and a team record show a steered turn by its first message.
- A reload forgets which message you were editing (the words stay), and a text file attached from your computer has to be attached
  again.
- A picture of more than 48 megapixels shows its name and size until you open it.
- The limits of the terminals are [with them](#a-terminal-under-the-chat).
- **Projects.** A chat moves from no folder to a project, never between projects or back. A chat that runs in a project this page has not opened since it was loaded has no dot, and then
  **Take off the list** does not know that it runs. Whether **No folder** is folded is not kept. The page was tried with several real projects in Chrome alone, and the app by its tests alone.
- **The folders of keys are the ones Haecceity knows.** A key kept somewhere else is asked about like any folder.
- A long chat read in each of four projects within ten minutes uses more memory than the app's budget for one (about 485 to 585 MB by calculation, not measured).
- In a chat with no folder a `.gitignore` in your home holds for `list`, `glob` and `grep` in its folders: with `*` in it (dotfiles kept in git) they find nothing.
- An update from the app was tried once on a Mac against a stand-in for GitHub, never from a real release. The page has no "check now": `hae update --check`
  in a terminal asks.
- Updating and removing skills, importing servers and every secret but a model provider's key and a server's value stay in the terminal
  (above); the settings the page does not change are listed under [Settings](#settings).
- The set-up's key crosses from the browser to `hae serve` unencrypted, on this machine only (root can read loopback
  traffic); a key is not wiped from the browser tab's memory; a page that was taken over can replace or remove a saved
  key, never read one. A browser may still offer to remember the field: decline.
- The licences of what the page bundles: the palette's **Third-party licences** (`/licenses.txt`).
  The licences of the program's own libraries: `THIRD-PARTY-LICENSES.md`, which the
  install line puts in `~/.local/share/hae/licenses`.

## Troubleshooting

| You see | Meaning and fix |
|---|---|
| `hae: no API key found: set NVIDIA_API_KEY (tried: NVIDIA_API_KEY)` (exit 1) | The main model's provider has no key: save one (`hae key set <provider>`, or export the variable), or pick another model (docs/PROVIDERS.md) |
| `hae: cannot listen on 127.0.0.1:N: Address already in use (os error 48)` (exit 2) | Another program uses that port: pick another `--port`, or omit it. `29760 to 29775`: all sixteen are taken, so stop a `hae serve` or name a port |
| `hae: --yolo needs a git repository, so its changes can be reviewed and undone` (exit 2) | `--yolo` outside a git repository (or as root): drop `--yolo` or use a repository |
| "That pairing link was already used or has expired. …" | Press p then Enter in the terminal and open the new link |
| "This browser's pairing ended (hae serve restarted?). Open a new link." | The server restarted: open the link it printed |
| "hae serve refused this browser. Open a new link." | The token was refused: open a new link |
| `pairing refused: open the newest link the terminal printed` (a page from an old link) | Use the newest link |
| "Reconnecting to hae serve…" | The server stopped or the network dropped: start it again, or **Retry now** |
| `Haecceity does not open this folder: it holds keys. The page opens a chat with no folder.` | `hae serve` was started in `~/.ssh` or the like: start it in a project |
| `… is not empty: Haecceity keeps it empty for chats with no folder. Move what is in it away.` | Something was put into `~/.local/share/hae/no-project`: move it away, and start again |
| "Four projects are working, and that is the most at once. …" | Wait for one, or stop one |
| "folder not found" beside a project | It was moved or renamed: **Find the folder…** |
| "Haecceity was updated. Start it again to open tamarind." | `hae` was replaced while this one runs: stop `hae serve` (or quit the app) and start it again |
| The sidebar has one project and no folder icon | `hae serve` listens on another port than its sixteen: leave out `--port` ([the port](#start)) |
| `open http://127.0.0.1:N` | You opened `localhost` or another name: use the printed `127.0.0.1` address |
| **Review** with a count in the sidebar | Project code or a memory write waits for your decision |
| **No key for <provider>** in a turn | The chosen model's provider has no key: **Set it up here**, or choose a model that has one |

## Scripts and editors

### `hae serve --stdio`

The same JSON-RPC protocol as the page, one message per line on stdin/stdout, with no web UI
and no pairing. It never decides trust. Example:

```sh
printf '%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"wire":1,"client":{"name":"me","version":"1"},"capabilities":{"interactive":true}}}' \
  '{"jsonrpc":"2.0","id":2,"method":"session/open","params":{}}' | hae serve --stdio
```

A client that declares `"auto_respond": true` in its capabilities gets the asks answered by the policy of
`hae run`; trust items stay pending.

### `hae acp` (editors)

`hae acp` speaks the [Agent Client Protocol](https://agentclientprotocol.com/) on stdin/stdout so an editor that
supports it is the front end: chat, tool calls with their diffs, permission asks answered in the editor, plans and
questions as options, cancel, the mode, model and thinking level. The editor starts it in the project folder; it takes
`--model` and `--agent` but no `--yolo`. An editor never approves project code: such items are named with where to
approve them (`hae` or `hae serve`), and remembered approvals count. `/new`, `/resume` and `/branch` are the
editor's own.

Zed (**not run here**; from Zed's external-agents page): add to `settings.json`

```json
{ "agent_servers": { "Haecceity": { "type": "custom", "command": "hae", "args": ["acp"], "env": {} } } }
```

Zed's command palette `dev: open acp logs` shows the exchange; Haecceity's log is `<state_dir>/log/hae.log`.
