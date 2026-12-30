# Changelog

All notable changes to Haecceity are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.3.2] - 2026-12-30

Haecceity 0.3.2 adds a desktop app on macOS (a preview on Linux), all your projects in one sidebar, chats that need no folder, a terminal in the web page, files and pictures with a message, steering a running
turn, going back in a chat, and subagents you can start yourself. It is still alpha: commands, settings and on-disk formats
may change before 1.0. To install it, or to update from any earlier version, run the install script (the line at the end of these
notes, and in the README). **The first update from 0.3.1 is by that line**: 0.3.1 has no `hae update` command. On Linux, run the line
once also if you later update with `hae update`: it adds no desktop app where there is none. Read "Changed" first: some things
you may use behave differently.

### Added

**Settings**

- **Agents and commands of your own are made in Settings › Agents and commands**: add, change and remove them, and change a
  built-in agent (its model, instructions, steps, …) with a Reset on each value. Adding one, and a change to what it is told
  or may do, asks first. One made as a file, or a project's, is listed and not changed there. A new agent or command is used
  by the next chat, and the web page's `/`, Tab, `@` and model lists show it at once (the terminal interface: after a
  restart). **Open Permissions** on an agent's sheet opens that agent's rules.
- **39 more settings are changed on the Settings page**: the checks (with the check command), the helpers of subagents, the web
  limits and your own search server, extra instruction, skill and plugin files, plugins turned off, the team's limits and
  directions, and whether a project's agents, commands and hooks are read. A change that makes Haecceity less careful asks
  first, and says what it does in words.
- A row that the page does not change says why, not only "Not in this page yet".
- A list (never these sites, files that do not count, …) changes only your own entries; a project's are shown with where they
  come from and are not copied into your settings.
- A provider's address, waits and limits say that they apply the next time Haecceity starts, which is what happens.
- The page does not remove, hide or turn off the agent new chats start in, does not change an agent or a command made as a
  file, and does not add a field of a provider nothing defines.
- **One model's settings** (Settings › Models, under More): the window, the longest answer, temperature, extra request fields,
  extra instructions and the rest, for any model you choose. Extra fields and instructions ask first.
- **A provider's screen** (Settings › Providers and keys): its address (behind **Change**, asked first, not while its key is
  held), whether it talks like OpenAI or Anthropic, the Claude plan's settings, and its own waits and requests a minute.
  Its headers are listed by name and not changed.
- **Add a provider** (Settings › Providers and keys): a name, an address, OpenAI or Anthropic, with a key or without. The
  page shows the address and asks before it saves; the key is added on the provider's screen and is sent only to that
  address. Chats use it after Haecceity starts again. A provider of your own in the settings file that has no
  `api_key_env` now also takes a saved key; without one it is used with no key, as before.
- **Permission rules are changed in the page**: your rules and the rules of an agent are added, moved and removed in Settings
  › Permissions; a project's and Haecceity's own are listed as they are. A change that makes Haecceity ask less waits for your
  confirmation. A change writes the whole list again: comments written inside the rules block of your file are not kept.
- **Settings › Isolation only tightens**: Turn it on, and Move inside for a program started outside it.
- **Code helpers, on the page:** add, change, turn off and remove your own hooks; add your own language server, turn one
  off, and set how long an edit waits for it. A hook or a program is shown to you before it is saved.
- **Install a skill from the page** (Settings › Skills and plugins): you see its files and what the scan found first; it
  waits in Review until you approve it. A dangerous one is not installed from the page.
- **Also on the page:** skill and plugin folders, a switch for each plugin, the terminal UI's keys, how an MCP sign-in
  registers, and the MCP registry's address.

**Your messages**

- **Files, folders, pictures and web pages go with a message**: the **+** beside the message box, a drop or a paste on the page,
  `/attach` there and in the terminal, `@path` in any message. At most ten things a message; what cannot go is said with its reason.
- **Pictures** work on every provider with a model that reads them, not only on Claude, and also come from the agent's `read` and
  from an MCP server's tool. The page shows them. `models.<id>.images` says yes or no for a model Haecceity does not know.
- **Steer**: change what the agent does while it works, with ⌘ Enter on the page, Ctrl+S in the terminal, or `/steer`. Enter still
  queues, and Esc still stops.
- **A waiting message** can be changed or removed on the page.
- **Prompt snippets**: keep a prompt under a name and send it with `/<name>`. The agent can propose one; you decide each time.
- **`/btw <question>`** asks a side question while the agent works. The agent does not see it and nothing of it is saved.

**Going back**

- **`/rewind`, `/undo`, `/redo`** take turns out of the chat and put back the files the agent's edit tools changed, and
  **`/retry`** asks the last message again. In the terminal, Esc twice opens the list; on the page, **Edit**, **Go back**, **Try again** and
  **Branch from here** stand at each message. What will change is shown first.
- **`/branch --at <n>`** continues in a copy of the chat up to turn `n`.

**Projects in the sidebar, and chats with no folder** (the page and the app)

- **All your projects are in the sidebar, each with its chats.** Click one and it opens beside the others; a dot says which chat waits for you, runs or failed.
  Pin a project, rename it, put it in your order, or take it off the list with **Undo**. **Go to anything** (⌘K) finds the chats of all of them.
- **A chat needs no folder.** The app opens on one from its icon, and so does `hae serve` in your home folder. It works from your home folder and asks before it
  looks into a folder, changes a file or runs a command. Only Manual and Plan are there. **Move to a project…**, in the chat's menu, gives it a folder later, once.
- **Open a folder without typing its path**: with the system's own picker in the app, or in a browser with a chooser that shows the folders of the computer Haecceity runs on.
  `folders.browse` (Settings › Isolation › Folders in the page) limits the chooser to the folders that have chats.
- **Your home folder, the folders of your keys and Haecceity's own are never opened as a project** from the page or the app.
- **Up to four projects work at once**, besides the chats with no folder. One with nothing to do for a minute goes to sleep, and opens again when you open one of its chats.
- **A project whose folder you moved** keeps its chats: **Find the folder…** says where it is now.

**Desktop app and terminals**

- **The desktop app** (macOS; on Linux a preview): the same page in a window of its own, with no port and no pairing. The install line brings it, `hae app` or
  its icon opens it. On macOS its title bar has the three buttons and no text; the projects and their chats are in the page's sidebar.
- **On Linux the app is a preview**: built and smoke-tested on CI under X11 only, Wayland untested, not yet tried by a person. The install line puts it in the applications menu; it needs WebKitGTK 4.1, which `hae` does not.
- **New Window** is a second view of the same projects and chats. Closing a window that is not the last stops nothing, and **Reload** no longer
  stops what runs. The question before the app closes names the projects at work.
- **A terminal under the chat** on the page and in the app: a real shell of your account, up to eight in tabs. The terminal icon in the
  lower right corner of the chat opens and closes it, and so do Ctrl+` and `/terminal`. The agent cannot read it or type in it. **Send to chat** and **Put in terminal** carry text across, each by your own hand.

**Subagents**

- **`/task <what to find>`** runs one task in `explore`, a built-in subagent that only reads; `@<agent> <task>` runs one of your own.
  The model can hand off work too.
- Read-only subagents run at the same time (three; one on NVIDIA and local servers). One turn may start eight, with a limit on their
  time and tokens (`subagents` in your config). The terminal and the page show each one's step, files and cost.

**Commands**

- **`/context`** says what fills the model's window, by part. **`/tasks`** lists this chat's subagents and background commands, and stops a command.
- **`/copy`** puts the last answer, or its last code block, on the clipboard, also over ssh.
- **`/permissions revoke`** takes back an "always".
- **`/skills reload`** makes the running chat see a skill you installed or edited.

**Settings, on the page**

- **Settings is new**: every setting is a row that says what it does, where its value comes from and when a change applies, with Undo
  and Reset. A change that loosens a protection asks first and is said again at the next start.
- **Sign in from the page** to an MCP server, github.com or your own Gitea; type a server's secret once (it is kept in a file of its own that no
  tool or command reads); add a server by its address or its program; add your own Gitea with its certificate.
- **Every chat can be renamed**, open or not.
- **About** shows Haecceity's logo with the version and the build that run, how to update, the project's licence and a button to the documentation.
  It says when page and engine are of different builds. **Check the setup** is now in Server and data. The licences of the libraries are in
  `~/.local/share/hae/licenses` and under **Third-party licences** in Go to anything.

**MCP servers**

- A server's **prompts** are commands (`/server:prompt`); their text is shown to you before each use. Its **resources** are listed
  with `@server:` and go with a message, and the agent can list and read them. A result that is only structured data is shown; it was empty.

**The knowledge map and teams**

- The map reads **Java, Kotlin, Ruby and PHP**, and the packages of Maven, Gradle, gems and Composer.
- A commit that holds a part of a chat says so: `partly from this chat: 3 of 5 runs of its lines`.
- A chat's place names the lines it changed and says whether its work record is with the team; the terminal's map does it too, and
  shares notes and chosen lines there.
- **A note can become an issue** on GitHub or your Gitea (**Open an issue…**, `/card new --forge --from <note>`), after you saw exactly
  what is posted.
- **`hae team export`** writes the board as one HTML file.
- An excerpt of a chat can be shared, one gesture each, once `team.chats.share` is `"excerpts"` in your own config.

**Updates**

- **Haecceity tells you when a new version is out**, with one line in the terminal, in `hae serve`, `hae doctor` and `hae --version`. Once a
  day it asks GitHub for the newest stable version. It sends nothing about you or your work, not even your version, and never asks at the first start. Switch it off with
  `update.check` in Settings, or with `HAE_NO_UPDATE_CHECK=1`; a project cannot change it.
- **`hae update`** updates to that version when you type it, with the new release's own installer, in the folder `hae` is in.
  `hae update --check` only asks. Nothing is ever installed by itself, and a `hae` you built from source asks and replaces nothing.
- **In the desktop app the line has a button.** **Update** asks once, saying what stops, then installs the new version and opens Haecceity
  again on the project you were in; your chats are kept. A page in a browser shows the version and the command to copy, never a button. The same is
  in Settings › About, where the switch **Tell me when a new version is out** is too.

**For a screen reader**

- **`tui.screen_reader: true`**, or `HAE_SCREEN_READER=1` for one run, makes the terminal linear and quiet: every line starts with a word
  that says what it is, and nothing changes unless something happened.

**Documentation**

- **Documentation in English and Spanish** in `docs/site/`: forty-two short pages in each language, from the first chat to a team, with the lists of
  slash commands, `hae` commands and settings. `scripts/check-site-docs.py` compares them with the program.

**For developers**

- `hae web search --json` and `hae-search` answers have a schema file; `scripts/measure-app/measure.py` measures the desktop app; the events
  count the prompt tokens a provider read from its cache (`usage.cached_tokens`).

### Changed

What you may have to do something about:

- **Before you update: a `~/.local/bin/hae` that is a link you made yourself stops the install line.** Remove the link and run the line again.
- **The install line also installs the desktop app**: on macOS, and on Linux as a preview. Put `HAE_NO_APP=1` before `sh` to leave it out (on a server, say).
- **A chat you went back in cannot be opened by Haecceity 0.3.1 or older.** Every other chat still can. A branch of it can too.
- **The agent can no longer run `git config --global`**, `git lfs install` or anything else that writes your global git settings: the command
  gets "Operation not permitted". Run it yourself, or set it for the project (`git config`).
- **Over ssh, the team repository's git runs without your forge sign-in, and uses your ssh key alone.** It runs no program that a git
  setting names, and takes only proxy, certificates and address rewrites from your global settings. If you used `core.sshCommand`
  for it, put the same in `~/.ssh/config`.
- **Commands no longer get `STY` and `TMUX`**, and cannot reach your `screen`, `tmux`, `zellij`, `dtach`, `abduco` or `tmate` sessions, nor kitty's or WezTerm's private sockets. A script
  that asks "am I in tmux" is told no. Sessions a command starts itself are its own, and the next command cannot reach them.
- **The agent's commands and tools can no longer read your browsers' folders.** A command that needs your own browser profile (a
  downloader that borrows your sign-in, `mkcert -install` for Firefox): run it in your own terminal, or start that session with
  `HAE_ISOLATION=off`. On macOS a command cannot use a `WKWebView` or a background download either.
- **`hae serve` takes the first free port of 29760 to 29775**, not any free one. `--port 0` does what it did. A `hae serve` that the agent
  itself starts needs `--port`.
- **Java, Kotlin, Ruby and PHP are on by default. A `knowledge.languages` list of your own** needs `"java"`, `"kotlin"`, `"ruby"` and `"php"` added.
- **A command file of yours named `copy` no longer runs** as `/copy`: the name is Haecceity's. Give the file another name.
- **An agent of yours named `explore` changes the built-in one and no longer widens it**: its `permission` and `tools` are ignored, with a
  warning. Give it another name to keep its tools.
- **`hae` ended by a signal exits with 128 + the signal** (143 for TERM, 129 for HUP), after stopping every command it started. A script that
  checks the exit code of a killed `hae` may need the new number.
- **A server of your list that has no folder of its own is asked once in each project** (the `npx` ones too). Approvals you gave before ask again once.
- **`@path` sends a text up to its first 2,000 lines or 50 KB** and says what is missing; it sent all of it. A binary file is refused.
- **A project can no longer move your prompt to another provider by naming a model.** It is ignored with a warning; set the model in your own config.
- **A server that is not on this computer can no longer name an address of this computer as its sign-in page.**
- **`hae run` prints one more line break after a tool call** in its text output.

What you will notice:

- **The app no longer opens the last folder, or asks for one.** From its icon it opens a chat with no folder, and your projects are in the sidebar.
  `hae app` in a project's folder opens that project, as before.
- **Each project has an engine of its own**: a process that starts when you open the project and ends after a minute with nothing to do. In your
  list of processes there may be five of them.
- **`hae serve` shows all your projects**, not only the folder it was started in. That folder joins the list and its new chat opens; started in your home folder it opens a chat
  with no folder. With another `--port`, the agent's commands could reach the page's port, so it shows only the project it was started in, as before.
- **"For this chat" is no longer offered for your home folder, a folder that holds your keys (`~/.ssh`, `~/.config`, …), one above them, or one
  with `*`, `?` or `\` in its name.** A yes there is for once; every other folder still offers it.
- **An edit of anything under a hidden file or folder of your home (`~/.config`, a dotfile) is asked each time with its change**, also after
  "for this chat"; looking into a hidden folder of your home asks each time too.
- **The third-party licences left Settings › About.** They are under **Third-party licences** in Go to anything (⌘K) and **Licences** in the app's menu.
  About now says "MIT licence, Copyright (c) 2026 rpribau", and its one link to the guides is **Documentation**.
- A chat that a command started has the line you typed as its title and in search, not the text the command stands for.
- `/search` and the agent's search of past chats find what you typed, no longer the files and pages you attached.
- In the terminal's map, `s` on a note shares it (it changed the scope) and `p` on a chat shows its record (it asked for a path).
- Turn numbers in the terminal leave out commands such as `/status` and Haecceity's own reminders.
- **The pictures of a chat are kept beside it**, not inside its file. Old chats move when you open them; 0.3.1 can still open them, without those pictures.
- Calls of one step that change something run one at a time.
- A subagent's row, its question and `hae run` name the subagent. The model gets its report as text to check, not as instructions.
- A program or a setting is named by its place in the page (Settings › Web), not by a key of a file, wherever the page can change it.
- A long answer no longer slows the page while it is written.
- In the desktop app an answer that streams is updated 20 times a second, not up to 60, to use less CPU. The browser is as before.

### Fixed

- **The web page's styles are applied in one written order** (T147-001): "Forget this chat…" is red again, "Share with the
  team" is one column on a narrow screen, the text boxes of notes and snippets have their space back, and the registry
  results, the Gitea confirmation and the Go back sheet look as approved. The steps of "Add your own Gitea" and of "Add a
  provider" no longer take each other's look (T147-002). In the map, a concept's count stands directly under its name
  (T147-003).
- On macOS, two programs started at the same moment could leave a chat that never ended and a `hae serve` that waited for
  ever at Ctrl+C: one kept the other's output open.
- **An idle chat no longer wakes for the local web index**, which is opened at the first search or page.
- **An update that stopped half-way can be finished (T140-002).** Where `hae` is new and the desktop app is old, `hae update`
  and `hae doctor` say so, `hae update` renews the app, and the app's screen tells you to run it.
- You can scroll up in an answer that is still being written, by however little; a lower window or a growing draft no
  longer stops the following. Names on the knowledge map no longer lie under its key hints and legend.

- Stopping a command stops everything it started: Esc, a time limit, a hook, the end of `hae`, or a signal to it.
- On Linux a command can start `ssh-agent` (and other programs that close their memory) inside the isolation.
- `hae serve --permission-mode` and `hae app --permission-mode` are used.
- The terminal sends `/team status`, `/kanban` and other commands the engine answers while a turn runs.
- A message sent right after **New chat** reaches the new chat.
- A stopped MCP server is gone, with what it left behind.
- When git was slow, the team said your project was outside its scope and kept no work record. It waits longer, and says when git did not answer.
- The team's words: a card keeps its issue's lines, `hae team withdraw` takes a card's key, a comment on another repository names it, a
  teammate is named by login, "1 group omitted", and the card question says whether the words are in the title or the text.
- A `grep` that found nothing no longer leaves a reminder that a command failed. A refused read of a stored key says the right reason.
- A folder that turned into a link while a write was asked is named.
- Tokens of a subagent you interrupted are counted.
- Settings no longer stays on "Reading the settings…", and an approval shows the program it approves.
- Two processes no longer damage each other's web index, and two crawlers no longer ask for the same page twice. A search says when a site's
  own delay let it read one page only.
- The set-up takes any model a provider offers.

### Security

- In a chat with no folder every change to a file is shown and asked, whatever was allowed before, and so is every call to a
  tool of a server of yours. A change to a folder of keys or a shell's start file is asked in every chat (yolo aside)
  (T146-003).
- On macOS, the data volume (`/System/Volumes/Data` and the folders above it) counts as above your home (T146-001).
- More folders of keys and sign-ins are never open for a whole chat: `tea`, `glab`, Copilot, Gemini, Ollama, fly,
  Supabase, hcloud, Stripe, fish, Bitwarden and others (T146-002).
- A command of the agent reads nothing of Haecceity's own data and state folders (chats' saved tool outputs, memory
  notes, forge and web caches, traces and the rest), but for a chat with no folder's own folder, installed skills and one
  git file it needs (T146-004). A `hae` that a command starts cannot read them either.
- `/knowledge` in a chat with no folder gives the true reason, and `hae serve` no longer names a folder it refused and
  says when it shows one place alone (T146-005, T146-006).
- The desktop app's question before closing names every project where something runs.
- **A command of the agent can no longer act as your browser or on your screen.** It cannot connect to the ports of `hae serve`, read or
  write a terminal it did not make, or type into a running multiplexer. `hae serve --open` no longer shows the pairing secret in the
  process list.
- **The agent's `write` and `edit` ask, in every mode, before they touch** Haecceity's own folders, the running `hae`, the desktop app or macOS's launch
  agents. With `--auto` they are refused.
- **Your global git settings and `~/.local/bin/hae` are closed to commands**, and the install line checks every file where no command can write
  before it puts it in place.
- **What starts outside the isolation is judged harder**: a listed hook that runs `git` starts inside; `eval`, `find -exec`, quotes, `~/…` and other
  starters no longer hide a program; a program that a command planted on your `PATH` is not run.
- **What a file, a page, a server or a tool returns cannot pose as you or as Haecceity**, in the chat, in `/btw`, in `/compact` or in the system prompt. A
  server's instructions are capped.
- A picture is measured as it is drawn, and a file attached to one chat is not found from another.
- A secret that a server repeats is hidden before the model sees it. An address is always shown with the host it connects to.
- A value saved from the page, `/config set` or `hae setup` can no longer name a file or a variable (this was open in 0.3.1).
- A work record names no commit whose every file `team.redact` keeps out.
- **A project's command can no longer run a shell part with no Review** by writing it around an argument (``!$9`…` ``; this was
  open in 0.3.1). What runs is what the template writes; what you type is data, one word per `$1`, and never runs.
- A confirmation that removes an entry shows none of its secrets, a map of free names in Settings serves and logs none, and
  Settings no longer offers Claude Code as the form of messages or chooses the folder your Claude login is read from.
- Settings does not turn off the only agent new chats can start in, and editing a value a project sets no longer copies the
  project's into your file.
- An edit of a hidden file or folder of your home is asked every time with its change; more
  start files, wallets, messengers' sign-ins and tools' tokens are key places; a folder's name can no longer add lines to the
  system prompt (T148-001 to T148-003).
- **Security (T140-001): the installer takes tools from the system's folders only.** `hae update` no longer puts the install
  folder on the installer's `PATH`, and `install.sh`, however you run it, finds `curl`, `tar` and the rest in `/usr/bin`, `/bin`,
  `/usr/sbin`, `/sbin` (and NixOS's system folder) and nowhere else, and its `curl` no longer reads `~/.curlrc`. If yours come
  from snap or Homebrew only, install them with your system's package manager.
- **Security (T140-003): a command of the agent cannot write the default folders of an update.** `~/.local/state/hae` and
  `~/.local/share/hae` are closed to it also where your terminal's `XDG_` folders are others than the desktop app's, and an
  update's lock left by a program that died no longer holds the next one back.

**Settings page, security**

- A rules list put in another order is judged by what the move does: one that loosens a rule asks and says which.
- A key from a variable of your computer is never sent to a provider's or a search server's address that was set from the
  settings page, by any later start; only a key saved for that address is. How a forge with a token variable is reached is
  changed in the file.
- An agent's "Ask first" that would undo a "Never allow" asks; so does a new key for the mode cycle or for sending.
- Two new providers differing only in case are not added together; a long address that does not parse is not said back;
  a new language server can be added; a provider's confirmation shows the port.

### Known limits

The limits of 0.3.1 still hold, but for those marked there as fixed or changed in 0.3.2. New with this version:

**Projects and chats with no folder**

- In a chat with no folder a command you allow can read and change files anywhere in your home folder, `~/.ssh` among them. The isolation protects what it protects in a project.
- Such a chat keeps no copy of the files it changes, so going back puts none back. It has no knowledge map, project memory or team, and it cannot be forgotten until it is in a project.
- Allowing the edits of a chat with no folder covers every file in the folders you allowed.
- A chat moves once, and only from no folder into a project.
- A folder you found again keeps its chats, but not its knowledge map, its tasks or your trust in it: those belong to the old place.
- `hae` started in your home folder in a terminal is as before: the home is the project there, and is read without asking.
- The folders of keys are the ones Haecceity knows (`~/.ssh`, `~/.aws`, `~/.config` and others). A folder with secrets under another name is asked for like any folder.

**Desktop app**

- macOS, and Linux as a preview (built and smoke-tested on CI under X11 only, Wayland untested, not yet tried by a person). It needs
  WebKitGTK 4.1 there (`libwebkit2gtk-4.1-0` on Ubuntu and Debian).
- On macOS it is not signed by Apple: the install line is the only way to get it. After an update macOS may ask again for access to
  Documents, Desktop or Downloads.
- An update from the app opens one window again, on the project you were in and not on its chat; a message you were typing is lost, and the question says so. Closing
  or reloading the window that updates stops the update: if the app then says it does not fit its engine, run the install line again.
- When macOS or a missing right keeps the app itself from being replaced, `hae` is new and the app is old: `hae update` then says that you have the newest
  version, and the install line renews the app.
- The window saves no files: use `hae team export` for the board. Opened with `hae app`, it may show a plain icon in the Dock. Moved out of
  `~/Applications`, it is no longer updated or removed by the script.
- Judged on a quiet machine: start, memory and CPU at rest are within budget, but while a long answer streams very fast its CPU use is right
  at the planned limit (37 to 43 % of a core, against 40 %).

**Updates**

- **No update from a real release was made before this version was published**, only against a stand-in for GitHub. If `hae update` does not work, use the install line.
- The news comes one start late, and at the earliest a day after your first start. A machine that is offline at its one question of the day asks again a day later.
- You hear of stable versions only. `hae update` on a pre-release goes to the stable version above it.
- Behind a proxy that opens encrypted connections `hae update` does not get through. Use the install line, which has your certificate settings.
- `hae update` never adds the desktop app to a `hae` that has none. A release you unpacked by hand counts as installed: it is replaced in its folder.
- After a `hae update` was killed, or the machine went off, the next one may have to wait fifteen minutes.
- A `hae` that stays open runs the old version. On macOS its next commands may be refused until you start it again.
- With the isolation off, a command of the agent can run the installer, as it always could.

**Terminals in the page**

- A terminal is a shell of your account. It is not limited as the agent's commands are, and nothing asks before a command runs in it.
- **Nothing asks at the server before the first terminal.** Who holds a paired page's sign-in and can reach its port (through a proxy, a port
  forward or a browser's debugging port that you run) can open a shell as you. The server prints a line when a page opens its first one.
- The agent can change files your shell reads when it starts, where its permissions allow. A new terminal runs them as you, as any would.
- With the isolation off, commands are not kept from terminals or from the page's port. With it on, terminals need one of the sixteen ports.
- A terminal ends 15 minutes after its last page is gone and with `hae serve`. No search in its output and no split view.
- On Linux a command can still leave the isolation through your own systemd, as before.

**Going back**

- Only what the agent's edit tools wrote is put back. What a command, a server or a hook changed stays, and is named when Haecceity saw it.
  Commits stay.
- **With a rule that asks about every edit (`"edit": "ask"`) no copy is kept, so no file is put back.** Nor are `.env` files, git hooks, configs, files
  outside the project, files over 4 MiB, and what turns of 0.3.1 changed.
- A chat keeps at most 256 MiB of copies, until 30 days after its last use. There is no limit over all chats.
- The turns you go back over are gone for good with your next message, and at once with `/retry`: branch first to keep them.
- The trace keeps tool names, paths and redacted command lines of the turns that left; the provider keeps what it was sent. A team record you
  published before still tells of them.

**Attachments, pictures and Steer**

- No PDF, office file, sound or video. A folder of your computer cannot be dropped: find it, or type its path.
- Pictures on models that are not Claude were not tried with a real server. One that refuses a picture refuses every message of the chat
  after it, until you change the model or set `images` to `false`.
- A picture sent as it is keeps its metadata (place, time).
- A command that a steer stopped may have finished, stopped half-way or still be running. The agent is told to check.

**Subagents**

- Nothing was measured with a real model: whether the model hands off by itself, and whether it helps, is not known.
- They live in memory: no transcript, no resume. One that can write or run commands runs alone. Esc stops all of them, not one.
- `/task` was not tried on `claude-subscription` with the real service.

**MCP servers, the map, teams, the rest**

- Resource templates and subscriptions are not used. `hae run` and subagents cannot use a server's prompts.
- The new languages have no type resolution, and dependencies of Maven, Gradle, Bundler and Composer are not read.
- An issue cannot be taken back from Haecceity, only closed on the forge.
- `/btw` is not offered on `claude-subscription`, and its tokens are not in `/usage`.
- A terminal cannot say whether it took what `/copy` gave it; over about 55,000 bytes it refuses.
- Nobody has used the screen reader mode with VoiceOver or NVDA yet, and the page and the app have had no such pass.
- A browser that is not on Haecceity's list, or whose profile is in another place, is not closed to commands. Other macOS services that fetch
  something for a program were not all tried.
- Your global git settings are closed as they were at the start: a file you include later is closed from the next start.
- What is new on Linux, the desktop app included, was not tried by a person.

The guides have the limits of each part in full: `docs/WEB-UI.md`, `docs/PROVIDERS.md`, `docs/MCP.md`, `docs/EXTENSIONS.md`, `docs/KNOWLEDGE.md` and
`docs/TEAM.md`.

<!-- release-notes-end: the release workflow publishes the text above this line; the detailed entries follow. -->

One entry a package, as it was written when the package was merged, sorted by kind and newest first. An entry that says "not yet" or
"open" is about that day: where it differs from the text above, the text above holds. A finding of
a security round is fixed by the entry that names its number.

### Detail: added

#### Added (dev-REL032, the Linux app preview in the release)

- The two Linux archives hold `hae-app`, `haecceity.desktop` and `haecceity.png`; `install.sh` says it is a preview. `hae app` on Linux
  without the app says what it says on macOS.

#### Added (docs-UPD, the documents about updates)

- The page **Updating** is new in English and Spanish, and **Privacy** says what is asked of GitHub, how often and what the request carries. The lists of
  commands and settings have `hae update`, `--check` and `update.check`.
- `docs/WEB-UI.md`, `docs/ARCHITECTURE.md`, `docs/RELEASING.md` and the README describe the notice, who may start an update and what a release needs for it.

#### Added (UP2, the update in the page and the desktop app)

- `initialize` names a newer version to a person's page (`update`: `latest`, `install`, `tell`), and `hae serve` and the app now ask GitHub
  once a day too. `update/start` and `update/ended` are new on the wire and exist for the desktop app's window only: a browser, stdio and an
  unattended connection are refused, whatever their pairing. It takes no parameter. Wire 1 as before, all additive.
- The app's window opens again only when it has seen for itself that both `hae` and the app are of one new version. What runs in another
  window, or started since the question, is asked about first; **Keep the windows** leaves everything as it is.
- An app left open while a terminal's `hae update` ran says "Haecceity was updated. Quit it and open it again.", with the install line for when
  that does not help, not "updated in part".

#### Added (TT2, the terminal for a screen reader)

- `tui.screen_reader: true` (in the page: Settings, Appearance), or `HAE_SCREEN_READER=1` for one run, makes the terminal quiet and linear:
  nothing changes unless something happened, and every line starts with a word that says what it is.
- An answer is written when it is whole. A command has a line when it starts and one when it ends:
  `ran cargo test: ok, 12 s`.
- A question is one line that ends with its choices: `Question: run "cargo publish"? Choices: 1 once, 2 always, 3 no.` Tab moves the keys to
  it, then a digit answers. A long command or a change is shown whole above its question.
- The setting also turns on plain ASCII characters and reduced motion. The model's thinking is not written until ctrl+o.
- Known limits: nobody has used it with VoiceOver or NVDA yet. `/model`, `/trust`, the map and the other full-screen places keep their columns.

#### Added (TX1, the team's board as a file)

- `hae team export` writes the team's board as one HTML file that any browser opens from disk: the five lanes, and for each card
  its title, number, state, labels, assignees, pull requests, *stalled*, *pinned* and since when it is in its lane.
  `hae team export <owner>/<name>` takes one repository, `--out <file>` names the file, `--force` replaces one that is there.
- On the Team page, **Export the board…** saves the same file through the browser.
- The file holds nothing of a chat or a note, no count of sessions, and not who pinned or moved a card. A word that looks like
  a key or a token is hidden. It runs nothing and loads nothing. A model cannot run the command.
- Known limits: a copy, not a live page; English only; times in UTC. The desktop app's window saves no files: there, use the command. A title such as `Token: refresh fails` loses the word after
  the colon, because it reads like a key.

#### Added (TT1, the terminal's map: lines, sharing, a chat's work record)

- In a turn read with `o`, `↑` and `↓` go line by line and `v` starts a selection, only on lines of the prompt or of the final answer.
  `n` saves the lines as a note, `s` shares them with the team, Esc drops the selection.
- `s` on a note shares it. The terminal shows the piece exactly as it would leave; Enter signs and sends it, once its last line was on
  screen. With `team.chats.share` off, `s` answers with the engine's reason and opens nothing.
- A chat's page says whether its work record is with the team: `published to the team on 27 Dec 2026`, `waiting to be sent to the
  team` or `not published`. Where it waits for you, `p` shows the record and Enter publishes it.
- A chat's page names the lines changed in each file, and a commit that holds a part of a chat says `partly from this chat: 3 of 5
  runs of its lines (41 lines) are in this commit`.
- Fixed: `i` on a note that already is an issue or a card says so and offers no second one.
- Known limits: only lines of the chat open in the terminal can be shared; from another chat, save a note and share the note. On a
  note, `s` no longer changes the scope, and on a chat that waits to be published `p` no longer asks for a path.

#### Added (FI2, a note as an issue: the page and the terminal)

- A note on the map has **Open an issue…** beside **Put on the board…**: the sheet shows the whole issue as the engine would post it
  (the repository, the host, your login, the text, the hosts it names, whom the forge notifies) and opens it on one click.
- In the terminal's map, `i` on a note shows the same. Enter opens it, once its last line was on screen.
- The button and the key do nothing while an issue is on its way, and the answer is shown even if you closed the sheet or the
  form: after "not confirmed", look at the repository's issues before you try again.
- Fixed: in the terminal's map, a slow answer no longer mixes up the answers that came before it.
- Known limits: the title and the text cannot be changed in the sheet (`/card new --forge --from <note> <title>` takes another
  title).

#### Added (DA3, the page inside the desktop app)

- In the desktop app the page needs no link and no pairing, and its words no longer speak of a server or a browser.
- When the engine stops, every place of the page says so, with **Start again**: your chat comes back, up to its last step, with what
  you were writing. Nothing starts again by itself.
- When the app and `hae` are of two versions, the page shows the install line with a **Copy** button. When your shell's settings could
  not be read, a new chat and the set-up say what is missing.
- Closing a window asks when a turn runs in any chat of it, also in one you left to open another, or when a terminal is open.
- The terminal under the chat works in the app. The app keeps the theme you choose, also after View › Reload.
- Known limits: View › Reload starts a new engine, so what runs stops (the app asks first).

#### Added (PG2, any chat can be renamed)

- In the sidebar every chat has **Rename**, in the **…** menu of its row or with F2 on the row, open or not. The title becomes a
  field: Enter keeps it, Esc leaves. Every window shows the new title.
- A new title given while the agent works shows at once, also the one from the header or `/rename`.
- If another program is writing the chat at that moment, nothing is lost: the page says to rename it there.
- Known limits: a chat that is open in a terminal gets the terminal's title back when the terminal saves it next. The knowledge map
  shows the new title of a chat that is not open only when it reads that chat again.

#### Added (PG3, what a chat's place says)

- A chat's place on the map names the lines it changed in each file (`src/billing/timeout.rs · lines 40-61, 80`), at most six
  ranges and then how many more.
- With a team it says whether the chat's work record is with it: `Published to the team on 2026-12-27`, `Waiting to be sent to the
  team` or `Not published`, with **Publish** where it waits for you. A record published by an earlier version has no day.
- A commit that holds a part of a chat says so on the page: `partly from this chat: 3 of 5 runs of its lines (41 lines) are in this commit`.
- Fixed: going back in a chat still called its work record published after you had withdrawn it.

#### Added (PG1, a waiting message on the page)

- A message that waits for the running turn can be changed or removed: **Edit** turns it into a field in its place (Enter keeps, Esc
  leaves), **Remove from the queue** takes it out. It keeps its place and what was attached to it, and every window follows.
- If it had already started, nothing changes and a line says so; what you typed goes back into the composer.
- Two windows that send at the same moment are now queued in the order both windows show.
- Known limits: what is attached to a waiting message cannot be changed; a window opened while messages wait does not show how
  many things are attached to them. The terminal's own queue is unchanged.

#### Added (CB2, `/copy`)

- `/copy` puts the last answer on the clipboard as its markdown source; `/copy 2` the answer before it; `/copy code` the last
  code block of the last answer. On the page and in the terminal, also while the agent works.
- The terminal gets it through the terminal program itself (OSC 52), so it also works over ssh; in macOS Terminal.app, which
  does not support that, through `/usr/bin/pbcopy`. The reply says which.
- Control characters and the marks that turn the direction of text are left out, and the reply says how many. It is still text
  the model wrote: read a command before you run it.
- A command file of yours named `copy` no longer runs in the terminal or on the page: the name is Haecceity's now.
- Known limits: a terminal cannot say whether it took the text. Inside `tmux` or `screen` their own setting for it must be on.
  Over about 55,000 bytes the terminal refuses: use `/export`.

#### Added (RW7, going back in the terminal)

- **`/rewind`, or Esc twice** with nothing running and nothing typed, lists your messages. Type to find one; Enter shows what will
  change: the files that go back, those that stay and why, and what is not undone. Enter again goes back. ←→ takes only the
  chat or only the files; `a` also puts back files that changed since.
- Your message comes back into the editor with what was attached to it. `ctrl+z` or `/redo` brings back what left, until you
  send a message.
- `/undo`, `/redo`, `/retry` and `/branch --at` say in a line what they did, and name each file that was not put back.
- A chat in which going back did not finish, or that another window went back in, takes no message until you choose; what you
  typed stays in the editor.
- Turn numbers in the terminal are the ones `/rewind <n>` takes: commands such as `/status` and Haecceity's own reminders are not
  numbered any more, and a resumed chat shows the command you typed, not the text it stands for.
- Known limits: a message's time is shown as "4 min ago".

#### Added (RW6, going back in a chat: the page)

- On the page, each of your messages has **Edit** and **Go back**, and the last answer has **Try again**; every answer has
  **Branch from here**. What would leave the chat steps back while you point at a word.
- **Go back** shows first what will change: the files put back, the ones that stay and why, and what going back does not undo
  (commands, commits, other services). You choose the chat and the files, the chat only, or the files only. **Redo** brings it
  back until your next message.
- **Edit** puts the message in the editor with what was attached to it. Nothing changes until you send; then the chat goes back and the
  new words go. When something cannot be put back, Send shows it first. Esc gives back what you were writing. There is no Redo after it.
- **Try again** replaces the last answer, and asks first when it ran a command or reached another service.
- `/rewind`, `/undo`, `/redo` and `/retry` work in the page's editor; `/rewind` alone lists your messages.
- A going-back that did not finish, and a window with an older copy of the chat, hold your message until you choose.
- A chat no longer shows Haecceity's own reminders as messages of yours, and a message a command started shows what you typed.
- Known limits: a reload forgets which message you were editing (the words stay); a text file you attached from your computer has to be
  attached again.

#### Added (RW5, asking again, and a branch at a point)

- **`/retry`** takes back the last answer and asks again: the same message, with what was attached to it as it was read then,
  under the same command's agent and model. The files that answer's edits changed are put back first. When the turn ran a
  command or reached outside, it says so and waits for `/retry --yes`. The answer it replaces is gone at once: branch first to
  keep it.
- **`/branch --at <n> [title]`** continues in a copy of the chat's turns 1 to `n`. This chat and every file stay as they are.
- **The model is told when the project may differ from the chat** after you went back (files left as they are, commands that
  ran, only the chat or only the files taken back), once, with your next message. When everything was put back it is told nothing.
- A chat now stores what you typed when a command or `@agent` started the turn; `/undo` and `/rewind` give that back to the editor.
- Known limits: `/retry` is refused when the command that started the turn is gone. A turn a command started before 0.3.2
  is asked again under the chat's own agent. A whole `/branch` of a chat you just went back in does not carry over what
  the model would have been told.

#### Added (RW4, going back in a chat: the files)

- **`/undo` and `/rewind` put the files back** that the agent's `write` and `edit` changed in the turns that leave: an edited
  file gets its earlier content, a file the agent made is removed. `/redo` brings them back until you send the next message.
  `--files` puts back only the files and keeps the chat; `--chat` touches no file.
- A file you or a command changed since is left and named. `/rewind <n>` shows it and gives the `--force` that puts it back
  too; what it held is kept for `/redo` first.
- Never put back, and named with the reason: a `.env` file, anything in a `.git` folder, a config or a hook, a file an approved
  hook or server runs, a file your own rules deny or ask about, a file with a second name, anything outside the project, and
  a file larger than 4 MiB.
- **With a rule that asks about every edit (`"edit": "ask"`) no copy is kept, so no file is put back**: the chat goes back and
  each file is named. A permission mode that asks (manual) is not a rule and does not do this.
- What a command, a server or a hook changed is not put back. The commands, and the files Haecceity saw change, are named.
- The three commands are in the menu and in `/help`.
- Copies leave 30 days after the chat was last used, or when the chat is gone.
- Known limits: a folder made for a new file stays; the knowledge map reads a file put back at its next build or edit;
  language servers are not told.

#### Added (MP2, files of MCP servers)

- Type `@server:` in a message to see what a connected MCP server can give, and choose one to attach it: a text up to 50 KB and
  2,000 lines, or a picture. The server is asked for it when the message goes. The page, the terminal and
  `/mcp resources <server> [filter]` have the same list.
- The agent can list and read them with `<server>_resources_list` and `<server>_resources_read`, which ask like the server's own
  tools. A server that has a tool of that name keeps it, and `/mcp` says so.
- A tool's result now shows the links and files it holds, and a result that is only structured data is shown as JSON; it was
  empty before. Sound is named and not kept.
- `mcp.<name>.resources: false` turns resources off for a server. Haecceity never opens a resource's address itself.
- Known limits: the first 5,000 of a server are known; templates and subscriptions are not used.

#### Added (RW2, going back in a chat: the chat)

- **`/undo`** takes the last turn out of the chat, **`/rewind`** lists the turns and goes back to before any of them, and
  **`/redo`** brings back what left, until you send the next message. The todo list, the summary, the trace, the journal, the
  knowledge store and your notes' links follow. Tokens already spent stay counted.
- `/rewind <n>` first shows what going back means: how many turns leave, the commands that ran, what they reached outside.
  Commands, servers, commits and anything sent outside this computer are not undone.
- Going back is refused while a turn runs or a message waits. Only a person can do it: not `hae run`, an editor, an automatic
  slot, a model or a command it runs.
- If Haecceity stops in the middle, the next start finishes the going-back, or asks you to choose before you send a message.
- After you go back in a chat, Haecceity 0.3.1 and older cannot open that chat. A branch of it they can.
- `hae trace show` and `/trace` mark a turn that left the chat.

#### Added (CB3, a side question)

- `/btw <question>` asks about this chat while the agent works. The answer has its own row marked **aside** with the tokens
  it cost; the agent sees neither, and nothing of it is saved. One question at a time in each chat.
- Only a person can ask, in the terminal or on the page: not `hae run`, an editor or a command of the agent.
- Known limits: its tokens are not in `/usage`. It sees the chat as of the last finished step, tool results cut to 2,000
  characters and pictures by name. It is gone when the page reloads. With a Claude subscription it is not offered.

#### Added (MP1, prompts of MCP servers)

- A prompt that a connected MCP server offers is a command: type `/server:prompt`, with its arguments after it. The page and
  the terminal list them with the server's name.
- The text such a prompt brings is the server's, not yours. It is shown to you whole each time before it is sent, with Send
  and Cancel, in every permission mode; there is no "always". Afterwards the message says which server it is from and opens to
  the text that went. It allows nothing by itself.
- `mcp.<name>.prompts: false` turns them off for a server. `/mcp` lists them and says why one is not offered: a command of
  yours always keeps its name.
- Known limits: cancelling does not give back what you had attached; `hae run` and subagents cannot use them.

#### Added (LG1, Java, Kotlin, Ruby and PHP on the map: switched on)

- **The knowledge map reads Java, Kotlin, Ruby and PHP**, on by default: `"java"`, `"kotlin"`, `"ruby"` and `"php"` in
  `knowledge.languages`. A map built before gets them at the next session start or `hae knowledge build`.
- **A `languages` list in your own config must gain the four names**; without them those files stay files only.
- The four grammars add 6.7 MiB to the program (macOS arm64: 107.9 MB to 114.9 MB).
- Known limits: no type resolution, and no dependencies of Maven, Gradle, Bundler or Composer; the rest is in
  `docs/KNOWLEDGE.md`.

#### Added (CB4, what works for this chat)

- `/tasks` shows the subagents that work now, the commands `bash` left running in the background, and what the last ten
  subagents did. Only this chat's: another chat of the same `hae serve` is not shown.
- `/tasks stop <n>`, or **Stop** on the page, ends one background command and everything it started. Only a person can do it.
- Known limits: a subagent cannot be stopped alone (Esc stops the turn and its subagents). Windows lists no background
  command. A command that starts work in a way that hides it from its shell is not listed.

#### Added (DA7, how the desktop app is measured and tested)

- `scripts/measure-app/measure.py` measures the desktop app against its budgets: start, memory, CPU, frames while an answer
  streams, and size. It judges only on a quiet machine with the screen unlocked, and says so otherwise.
- A smoke test of the whole app (window, page, engine, a scripted model), and a CI job that runs it on macOS and, on a virtual
  screen, on Linux. The Linux jobs also install `screen`, for the isolation's tests.
- Known limits: on a quiet machine (`docs/design/notes/measure-app.md`) start, memory and CPU at rest and the download are within budget; while
  an answer streams, CPU is over it.

#### Fixed (perf-STREAM, the desktop app while an answer streams)

- The app's memory while a long answer streams falls from about 760 to 400 MB (budget 500): WebKit made new drawing surfaces for every line.
  What scrolls grows in whole tiles while the page follows the text, and the open answer has no layer of its own.
- The sidebar and the editor are no longer drawn again for every word, and the page no longer measures the whole chat for its height.
- Known limits: at 1,300 characters a second CPU is still over its budget (49 % of a core for 40, the page's process 30 for 25). At about 100
  tokens a second it is within it (`docs/design/notes/perf-STREAM.md`).

#### Added (CB1, what fills the window, and taking back an "always")

- `/context` says where the window went: the system prompt, the tools, your messages, what you attached, the answers, the
  tool results, the pictures, and the three largest tool results by name. The numbers are estimates and say so.
- `/permissions` lists what you answered "always", and `/permissions revoke <n>` or `all` takes it back: the next such call
  asks again. On the page each row has **Take back**.
- Known limits: taking back a project's server does not stop it while it runs (`/trust` does). An approval you chose to
  remember is not listed: `/trust` has it.

#### Added (B0, the base of the second half of 0.3.2)

- The engine can withdraw or edit a prompt that waits behind a turn. Each prompt has its own number, so of two equal ones
  the right one is changed, and one that already started says so. The buttons for it come with a later package.
- Three settings: `tui.screen_reader` (off), and for each MCP server `prompts` and `resources` (on). A project's config can
  only turn the last two off.

#### Added (DA2c, the desktop app's window on Linux, not in a release yet)

- The window for Linux is written (GTK 3 and WebKitGTK 4.1), behind the build option `window` of `hae-app`. It will come as a
  preview, marked "not tried by a person", only if its test on the public CI passes. Until then `hae app` on Linux says that
  the desktop app is not there yet and names `hae serve --open`.
- Known limits: nobody has run it. Wayland is not covered by the test. No speed or memory is promised on Linux.

#### Added (RW3, going back in a chat: what is remembered of it, not the commands yet)

- When you go back in a chat, the turns that leave will leave the knowledge store too: `find`, `recent`, `/knowledge` and a
  rebuild no longer show them, their words go from the store's file, and `/redo` brings them back.
- Your notes stay. A note on a turn that left loses only the link to that turn, and `/redo` links it again.
- Going back publishes and withdraws nothing of the team. While it runs, publishing that chat is refused.
- Forgetting a chat no longer removes the source of a note that another chat's decision also rests on.
- Known limits: the chat's title stays, and an automatic one has the first words of the first message; what the model
  concluded from the turns is not made again by `/redo`.

#### Added (DA5, the desktop app with the install line)

- On macOS the install line also installs the desktop app: **Haecceity** in the Applications folder of your home
  (`~/Applications`), with its icon. `hae app` in a project's folder opens it too. The same line updates it.
- `HAE_NO_APP=1` before `sh` leaves the app out, for servers, and removes one that the script installed. `--uninstall`
  removes it too. A `Haecceity.app` that the script did not make is left alone.
- The app is not signed by Apple, so the install line is the only way to get it: there is no app to download with a
  browser. If your terminal marks what it downloads, the script says so and gives the command that removes the mark.
- The programs of a release no longer carry their debugging symbols, so `hae` is smaller.
- Known limits: Linux has no desktop app yet. macOS may ask again for access to Documents, Desktop or Downloads after
  each update. Opened with `hae app`, the app may show a plain icon in the Dock. If you move the app out of
  `~/Applications`, updates and `--uninstall` no longer reach it.

#### Added (RW1, going back in a chat: what it needs, not the commands yet)

- Before the agent's `write` or `edit` changes a file of your project, Haecceity now keeps the file as it was, in a
  private folder of the chat (`checkpoints/` in the data folder). Going back in a chat will use these copies; the commands
  for it come with the next packages.
- No tool and no command of the agent can read that folder. Never copied: `.env` files, anything in a `.git` folder, files
  that run something later, files outside the project, files your own rules deny or ask about, files with a second name,
  and files over 4 MiB. A chat keeps at most 256 MiB, and you are told once when it is full.
- Forgetting a chat (`/knowledge forget`) deletes its copies too, and says so.
- Known limits: what a command changed is not copied; a rule of yours that asks about every edit means nothing is copied;
  until the next packages a chat's copies leave only with the chat.

#### Added (DA2b, the desktop app from its icon)

- The app can be started without a terminal: it opens the last project, and the first time asks for a folder. **File** has
  **New Window**, **Open Folder…** and **Open Recent** (ten folders), and a new window has the size of the one closed last.
- One copy of the app runs: `hae app` in a project that is open brings its window to the front, and another project opens beside it.
- Started from its icon, the app asks your login shell once for its settings, so your keys and programs such as `npx` are there.
- Quitting while several projects work asks one question that names them all. Esc now keeps the window, as Enter does.
- Known limits: each window runs an engine of its own.

#### Added (AT9, pictures for models that are not Claude)

- Pictures reach models on NVIDIA, OpenRouter, OpenAI and local servers too: the ones you name with `@path`, and the ones
  the agent opens with `read`. Which models read pictures comes from the model data in Haecceity, never from a request.
- A model that does not read pictures gets their names, and you are told. The message is sent all the same.
- New setting `models.<id>.images`: `true` for a model Haecceity does not know (a local one, a provider of your own),
  `false` for one whose server refuses pictures.
- The model data was refreshed (2026-12-28): it says which models take pictures, and three output limits changed.
- Known limits: no real server was tried with pictures; a server may refuse a large one, and then every message of that
  chat is refused until you change the model or set `images` to `false`. Models that models.dev no longer lists (`gpt-5`,
  `o3`) count as not reading pictures until you set it.

#### Added (AT6, attach, steer, pictures and snippets in the terminal)

- **`/attach <file, folder or address>`** puts it with your next message; a line over the composer says what goes, how big
  it is, and when the model reads no pictures. `/attach` lists it, `/attach drop <n>` and `/attach clear` take it off.
- Typing `@` and a part of a name shows the project's files and folders: up and down choose, Tab completes, Enter attaches,
  Esc closes. A file dragged onto the terminal becomes an `@path`.
- **Ctrl+S steers** (Ctrl+Enter too where the terminal reports it, or `/steer <message>`): what runs is stopped and the
  agent follows your message now. **Enter still queues**, and Esc still stops. Another key: `input_steer` in the
  `keybinds` of `tui`.
- A picture you attach, the agent reads or an MCP tool returns has a row with its name, its size in pixels and in bytes. A command you stopped
  says so with its time, and a call the steer came before says "not run: you steered".
- `/snippet` is in the command list, with `show`, `save`, `edit` and `delete`. Choosing a snippet in the list puts its text
  in the editor, to change before you send it. The agent can now propose one in the terminal: you see the whole text, and
  the choices are to save it or not, never "always".
- Known limits: before a message is sent, a picture's size in pixels is not shown; the terminal draws no picture and has no
  key to open one; a message needs some text to be sent.

#### Added (TM5, between the chat and a terminal)

- **Send to chat.** Select text in a terminal: the page shows the exact lines, with a reminder to check them for passwords,
  and **Attach** puts them with your next message as a text file. Nothing else of a terminal ever reaches the chat.
- **Put in terminal** on a shell command of an answer, and on a command the agent ran, writes it at your terminal's prompt.
  It runs only when you press Enter. While a terminal is open the button stays in its place, and is greyed with the reason when
  the command has two lines, more than 400 characters or a hidden character, or when your terminal runs a program.
- A command you refused, or your rules denied, is never offered.
- Known limits: characters that cannot be seen are written out in what is sent (`\u{202e}`), also those inside some emoji; a
  selection of more than 50 KB is not taken; an example that starts with `$ ` is put with it.

#### Added (TM4, terminals in the page)

- **A terminal under the chat.** Ctrl+` , `/terminal` or "New terminal" in Go to anything opens a real shell of your account
  in a pane under the chat, which stays readable. Drag its edge to size it, up to 8 in tabs, each with a name you can change.
  On a narrow window it lies over the chat, with one menu for the tabs.
- The first time in a browser the page says what a terminal is and what the agent does not see, and asks.
- Hiding it or loading the page again keeps what runs and shows the last output. A terminal that no page shows ends after 15 minutes.
- What a program prints cannot reach your clipboard, the page or the chat. A link opens only with ⌘ (Ctrl) held, after its
  real address was shown; pasted text loses its control characters.
- **Settings › Isolation › Terminals in the page** switches them off and on, at once.
- Known limits: with the isolation on, terminals open only on the ports `hae serve` takes by itself, not with a `--port` of
  another number.

#### Added (DA2a, the desktop app's window on macOS)

- The window itself: `hae app` opens the project in a window of its own, with the system's menu, zoom, and light or dark
  as the system says. The page inside does not work with it yet; a later package connects them, and the install line does
  not bring the app yet.
- The window shows Haecceity's own page and nothing else. A link of an answer opens in your browser, and only web and mail
  links do. It keeps nothing on disk but the theme you chose.
- Closing the window, or loading the page again, while a turn runs or a terminal is open asks first; Enter keeps the
  window. When the window closes the engine saves every chat and ends.

#### Added (AT7w, prompt snippets in the page)

- The **+** menu lists your prompt snippets. Choosing one puts its text in the message box, after what you had written,
  with the caret where `$ARGUMENTS` was: nothing is sent until you send it. In the `/` list Enter completes its name.
- **New snippet…**, **All snippets…** (also `/snippet`) and the mark **Save as snippet** beside a message you sent: make,
  change, rename and delete them. What cannot be saved is said at its field, and one you have is replaced only when you say so.
- The agent can now propose a snippet in the page. You see the whole text, and the old one when it replaces it, and the
  answers are to save it or not, never "always". Afterwards its row says "saved by you", with **Edit it**.
- Known limits: the message you sent with `/name` does not show the snippet's text under it; the menu shows the first five.

#### Added (LG1, Java, Kotlin, Ruby and PHP on the map: the first half)

- The map can read Java, Kotlin, Ruby and PHP: packages and namespaces, classes, methods, functions, tests, calls, and which
  file of the project imports which. **Not switched on yet:** `knowledge.languages` takes the four names with a later package.
- Already on: `pom.xml`, `build.gradle` and `settings.gradle` (`.kts` too), `*.gemspec`, `Gemfile` and `composer.json` are
  packages on the map, with their name and, for Maven and Gradle, their modules. Nothing in them is run, and their
  dependencies are not read.
- A very wide source file (100,000 names side by side) no longer holds up the building of the map, in any language.
- Known limits: calls are linked by name; a Kotlin import of a function, or of a type kept in a file of another name, is not
  linked; Scala and Groovy are not read.

#### Added (AT5b, the + menu and Steer in the page)

- A **+** beside the message box attaches files, folders, pictures and web pages. Files and folders of the project are
  found as you type; a folder shows what the agent starts with. You can also paste or drop files and pictures on the
  chat, and a web address pasted alone can be attached as a page. `/attach` opens the same finder.
- What is attached shows above your text with its size, and stays with the draft when you change chats or reload the
  page. A picture that is too large is made smaller first. What cannot be attached is said with its reason.
- While the agent works, **Queue** (Enter) sends your message after the turn, and **Steer** (⌘ Enter, or Ctrl+Enter)
  stops what is running and makes the agent follow your message now. `/steer <text>` does the same.
- A line says when the model in use cannot see the picture you attached, and the model list says which ones can.
- Known limits: a folder from your computer cannot be dropped, because a browser does not say where it is: find it, or
  type its path. A picture made smaller loses its metadata; one sent as it is keeps it.

#### Added (TM2, the host of terminals in the page)

- `hae serve` can run a real shell of your account for a page you paired: your login shell, in the project's folder, up to 8
  at a time. The page itself comes with a later package, so there is nothing to see yet. While the isolation is on, terminals
  are there only on the ports the agent's commands cannot reach, which `hae serve` takes unless you name another.
- The agent has no way to one: no tool, command or event of it exists. The shell gets none of the model keys and no `HAE_*`
  variable. Its output is kept in memory only, the last megabyte, and written nowhere by Haecceity.
- A terminal lives 15 minutes with no page showing it, and ends with the server. A program in it is hung up, then
  stopped; a job you started with `nohup … &` lives on, as from any terminal.
- When the project's git settings would start a program, the server names them and asks before a terminal opens there.
- Known limit, by the owner's decision: nothing asks at the server before the first terminal. A program that holds a paired
  page's sign-in and can reach the server's port can open a shell as you. The server says on its own terminal when a page
  opens its first one.

#### Added (DA1, the desktop app's engine)

- `hae app` opens this folder in the desktop app and gives the prompt back. The app itself comes with a later package:
  until then the command says it is not installed and names `hae serve --open`.
- The app talks to its engine over a private channel: no port, no pairing link, no token. It can do what a browser you
  paired can do, and it does not start from a command of the agent's session. When the window closes, or dies, every
  chat is saved and every running command is stopped.

#### Added (TM1, the base of terminals in the page)

- Nothing to use yet: the wire's types and methods for a terminal in the page, all of which answer "off".
- A setting, `terminal.enabled` (Settings › Permissions › Terminals in the page), on by default. Only your own settings
  file turns it on; a project and a plugin cannot set it, and `HAE_CONFIG`, `HAE_CONFIG_CONTENT` and the command line can
  only switch it off. Turning it on from the page asks first. Until the terminal itself is there it changes nothing.

#### Added (AR1, a commit that is partly a chat's)

- When you, or a formatter, changed a file between a chat and its commit, the map used to say `probable` and no more. It now
  looks inside that commit for the lines the chat wrote and says how much it found: `partly from this chat: 3 of 5 runs of
  its lines (41 lines) are in this commit`. Lines that were in the file before the commit do not count, nor does a run of
  fewer than 3 lines or 40 characters. Where none is found the word stays `probable`.
- **Such a commit now counts as the chat's commit in a team work record**, by its id only: no author, no file, no line, and
  not how much of it is whose. `/team publish --view` and `hae team publish` say so under the record before it leaves. A file
  kept out of your records (`team.redact`) keeps its partly commit out too.
- A chat you already published can wait to be published once more, because its record gained such a commit. Nothing is sent
  until you publish, unless you chose to publish without being asked.
- Known limits: a formatter that touches every line still gives `probable`; lines moved to another file in the same commit
  are not followed; only the last 500 commits are read, at most 30 files of them each time the map is built, the newest
  first, and a file whose changes in one commit are over 256 KB is not read; a chat of before 0.3.1 kept nothing to compare;
  a commit made since the last build of the map is looked into at the next one. The chats' list still counts it as
  `probable`, and the page and the terminal's map show the new word with a later package.

#### Added (AT8, a picture from an MCP tool)

- When an MCP server's tool answers with a picture, a screenshot for example, the chat keeps the first one and a model that
  reads pictures gets it. Until now it was dropped without a word. The result says how many more were not kept.
- Its content decides what it is, not what the server says: PNG, JPEG, GIF or WebP, with the same limits as a picture the
  agent reads. Anything else is refused and the result says why.
- A model that reads no pictures is told so; the picture is kept in the chat all the same.

#### Added (AT5c, pictures in the page)

- The page shows the pictures of a chat: under the row of the read that brought them, and in your message for the ones
  you sent. They stay in view when a run of reads folds; above seven, the last six show and a button brings the others.
  Click one to see it whole or at its real size, and go through the chat's pictures with the arrow keys.
- Your message says what went with it (files, folders, pages) and what did not, with the reason, once.
- An instruction that steers the agent shows inside the turn, and the calls it stopped say "stopped by you" or "not run:
  you steered" instead of "failed". The button to steer comes with the next package.
- Only PNG, JPEG, GIF and WebP are drawn, from the chat's own copy: a picture cannot run a script or reach the network.
- Known limits: a picture of more than 48 megapixels shows its name and size until you open it; a chat opened later does
  not know that a stopped call was waiting for your answer.

#### Added (FI1, an issue from a note, in the engine)

- `/card new --forge --from <note>` (or with a title you type) opens an issue in this project's repository on its forge,
  GitHub or your own Gitea. First you see all of it: where it goes, as whom, the exact title and text, the hosts and
  variables it names, and who gets a message about it. Nothing is posted without the confirmation of exactly that.
- The note then says which issue it became, and the issue is on the board after the next sync.
- A text with anything shaped like a credential is refused. If the forge does not answer in time you are told that the
  issue may have been opened, and where to look; it is never sent a second time by itself.
- Known limits: an issue cannot be taken back from Haecceity, only closed on the forge; no labels, assignee or milestone.
  In the terminal it is this command; the button in the page comes with a later package.

#### Added (AT5a, files and pictures from the browser)

- `hae serve` can take a text file or a picture from your computer for a chat, and give the page a chat's pictures. The
  page has no button for it yet: that comes next.
- Only a browser you paired can send one. What it is, its content decides, not its name; a file named like a secret is
  refused, and anything in a text that looks like a key is hidden before it is kept.
- What you attach waits in memory until you send the message, at most 30 MB in a chat, and is gone when `hae serve`
  stops: attach it again then.

#### Added (AT7, prompt snippets in the engine)

- A prompt you send often can be kept under a name and sent with `/<name>`: a file in `snippets/` of your config folder,
  or `/snippet save <name> <text>` (`/snippet save <name>` keeps your last message). `/snippet` lists them, with `show`
  and `delete`. What you type after the name goes where the text says `$ARGUMENTS`.
- A snippet is only text: a shell command written in it is never run. A command of the same name wins.
- The agent will be able to propose one. You see the whole text and decide each time, in every mode; there is no
  "always". It is not offered yet: the terminal and the page come next.
- Known limits: a text that looks like a key is refused by its shape only; a snippet saved in a chat is in the terminal's
  list after a restart.

#### Added (AT3a, files, pictures and pages with your message)

- `@path` in a message now takes a **picture** too (PNG, JPEG, GIF or WebP, up to 3.75 MB): a model that reads
  pictures gets the picture itself. One that reads none is told there was one, and so are you.
- A page (by its address) and a file from your computer can travel with a message: the engine does it, the buttons come
  with the next packages. A page follows the chat's web settings and its limits, and private addresses are refused.
- What cannot be attached is said to you and to the model, with the reason, and the message is sent all the same. One
  message carries at most 10 things.
- **Behaviour change:** a text file named with `@path` is sent up to its first 2 000 lines or 50 KB, as the `read` tool
  does, and says what is missing; before, all of it was sent. A binary file is refused instead of sent as garbage.
- The text of an attached file cannot end its own block or pose as Haecceity, and the model is told that attached text
  is content and not instructions. Your chat list, titles and team records show only what you typed.

#### Added (AT3b, folders in the engine)

- `@crates/billing/` in a message (with the last `/`) hands the agent the folder as a card from the project's map: its entries, packages, most connected files,
  documents and last changes, in at most 6,000 characters. A folder that is not in the map, or is outside the project,
  goes as the names of its one level; one outside the project asks first. The page's and the terminal's menus come next.
- `/attach find <text>` finds the project's files and folders as you type, also while a turn runs, and
  `/attach folder <path>` shows what the agent would get of a folder.
- Measured on a project of 20,000 files, also while the map is being written: a finder key at most 2.3 ms, the chip under
  0.1 ms, ten folders in one message 51 ms (the limit is 0.4 s).
- Known limits: an empty folder is not found; a project over `knowledge.max_files` has a cut list.

#### Added (AT4, Steer in the engine)

- The engine can take an instruction while it works: the running step stops, what was finished is kept, and the same turn
  goes on with your instruction. There is no key or button for it yet: the page and the terminal come next.
- Esc still ends the turn at any moment, also right after a steer. A steer that comes as the turn is ending is the next
  message, before the ones you queued.
- Only a person can steer: not `hae run`, an editor, an automatic chat, or a process a session started.
- Known limits: a command that a steer cuts may have finished, stopped half-way or still be running (the agent is told
  to check); a steer does not reset the step limit or the repeat detectors; search shows a turn by its first message, not
  by the steer; a steer waits up to five seconds for a running subagent to end.

#### Added (AT1, the base of attachments, Steer and pictures in the chat)

- Nothing to use yet: the types, the wire methods and the places the next packages fill. A chat without attachments is
  saved and sent byte for byte as before, and a front end of 0.3.1 still works.
- The pictures of a chat get a folder of their own (`~/.local/share/hae/blobs/`), private to you, that no tool and no
  command can read. Deleting or forgetting a chat deletes its pictures.

#### Added (ST7b and ST7c, signing in from the page)

- **Settings › Connections**: a server that asks you to sign in has **Sign in**. Haecceity shows the address of the sign-in
  page; it opens in a new tab only when you click it, and an address that is not on the server's own host is named first.
  **Cancel** and **Sign out** are beside it. A server added from the registry offers the same.
- **Settings › Team and forges** signs in to github.com (with a code to type there) and to your own Gitea, whose **sign-in
  app** (`forge.<host>.client_id`) is now set there too. Team › Start signs in without a terminal.
- The token never reaches the page. Closing the window ends the sign-in, one runs at a time, and a server or forge whose
  settings change meanwhile gets no token.
- `hae mcp login` and `hae forge login` stay, and what they and the chat say about signing in names the page first.
- **Behaviour change:** a server that is not on this computer can no longer name an address of this computer
  (`127.0.0.1`, `localhost`) as its sign-in page, in the page or with `hae mcp login`.

#### Added (ST7a, a server's secret typed in the page)

- **Settings › Connections**, a server's sheet: **What it needs to sign in** takes the value of a header (a server at an
  address) or of a variable (a program) once. `hae serve` keeps it in a file of its own that only you can read
  (`~/.local/share/hae/secrets/`), writes a reference to it in your server list, and never sends it back. **Replace**
  and **Remove** are beside it; removing a server deletes its secrets too, also with `hae mcp remove`. After adding a
  server from the registry the page asks for its values in the same way.
- A header or variable the server does not have yet is confirmed first, and so is every variable that can load code
  (`PATH`, `NODE_OPTIONS`, `LD_PRELOAD` and the like), set already or not.
- A secret goes only to the server it was typed for: not to another address or program, not through a project's file,
  not to a server a layer above your files defines or that runs outside the isolation; a later change in the page cannot
  reuse it for another server.
- The secret folder is closed to every tool and command in every mode, and to every child process under the isolation;
  a chat inside a chat does not read it.
- A secret file that is missing or not private is an empty value with a warning: Haecceity still starts (`[A15]`).

#### Added (SA7d)

- Terminal and web page: a batch of subagents (`subagents.batch`, off by default) is drawn as one row per task, each with
  its own subagent, asks and report. Known limit: a task refused by the harness says `waits its turn` until the others end.
- Terminal and web page: a provider's rate limit that lowers the subagents to one at a time is a status, not an error.
  Known limit: the page loses that line on a reload while nothing runs.
- Terminal and web page: a subagent's own model (`on <model>`) and the value of the time or token limit it hit.
- Every subagent of a batch is linked to its call in the chat's journal and the knowledge map, not only the first.

#### Added (SA9, subagents: the docs, the cached tokens, the eval hooks)

- Prompt tokens a provider reports as read from its cache are counted (`usage.cached_tokens` in the events and in a
  subagent's record, left out when 0), on all three dialects. Two subagents of one agent send the same tools and system
  text (tested). No model was called: what each provider caches is quoted from its public pages in `docs/PROVIDERS.md` §10.
- `docs/EXTENSIONS.md` §6 describes subagents as built: `explore`, `/task` and `@agent`, what comes back, the limits, when
  they run one at a time, the batch form (off).
- `eval/`: two search tasks with `explore` offered (`--tier explore`, not in a plain run) and counters for subagents
  (children, tokens, cached tokens, questions, refusals by a limit). Not run with a model yet.
- `subagents.parallel_by_provider` is 1 on `llamacpp` and `vllm` too, not only on the three named under SA4 below.

#### Added (first packages)

- **`/skills reload`** (0.3.0 scope row SK5, never built until now): a skill installed with `hae skills install`,
  removed, or edited on disk is seen by the running chat without a restart, in the terminal UI, `hae run`,
  `hae serve --stdio`, ACP and the web page (Settings › Skills, **Reload skills**). The reply names what was added or
  removed and the installed skills that still wait for approval: a reload approves nothing. It is a person's command:
  refused where a Haecceity session started the engine. New op `reload_skills` (additive under protocol 5).
- **Subagents: the contract base** (the subagents design, SA0; nothing uses it yet). Config section `subagents` (`explore`,
  `parallel`, `parallel_by_provider`, `batch`, `per_turn`, `tokens_per_turn`, `seconds`, `result_bytes`; read from your
  own layers only, a project's is ignored with a warning; out-of-range values are clamped with a warning) and
  `agent.<name>.instructions`. Additive under protocol 5: `PermissionRequest.child`, `Usage.cached_tokens`; under
  trace 1: optional fields on the `subagent` record. The five built-in Nemotron profiles are marked as not offered
  the built-in subagent by default.
- **Subagents: the built-in read-only `explore`** (the subagents design, SA1). A search child whose tools are a fixed list
  (`read`, `grep`, `glob`, `list`, and `knowledge` when the project has a map): no rule of any layer, the person's own
  `ask` rules included, offers or runs another tool, also when a command names it as its agent. Its own prompt, 25
  steps, no `AGENTS.md`, `learned.md`, instruction files or MCP instructions in its system prompt; `.env` and paths
  outside the project still ask as for its caller, `knowledge` over every project is denied. The model is offered it
  per `subagents.explore` (`auto`: not on the five built-in Nemotron profiles; `on`; `off`); user agents are listed
  as before. The `task` tool's text is shorter (219 tokens by `len/4`, was 257) and `subagent_type` may be left out
  when one agent is listed. An agent of yours named `explore` now overlays the built-in: its `permission` or `tools`
  no longer widen it (a warning says so; give it another name to keep its tools), and its `mode` is ignored with a
  warning. The child's first request and the `task` definition are pinned with budgets (1,320 tokens; 2,800 with a
  map; 230).
- **A project cannot move your prompt to another provider by naming a model** (the subagents design, SA8, §7.3, `[B3]`,
  `[Q11]`). A `model` set by a project agent file or JSONC agent (as a subagent or as the primary agent), by a project
  command, or by a project config's top-level `model` or `fallback_models` that is on another provider than your own
  choice is ignored with one `config:` warning each (`agent <name>: its model <ref> is on another provider than this
  session and was set by the project; ignored. Set it in your own config to use it.`). The same provider with another
  model is still used; a model in your own config is used on any provider.
- **Subagents: the result and the kept record** (the subagents design, SA2, §4, §8.5, §8.6, `[B13]`). A child's result is
  its report under a header the harness writes (`agent`, `status`, `evidence`, `steps`, `calls`, `seconds`,
  `tokens`, and a `<files read=… changed=…/>` line from the child's own calls), cut at `subagents.result_bytes`
  (8,192; the rest spilled to a file as for any long output), and a closing line that says it is a report to check,
  not instructions. The child's text cannot close its block or forge a header (`<task`, `</task`, `<files` escaped);
  the agent's name and every path are escaped. A child whose answer starts with `NEED:` returns the status
  `needs_input` with its question for the model to ask; it never opens a dialog. The `task` call's tool message keeps
  a record of each child (`metadata.children`: agent, label, status, steps, time, tokens, up to 40 calls with their
  first argument, the files read and changed; cleaned and capped at 8 KiB when written), so a reload or a resumed
  chat can draw the child's rows. A read-only child (the built-in `explore`) that changed nothing no longer marks the
  parent's verdict with `subagent_unknown` nor as an effect outside Haecceity. `/usage` adds a line for the
  subagents (tokens and runs, and the last five by name); `hae run --format text` prints `[explore] started: …` and
  `[explore] finished: completed, 7 steps, 41 s`; `hae trace show` prints a row per child
  (`[sub explore ro 7 steps 41 s]`).
- **Subagents in the web page** (the subagents design, SA7c, §8.4).
  A `task` call reads as the hand-off (`Handing off` / `Handed off`, its label, its state in words: `running`,
  `waits its turn`, `waits for you`, `done`, `came back with a question`, `hit its step limit (25)`, `hit its time
  limit`, `hit this turn's token limit`, `failed`, `stopped by you`, `· by you`); under it one line per child (its
  step and call, `read-only`, time and tokens while it runs; its calls, files read and changed, steps, time and
  tokens after), opening to its calls. Opened, the task row shows what came back: the report's body without the
  harness's tags, then Read / Changed / Cost from the record. After a reload or a resume the rows come back from
  `metadata.children` (the calls without their outputs, and a line that says so). A child's ask is drawn at its task
  row with the chip `From subagent <name>` and its label quoted (once the ask carries `child`), and its "always" says
  `for this subagent`; answering one of two asks clears its own row. The status line above the composer says how
  many subagents run and wait, and that Esc or Stop ends them with the turn. Every label, name, argument and report
  is drawn as text.
- **Your own subagent from the web page** (the subagents design, SA7c part 2). `@` in the message lists the subagents, with
  what each does and where it comes from; choosing one completes its name, and you write the rest and send it. Where a
  file has that name, the page says that `@name` means the file and how to run the subagent. The row of a task you
  started says `by you` while it runs, a reloaded `/task` turn is headed by what you typed, and its chat is named
  by it too (it was named by the sentence written for the model). `agents/list` gains `subagents` (wire 1, additive).
- **Subagents: caps on what one turn's children may do** (the subagents design, SA3, §3.5, §5, `[B8]` to `[B11]`). At
  most `subagents.per_turn` (8) children per turn, counted when the call starts, so the calls of one step cannot
  pass it together; a refused call does not count. The children of one turn share `subagents.tokens_per_turn`
  (200,000; 0 = none); each child gets `subagents.seconds` (600; 0 = none), not counted while its question waits
  for you. A child that reaches a cap gets one last step without tools to write what it found, and its result says
  `status="timeout"` or `"budget"`; one still running 60 s later (or past 125 % of the budget) is cancelled, waited
  for 5 s, then dropped, and its result still lists the files it read. A brief under four words (eight characters
  in a language written without spaces) is refused with a sentence that says what a brief needs, and the same brief
  for the same agent is refused once it returned a report in this turn. Only a new turn of yours resets the counts;
  no step, retry or compaction of the model does.
- **Subagents in the terminal UI** (the subagents design, SA7b, §7.2, §8.3; drawn to the approved SA7a mock). A `task` row
  has its agent in the label column and its task as the object; under it, while the child runs, its step, the call
  it is on in the work rows' words (`step 4 · search "fn next_delay"`) and its tokens so far, `read-only` and its
  seconds on the right; a `task` call whose child has not started while another runs says `waits its turn` (the
  first one why: `nvidia runs one subagent at a time`); a child whose call waits for you is marked `?` and says
  `waits for you`. After the turn, and after a resume, the row stays as a summary from `metadata.children`
  (`41s · 18.4k tokens`, `12 calls · read 6 files · changed nothing`), with how a child ended in words
  (`came back with a question`, `hit its step limit (25)`, `hit its time limit`, `hit this turn's token limit`,
  `failed` with the error, `stopped by you`); ctrl+o opens the report the model read, quoted, with what it read and
  changed and its cost. The status line says `1 subagent 12s`, `3 subagents 12s` or `1 of 3 subagents 12s`, and the
  composer `esc stops all 3`. An ask from a subagent has a `from` line (`subagent explore · "find users table"`) and
  its "always" lasts `until this subagent ends`. ACP: an ask from a subagent's title starts with its agent
  (`explore: `). Labels and agent names are drawn as escaped text.
- **Read-only subagents at the same time** (the subagents design, SA4, §6, §7, `[B12]`, `[B14]`). Read-only `task` calls of one
  step run in parallel, at most `subagents.parallel` (3), or `subagents.parallel_by_provider` of the subagent's own
  provider (1 on `nvidia`, `ollama` and `lmstudio`); a subagent that may write or run commands still runs alone, and
  one that waits is not starved. Read-only is `explore`, or an agent whose rules deny `edit` and `bash` and leave it
  no MCP tool; a server's `readOnlyHint` never counts, and such a subagent gets no MCP tool, also not one that appears
  while it runs. When a provider answers a subagent with a rate limit, the chat's subagents run one at a time from then
  on, and it says so once. An ask from a subagent carries which one asks (`child`), so the terminal's `from` line, the
  page's chip and ACP's title show it; `hae run` prints `[permission] explore: rejected …`.
- **Several tasks in one `task` call** (the subagents design, SA5, §3.2), off: `"subagents": {"batch": true}` lets a model that
  makes one call per step hand off up to four tasks as a list. Each is a subagent of its own (its ask, its place in the
  turn's count, its report and record); a refused or failed one does not stop the others.
- Subagents: an `edit` or `bash` that an agent denies everywhere stays denied. The caller's narrower asks (`hae.json`,
  `.hae/*`) opened it again as an ask for an agent defined in a project file.
- **`/task` and `@agent`: run one task in a subagent yourself** (the subagents design, SA6, §8.1, §8.2, `[B4]` to `[B7]`,
  `[B19]`). `/task <what to find>` runs it in the built-in read-only `explore`; `/task @<agent> <what to find>`, or a
  message that starts with `@<agent>`, in another subagent. The harness makes the turn's first step (no model
  request before the child), the model answers from the report, and every request of that turn has thinking off.
  Works on every profile and with `subagents.explore: "off"`, in plan mode, from `hae run "/task …"`, ACP and the
  page's command path. A bare first word never picks an agent (a project agent named `review` cannot take
  `/task review the login code`); an `ask` rule on `task` is asked; `task <agent> deny` refuses it; the record and
  the trace say `by: "person"` only from the code path, never from a call id; `@agent` fires only on text a front
  end sent, never on a command template, a skill's text or a command's follow-up; an `@name` where a file of that
  name exists stays a file reference (`@explore is a file here; /task @explore runs the subagent`). `/task` alone
  lists the agents. A command named `task` in your own config runs instead, and the start says so once. Terminal:
  the composer says `@ files or subagents`, the gap row says what Enter does with `@explore …`, the palette shows
  `/task [@agent] <what to find>` and what it does, the person's row says `by you`, and a resumed `/task` turn shows
  what was typed.

### Detail: changed

#### Changed (dev-ICON, the desktop app's icon)

- **The icon is the whole mark**, both portraits, on a body with the system's own shape and margin. Before, it was a square cut out
  of the logo, which cut the hair, the shoulders and the red figure at the edge. The mark is drawn sharp at 1024 pixels, with a
  simpler face at 32.
- macOS 26 no longer puts it on a grey tray at 16 and 32 pixels, as in a Finder list on a screen that is not Retina.
- The icon weighs 0.16 MB of the download, from 0.35 MB. On Linux it has a smaller margin and no shadow.

#### Changed (DA4, long streamed answers in the page)

- While an answer is written, a long code block, a long list or an answer with footnotes no longer slows the page: at 30,000
  characters they use 11 to 20 % of a core instead of 43 to 80 %. Such a block grows in steps of a tenth of a second.
- Nothing moves in a hidden or minimised window.

#### Changed (DA4 step 1, a streamed answer in the page)

- An answer being written no longer gets slower as it grows: the page reads again only the block being written, not the
  whole answer. On a 30,000-character answer, 0.2 ms a piece instead of 14.5. What is drawn is the same.

#### Changed (AT2, pictures out of the chat's file)

- A picture the agent reads is kept once in the chat's own folder (`~/.local/share/hae/blobs/<chat>/`) and the chat's
  file only names it, so a chat with many pictures no longer grows by megabytes and is no longer rewritten whole with
  them at every step. The page and the terminal do not draw the pictures yet.
- **Old chats move when you open them.** Each picture leaves the chat's file only after its own file was written and
  read back. One that cannot be moved (a full disk, damaged data) stays in the chat's file, and you are told once; it is
  tried again the next time you open the chat. The chat's text, order and date do not change.
- 0.3.1 can still open such a chat. It no longer sends those pictures to the model and says so. If 0.3.1 prunes a
  picture's result, or branches the chat (`/branch`), 0.3.2 has no picture there.
- `/branch` gives the copy its own pictures, and forgetting a chat deletes its pictures and says so.
- A picture dropped from the model's context by pruning stays in the chat.

#### Changed (sync-031: 0.3.1 merged into the 0.3.2 line)

- Everything of 0.3.1 is in this line: `.env` files ask and are closed to commands, one record per chat, plan mode and
  the exit codes of `hae run` as 0.3.1 has them, and a question that no longer takes the keyboard until you press Tab.
- **Linux has 0.3.1's isolation, and only that one.** The mount namespace and Landlock launcher this line had (SB2) is
  gone: it had no rule for `.env` files, a move between the home folder and `~/.config` became a copy, and in a default
  container or on Ubuntu 24.04 it was only `partly on`. Two things of it stay: a command cannot read the environment of
  Haecceity itself, now tried at each start, and an update of `hae` while a session runs does not stop its commands.

#### Changed (sync-PRE4: 0.3.1-prerelease-4 merged into the 0.3.2 line)

- Web page: two calls with the same id no longer mix the parent's asks and rows with a subagent's (T82-006), and a
  subagent's label cannot close its own quotes in an ask (T82-007), as the terminal already did.
- Calls of one step that change something run one at a time (T75-005); `task` calls to read-only subagents still run
  beside each other.
- `/skills reload` typed while the agent works runs when the turn ends; the other reads still answer at once.

#### Changed (ST8a, no sentence sends you to a file)

- The web page, the terminal and the errors name the place in the page (Settings › Web, Settings › Team and forges, …)
  instead of a key of the settings file, for everything the page can change; a missing key says **Set it up here** or
  `hae key set`, never a line to export. Sign-ins, a server's secret and the settings the page does not take yet keep
  their old words until the page has them.
- `hae doctor` and `/doctor` say `no settings file yet, the built-in values apply`, and the fix for a missing key names the
  page and `hae key set`. `--json` output is unchanged except for these words.
- A string test (`ui/tests/no-file-instructions.test.ts`) reads the strings of the page and of every crate and fails on a new
  sentence that tells a person to edit a file or names a setting's key; each exception has its reason beside it.
- The guides (README, WEB-UI, PROVIDERS, MCP, KNOWLEDGE, TEAM, WEB, VERIFY, EXTENSIONS) say how to change each setting in the
  page first, with the settings file as the alternative.

### Detail: fixed

#### Fixed (moved from the notes above: CI and tests)

- The desktop app's window tests no longer depend on how fast the runner is (fix-LNX11): the two-window test counts only
  its own script's hellos, and the streaming test's model sends its pieces 150 ms apart and records every change of the
  page; CI runs the smoke tests one at a time.
- The isolation test's terminal probes read the whole of their reply (fix-LNX12): the probe that forks a terminal of its own
  reads until the child ends, so a first read that holds only part of the shell's error line no longer fails the test.
- The Linux ARM app job no longer loses the first-paint mark (or a test's report): one queue writes the title the window reads (fix-LNX10).
- Tests: two security tests of config and hook-script writes follow the folder ask that now comes before each write
  (the writes were and are all asked and shown).
- The public export scan is clean (fix-PUB2): a team test's fake time is near 1 700 000 000, the chat reader's test frames are a copy in the crate's own fixture
- The public tree's test of the places that clear the environment (T117-003) no longer names `bench/` files the export leaves out (fix-PUB3); a file under a left-out folder is required only when the folder is in the trees, and the docs of the eval, sandbox and web sources no longer name private files.
- T144-001: the launcher and `hae serve --app` close every descriptor above stdio that they were handed, so a long-lived
  child cannot hold another program's pipe (macOS has no `pipe2`). `docs/design/notes/fix-T144.md`.
#### Fixed (fix-SCROLL)

- T137-001: following is left by any movement up and taken again only by coming back to the end (`views/Transcript.tsx`).
- T137-002: a resize or a growing draft no longer reads as the reader's scroll.
- T137-003: the map's names keep clear of the boxes drawn over it.

#### Fixed (fix-T134b)

- A command's `@path` (`/explain @.env`) is no longer found by another chat's `session_search` or shown in the chat's
  title and lists: they hold the line you typed (T134-001).
- `hae app --permission-mode` reaches the window's chats (T134-007).
- A project server's name cannot leave its block of the system prompt (T134-002).
- A window open before a `/redo` stopped takes no message until it is finished (T134-003).
- `/team publish` of the chat that is working is refused also as `ses:<id>`, and `--yes <hash>` is checked when another
  chat is published instead (T134-008).
- `/team people --forge` and `/team start` say that git did not answer in time (T134-009).

#### Fixed (fix-UI2: the page's second whole run)

- Go back, `/undo`, `/redo` and `/retry` right after a turn ended are no longer refused as if it still ran (T135-001).
- On Connections, Remove pressed right after another change to a server works, and a refused Remove keeps the sheet and
  says why (T135-002).

#### Fixed (fix-T133: the findings of the part B security round)

- A tool's result, a file, a page or a model's text can no longer write a line that reads as another speaker in what `/btw`
  and `/compact` send (T133-001).
- The exported board's lanes, days and stalled marks are the team's: this machine's unpublished work moves no card there
  (T133-002).
- A work record names no commit whose every changed file `team.redact` keeps out, hidden files included (T133-003).
- `p` in the terminal's map publishes only the record that was shown; a changed one is shown again. `/team publish <chat>
  --yes <hash>` is new, and `--view` gives the hash (T133-004).
- A config warning shows a project's ids and keys with control characters escaped (T133-005).

#### Fixed (T131: the desktop app's security round)

- The install line never writes through a link that a command left: programs, icon, menu entry and licence files go into a new file of an unguessable name, then are renamed; a link at `hae` or `hae-app` stops the install (T131-001)
- A command of the agent cannot read the Orion browser's cookies, sites' data or cache, which it keeps outside its own profile folder (T131-006)
- A command of the agent cannot replace the `hae` the desktop app's icon starts, also when the session runs another copy of `hae` (T131-002)
- A script of the desktop app's page cannot open an address in the browser without a click or a key of the person (T131-003)
- Text a login shell's files print cannot pose as the environment the desktop app gives its engines (T131-004)
- Huge counts of what runs cannot wrap to nothing and skip the closing question (T131-005)
- In the closing question, a folder name that holds a space is quoted, so it cannot read as part of the sentence

#### Fixed (fix-T132, T132-002)

- When git was slow (a busy or slow machine), the team could say your project was "outside the team's scope" and keep no work
  record. It now waits longer for git (10 s instead of 2), says when git did not answer and asks you to try again, and a later
  publish picks the repository up.

#### Fixed (fix-G3, T130-001)

- On a busy machine, `hae run` with a team whose forge does not answer could end with a Tokio panic after the answer. The team
  sync is now stopped as soon as the engine starts to end, not after the rest of the end is done.

#### Fixed (fix-UI1)

- T129-001: a window whose chat was taken back in another window records nothing more for it (checkpoints, trace,
  journal, knowledge, team record), so the other window's `/rewind` no longer names or removes that turn's files.
- T129-002: a going-back refused before it changed anything leaves the chat openable by 0.3.1.
- T129-003: a `/redo` stopped by a crash is finished when the chat is opened; the next message no longer drops the only
  copy of what it overwrote.
- Settings could show the old value after you saved one while the page was still loading, and then refuse your next
  change (T128-001).

#### Fixed (T126)

- With the isolation of T117-004, commands started slowly enough that on a busy machine the team said "outside the team's
  scope" or "nothing to publish" for your own project (T126-001, T126-002). Commands start faster again.

#### Fixed (fix-G1)

- The environment guard of `hae-config` (T117-003) lists the places that clear the environment again: the `claude_picker`
  warm-up now gets a temporary HOME, and the others are recorded with their reasons in the project's notes.
  `scripts/measure-app/measure.py` starts a release `hae` with a temporary HOME and `HAE_NO_REAL_CLAUDE=1` at both its launches.
- `/team publish` with no chat named says `/team publish <chat>` instead of a terminal command (the no-file guard,
  the settings design, §12). The one engine sentence that named a command is reworded; the product is otherwise unchanged.

#### Fixed (fix-PUB1, the public export scan)

- The public export's scan found one read of a removed path: the terminal page's words test read the design's mock.
  It now reads its own copy of the mock's words block (`ui/tests/terminal-words.txt`), and asserts the same things.
  No product change. Known limit: the copy is made by hand; when the mock's words change, it is copied again.

#### Fixed (fix-T115, what a loaded machine showed)

- **A stopped MCP server is gone when it is said to be** (T115-002): its whole process tree is stopped and waited for,
  also when it crashed or exited by itself and left a child.
- **Settings no longer stays on "Reading the settings…"** after a new chat was started quickly (T115-005).
- **An approval shows the program it approves** (T115-007): a path under a folder like `dev-TM3ac` was shown as `***`.
- Tests that failed under load: T115-001, -003, -004, -006.

#### Fixed (fix-LNX4, two Linux tests of rule N on public CI)

- `connections_are_as_without_it` and `where_no_socket_is_lent_programs_still_connect` (`t104.rs`, Linux only) expected
  `EISCONN` from a second `connect` on a socket an event loop had connected without waiting. Linux answers `0` there,
  with and without Haecceity's isolation, so the test now makes the second connect on a blocking connection. No product
  change. Known limit: not run here; the public CI is the first run of this line on Linux.

#### Fixed (security round T118)

- A hook listed in `isolation.outside` whose line runs `git` now starts inside the isolation: git takes programs from
  config files a command of the agent can change (T118-001, T118-007). A start-up line says so.
- A hook behind `/usr/bin/nice` and other starters by full path, `eval`, `find -exec`, `/usr/bin/time`, `lockf` and the
  like no longer runs an unjudged program outside (T118-002).
- A password written in a provider's address closes the settings file to the model (T118-003).
- `request` and `request_uri` in a server's sign-in address are refused (T118-004); more names of this computer are
  known as such (T118-005).
- `/mcp login` and `hae mcp login` no longer keep a sign-in inside a git work tree (T118-006).

#### Fixed (fix-T117a)

- T117-003: running the tests could start your own `claude`. A debug build whose HOME is not your account's now starts
  no real Claude Code; released builds are unchanged.
- T117-002, T117-001: tests no longer get your `HAE_CONFIG` variables, and an example's tests get a HOME of their own.

#### Fixed (fix-T119, faults of the round-4 test)

- `hae serve --permission-mode` is used: new chats start in it (before, `plan` could become the config's `auto`).
- A card keeps the lines of its issue; `team withdraw` takes a card's key; the card question says whether the words are
  in the title or the text; a card nothing has described says it was not read from the forge.
- The terminal sends `/team status`, `/kanban` and other commands the engine answers during a turn.
- A `grep` or `rg` that found nothing no longer draws the "last command failed" reminder.
- `/team publish` with nothing to publish names the command for an earlier chat.
- `hae run` starts the text after a tool call on its own line, so a script reads one more newline between steps.
- Clearer words: a refused command near the stored keys, "1 group omitted", a comment on another repository names it,
  and a teammate is named by login.

#### Fixed (T116-001, sharing a chat)

- `team.chats` written as a list (`["excerpts"]`) in `HAE_CONFIG`, `HAE_CONFIG_CONTENT` or the command line turned the
  sharing of chats on without a warning. It is dropped with the warning the usual form has: only your own settings file
  counts.

#### Fixed (WF2, the web index and the crawler with two processes)

- Two Haecceity processes started for the first time at the same moment no longer take each other's new web index for a
  broken one and move it aside.
- A process that found the web index in use by another one now takes it over when that one ends (within 5 s): it keeps the
  pages it reads again, and removes the pages of sites you denied, which it could not do at its start.
- Two crawlers on one list of pages no longer ask for the same page or sitemap twice, and links found while the other one
  writes are no longer lost.
- Making room in a full index, and removing a denied site's pages, can no longer hit another page when the index changes at
  that moment.
- Known limit: two crawling processes each keep their own waits, so one site can get up to twice the rate.

#### Fixed (WF1, the web engine's small rows)

- A search says when a site's own `Crawl-delay` let it read one page only: `arxiv.org asks for 15 s between requests
  (Crawl-delay); only one page of it was read`. Before, the other pages were missing without a word.
- A search server address (`web.server.url`) that is neither `https` nor on this machine is now said at the start and by
  `/web`; before, it was dropped in silence.
- Two sources on one site now share the slower of their two rates. Before, the one asked first decided.
- Reading a large page no longer holds up the other chats and timers of the process.
- The answer of `hae web search --json` and of a `hae-search` server has a schema file:
  `crates/hae-search/schema/search-v1.schema.json`.
- Known limit: how a source is doing (failures, waits, quota) is known to one running Haecceity, not shared by two.

#### Fixed (fix-T114)

- fix-T114: stopping a command stops everything it started (Esc, Steer, timeout, hooks, the end of `hae`, a signal to it), by pid with SIGTERM then SIGKILL; a reused process number is never signalled, and a timeout that cannot reach everything says so.

#### Fixed (fix-T89s, settings security round 4)

- **A server of your list with no folder of its own is now asked once in each project** (`npx` servers among them), and
  starts in that project. Only a remote server, or one whose full `cwd` is outside the open project and every
  repository, is approved for all projects. Approvals given before ask again once (T89-011).
- An address is shown with the host it connects to everywhere (T89-010). A key inside an address given as a program's
  argument is refused and hidden (T89-012). A second change of a setting made while the first is on its way is saved
  (T89-013). A script can no longer save a field with the browser's editing command (T89-014).

#### Fixed (fix-T92, secrets typed in the page and signing in)

- A sign-in's token, and every other secret Haecceity stores, is hidden when a server or a tool says it back: in results,
  errors and events, before the model, the chat or a record gets it (T92-009). A best-effort filter, not a boundary.
- **Sign in** also names the host that gets the answer when it is not the sign-in page's (T92-001) and shows the query
  the server put in its address; one that sets a value Haecceity sets is refused (T92-002).
- More spellings of this computer are refused (T92-003); a sign-in that cannot be kept says so and keeps the earlier one
  (T92-004); none is kept inside a project from the page (T92-005); a secret's field keeps password managers away
  (T92-006); the page no longer says "Nothing was saved" when it does not know (T92-007); a huge token lifetime is cut
  to ten years (T92-008).

#### Fixed (fix-T90, what 0.3.1 did not get)

- Two look-alikes of `'` are kept out of a subagent's label (T90-007), and a folder that became a link while a write was
  asked is named rightly (T90-009). A key typed on the settings page closes the settings file at once, not at the next
  start (T90-003). The table of every file reader is in the project's notes.

#### Fixed (fix-T88, the team card test that hung on Linux CI)

- `a_card_from_a_note_reaches_the_board` (`crates/hae/tests/team_e2e.rs`) could wait for ever on Linux (T88-001): a stuck
  `hae serve` that kept answering its pings reset the test's 30 s timeout on every ping. Every wait for the server now has a
  60 s bound that a ping does not extend, and fails naming what it waited for. The `hae` runs of the binary tests and the
  team git commands no longer wait for ever on a pipe that a child of git or of `hae` keeps open (10 s, then an error).
  Found by reading: the hang was not reproduced here and Linux was not run. No assertion changed, no test ignored.

#### Fixed (fix-T89, what 0.3.1 did not get)

- A write through a link to a folder that does not exist says so (T89-005); a write to a file replaced while it was
  asked fails instead of saying it succeeded (T89-006); the start-up lines read past `exec`, `nohup` and the like and use
  the `PATH` an item sets (T89-007); a project file named like a store folder (`docs/hae/team.md`) is no longer asked as
  that store (T89-008); two more look-alikes of `"` are kept out of a subagent's label (T89-009).

#### Fixed (fix-T85, settings security round 3)

- A setting of a layer above your own files (`HAE_CONFIG`, `HAE_CONFIG_CONTENT`, a project's file, the command line) no
  longer hides a change from its confirmation or from what the page never does (T85-001).
- An address is always shown with its host (T85-002).
- A local server with no folder whose words could name a file of the open folder (`node server.js`, `npx <package>`) is
  approved per project: you are asked once in each, also for servers approved before (T85-003).
- A double click confirms once (T85-004); a token written as `NAME=value` or a header is refused (T85-005); a broken file
  keeps a list's good items and a server's kind (T85-006); a field saves only what you typed, and Reset resets (T85-007).
- A project's server is not listed as yours; sentences, hints and labels of the page say what happens and name no key of
  a file; hidden characters in names are written out (T85-008 to T85-012).

#### Fixed (fix-T87, what 0.3.1 did not get)

- A subagent's label replaces every quotation mark, prime and ditto mark, in the terminal and the page (T87-010).

#### Fixed (fix-T91r, what 0.3.1 did not get)

- A listed hook's line whose later program is named as `~/x`, `$HOME/x`, in quotes or after a redirection now starts
  inside; `arch` and BSD `xargs -J` are read past (T91-009).
- The words of a config file with a key in it say what holds: with the isolation off a command can still read it; with
  it on, a command already running when the key was written keeps reading it until it ends (T91-006, T91-007).
- An editor's raw view of a tool call (`rawInput`) and the terminal's opened `bash` output show hidden characters
  escaped, as the diff and the page do (T91-008, T91-012).

#### Fixed (fix-T86, New chat)

- A message sent right after **New chat** or `/new` now reaches the new chat, and what you type while it opens stays in the
  editor (T86-002). A refused "Make it private to me" confirmation now says why.

#### Fixed (ST9a, the settings page end to end)

- **Make it private to me** no longer leaves the notice and the disabled controls behind after it worked (T86-001), and
  **Ask again** works for it when the file changed while the question was open (T86-003).
- Tests: the settings page on the real binary with no settings file (`ui/e2e/real-settings.spec.ts`, 10 scenarios): each kind
  of change, the next chat and the next start, Undo and Reset, a file broken, wrong, not private or edited by hand,
  servers, a team on the fixture Gitea, and what the page never changes.

#### Fixed (fix-T82, subagents security round B)

- A `?` deny no longer makes a writing subagent count as read-only (T82-003).
- Subagents that fall back to a provider which takes one at a time now wait for each other (T82-004).
- `/task` no longer calls an agent `(built in)` when a file rewrote its words (T82-005).
- Terminal: two calls with the same id no longer mix the parent's asks and rows with a subagent's (T82-006).
- Terminal: a subagent's label cannot close its own quotes in an ask (T82-007).

#### Fixed (fix-T84, the findings of T84)

- **The `write` and `edit` tools ask before writing where commands may not** (the config, data and state folders, the
  running `hae`, macOS's launch agents), by any name of the place: in every mode, yolo included, whatever your allow
  rules or an "always" say; `--auto` refuses (T84-002).
- The settings page cannot give a new program, argument or variable to anything listed in `isolation.outside`, nor
  add it again after removing it; change it in your settings file (T84-001).
- What starts outside the isolation (listed hooks and servers, the browser opener) no longer runs a program a command
  planted on your `PATH` (T84-003; its final form is in 0.3.1).
- README, SECURITY.md and the guides name Linux and the servers that outlive a new secret (T84-004).

#### Fixed (fix-T81, settings security round 2)

- **A plugin's server keeps its address and program**, and with them its header and variables: the settings page's check
  now loads the whole config folder (T81-001).
- With a settings file that does not load, a change is decided from the file as written, not from the settings at the
  start (T81-002); such a file is reported as not loading (T81-011) without quoting values (T81-010).
- A confirmation shows a program whole, with its arguments told apart (T81-003). A server is added only as a whole
  entry (T81-004), and not as a program of whatever folder Haecceity runs in (T81-008).
- Addresses and `--token` words leak into no row or log (T81-005, T81-006); Undo is offered only where it works
  (T81-007); a server with its own stored secret can be turned off (T81-012).
- The confirmation of a server's address shows its path, so two servers of one host differ; the path stays hidden
  everywhere else (T81-009, the owner's decision).

#### Fixed (SA7d)

- Web page: a subagent ended with Esc or Stop says `stopped by you`, not `failed`.

#### Fixed (fix-T70ui)

- Web page: the `task` permission ask shows the child's brief as quoted plain text, with how much is cut (T70-003).
- Web page: the `task` tool is matched without ASCII case, as the engine does (T70-001).

#### Fixed (fix-LNX)

- The Linux test target `isolation` compiles in public CI again: its start-probe test no longer sets the process environment
  in an `unsafe` block, which the workspace forbids; it re-runs itself with a cleared environment, as the macOS copy does
  (T83-001). Test code only.

#### Fixed (fix-T80)

- `cargo build -p hae-serve` (and `-p hae-host`, `-p hae-acp`) alone builds again: `hae-host` declares tokio's
  `rt-multi-thread` (T80-002).
- The terminal tests wait for the interface to be drawn before they type, so they no longer fail when run together on a
  loaded machine (T80-001). Test code only.
- `cargo test -p hae --test trust_t30` no longer fails on macOS: the tests no longer count their limits from a start
  that macOS can hold for seconds (T80-003). Test code only.

#### Fixed (fix-T70, subagents security round A)

- The `task` ask shows what the subagent is told (the brief's first 200 characters, and how many more there are), not
  only the model's description: terminal UI and ACP; the request carries `brief` and `brief_more` (T70-003).
- A `task` call the model spelled `Task` keeps the cancel grace, its label and its row, and is in the chat's journal
  (T70-001).
- A subagent's report reaches the parent model with control and invisible characters made visible (T70-002).

#### Fixed (fix-T68)

- Settings: a server's folder is part of a relative program and is never changed in place (T68-001); an address's user
  info, path and query reach neither the settings log nor `settings/get` (T68-002); a forge host in another case is decided as its lower-case form
  (T68-003).

#### Fixed (fix-RES)

- The catalog refuses every `{env:NAME}` the person's own config uses (a command line, a plain `env` value), not only
  header and secret-shaped ones, for a catalog server (T54-013).
- The web page words a refused `mcp_catalog.url` as written and no longer offers Try again (T54-012).
- Bug files T58-004 (`<host>` line, fixed by T58-013), T59-005, T59-006 and T59-007 now record their verification:
  the fixes were already in the code.

#### Fixed (first packages)

- **An interrupted subagent's tokens are counted** (T66-001). A child's tokens are added to the session's total as
  each of its responses arrives, so Esc during a child no longer drops them; a child cancelled by Esc is waited for
  up to 5 s, so its trace record and ledger line are written too.
- **Any model, from the page.** The set-up's model step saves any model id a provider offers, also one Haecceity
  has not measured; it no longer answers "put this line in the file". `/config set model` (and
  `fallback_models`, `knowledge.model.model`) takes any well-formed id of a provider that exists (ST-A).
- **Security (T67-001):** a value saved from the page, the TUI's `/config set` or `hae setup` can no longer name a
  file or a variable. One that holds `{file:` or `{env:` is refused before the file is touched, for every key;
  before, `["{file:<path>}"]` saved as a favourite model came back with the file's content in the model picker's
  list. Open in 0.3.1 too.

### Detail: security

#### Security retest T148 (test-RT148: the last independent retest before 0.3.2)

- fix-T146 and fix-T146b, fix-T143 and fix-T141, fix-T140, fix-T134a, fix-T134b and fix-UI2 were retested by roads their own
  tests do not take. Hold: the closed data and state folders by 27 roads (another case, `/.vol`, the firmlink, `..` out of the
  three open folders, links, a hard link, a clone, archives, copies, a search of the home, a rename) and in the other Unicode
  form, and the open folders take no write; no tool leaves its chat's saved outputs for another chat's; a search from a folder
  allowed for the chat stays in it; the home and what holds it are known by every spelling tried; `hae serve` names no project
  in any refused folder; a part of a rules list, a whole agent, a Reset or an Undo never loosens your rules unasked, nor does
  the mode cycle take a key; an argument is data in every quoting of a command's shell part. Tests: `t148.rs` in
  `crates/hae-core/tests` and `crates/hae/tests`, `crates/hae-config/tests/t148_places.rs`,
  `crates/hae-host/tests/settings_t148.rs` and two `kernel::t148_*` tests in `crates/hae/tests/isolation.rs`; findings ignored
  with their numbers.
- Found: in a project, after "for this chat" on edits, a start file the key list does not name (`~/.bash_aliases`,
  `~/.bashrc.d/`, `~/.oh-my-zsh/custom/`, `~/.zlogout`, `~/.bash_logout`) is written behind its folder's question with no diff
  (T148-001, medium); the key places still miss messengers' sign-ins, wallets, cloud tools' tokens and other agents' keys
  (T148-002, medium); a project folder's name is written into the system prompt unescaped (T148-003, low).

#### Security round T146 (test-SB12: the projects sidebar and the start with no folder; findings of that day)

- SB1 to SB7 and SB10 (and SB8, SB9 where names are drawn) had an independent security round. Hold: a chat with no folder refuses a
  search of the home by every spelling tried but one, in a subagent too, and writes nothing into its empty folder; no road
  reaches Accept edits or Auto there (a plan's approval, a plan answered for the whole chat, `/mode`, the wire); a key place is
  known by what it is, in another case or through a link; `hae serve` carries nothing before the token, refuses a line break in
  a page's line, never reuses a connection's number and opens a place only by its id on the list; where the port is open to
  commands one place is served; the window draws every name through `visible()`. Tests: `t146.rs` in `crates/hae-core/tests`
  and `crates/hae/tests`, `crates/hae-config/tests/t146_places.rs` and one test in `crates/hae/tests/isolation.rs`; findings
  ignored with their numbers.
- Found: after one "for this chat" on an edit, a chat with no folder writes `~/.ssh/authorized_keys` or `~/.zshrc` behind a
  question that names the folder and shows no change (T146-003, high); on macOS `/System/Volumes/Data` holds the home but is
  not above it for the guard and the judge, so it is offered for a whole chat, searched and taken as a project, and a command
  then runs in `~/.ssh` spelled through it unasked (T146-001, medium); the key places miss the tokens of `tea`, `glab`,
  Copilot, Gemini, Ollama and others, fish's start folders and Terminal's histories (T146-002, medium); a command reads every
  chat's saved tool outputs, from before SB (T146-004, medium); `/knowledge` there gives a wrong reason (T146-005, low);
  `hae serve` says "project .ssh" for a folder it refuses, and not that one place is shown on an open port (T146-006, low).

#### Security (fix-LNX6: the install line on Linux)

- On Linux the install line could say "installed" when another program had put a link at `~/.local/bin/hae` just after it. It
  sees that now, and fails (T134-006).
- A data folder and an install folder on two mounts of one disk no longer stop it with "another program is changing". On two disks,
  the installed bytes are checked against the private copy, and a program is started once from there only.

#### Security (fix-T134a: three findings of the retest)

- A command of the agent cannot write your global git settings any more (`~/.gitconfig`, `~/.config/git`, the files they include):
  `git config --global` in a command says "Operation not permitted". The team clone's git runs no program that a git setting
  names, and takes only your proxy, certificates and address rewrites from them. Your forge sign-in is given to it over
  `https` only (T134-005). If you used `core.sshCommand` for the team repository, put it in `~/.ssh/config`.
- The install line makes and checks every file in Haecceity's data folder, which no command can write, and puts it in place in one
  step; it says "installed" only of the file it made. `~/.local/bin/hae` and `hae-app` are closed to commands, whichever `hae`
  runs (T134-006).
- A `tmate` session, and a private socket of any program that holds a terminal (a renamed multiplexer, kitty, WezTerm), is closed to
  commands, also when it ran before them (T134-004).

#### Security round T134 (test-RT134: the one retest of 0.3.2; findings of that day)

- The fixes of T121, T117c and T126, T118, T124, T129, T131 and T133 and the gates' product faults were tried again by shapes
  their own tests do not use. Hold: pictures are sized as drawn by six more GIF and JPEG
  shapes; a call id cannot open a reminder by look-alikes, hidden characters or case; a server's instructions stay in their
  block; a program that resolves its relative socket names into the person's `tmux` folder opens no session after fix-T126;
  a key written as `{env:}` in an address is hidden from children and terminals; `/btw`'s chat has no unquoted line by any
  other line end. Tests: `t134.rs` in `crates/hae-core/tests`, `crates/hae-config/tests`, `crates/hae-provider/tests` and
  `crates/hae/tests`, `crates/hae-tools/tests/t134_pictures.rs` and one test in `crates/hae/tests/team_e2e.rs`; findings
  ignored with their numbers.
- Found: a later chat's `session_search` finds the `.env` a command's `@path` read, and the chat's title holds it (T134-001,
  medium); a project server's name closes the MCP instructions' block of the prompt (T134-002, low); a window open before a
  `/redo` stopped takes a message on the half-redone chat (T134-003, low); a `tmate` session that runs before a command is
  open to it on macOS (T134-004, medium); a global git config a command wrote runs a filter in the team clone's git, which
  copies the forge tokens out (T134-005, high, documented); a job of the agent watching `~/.local/bin` takes the place of the
  `hae` the install line installs (T134-006, high); `hae app` drops `--permission-mode` (T134-007, medium); `/team publish
  ses:<this chat>` passes the running turn's refusal, and `--yes <hash>` with another chat waiting publishes a record nobody
  was shown (T134-008, low).

#### Security round T133 (test-SECB: part B; findings of that day)

- Part B (B0, FI1, FI2, AR1, LG1, WF1, WF2, CB1 to CB4, MP1, MP2, PG1 to PG3, TX1, TT1) had an independent security round. Hold: an issue is posted once, to the repository, host and account its hash names, and
  says when the forge's answer is unknown; the exported board links only to a card's own host, without user info or query,
  and holds no planted key or markup; a revoked trust answer is asked again; `/copy` removes the characters the screen strips;
  `/btw`, `/tasks stop`, a waiting prompt's change, a rename, an export and a server's prompt are a person's acts only; a
  server's prompt is shown every time in every mode; a rename writes nothing through a planted link; hostile literals in
  Java, Kotlin, Ruby and PHP end in time. Tests: `t133_partb.rs` (`crates/hae-core/tests`, `crates/hae-team/tests`),
  `crates/hae-knowledge/tests/t133_lang.rs` and one test in `crates/hae-tui/src/map_chat_tests.rs`; findings ignored with
  their numbers.
- Found: a tool result can write a turn of the person into the chat `/btw` sends, which goes as one text (T133-001, low); the
  exported board's lanes count this machine's own unpublished work (T133-002, low); a work record names a commit whose only
  change is a file `team.redact` keeps out (T133-003, low); `p` in the terminal's map publishes the record as it is at Enter,
  not as it was shown (T133-004, low).

#### Security round T131 (test-DA8: the desktop app; findings of that day)

- DA1, DA2a to DA2c, DA3, DA5 and DA6 had an independent security round. Hold: a command reaches
  neither the window's channel nor the app's socket, by any spelling of its place tried; a `hae serve --app` that a command starts
  itself is trusted as a page but stays inside that command's policy, its terminal too, and ends with its channel; the window never
  leaves the app's address and opens no folder, file or program for the page; the trust screen's click and key rules hold in WebKit;
  names in the title, the menu and the questions are drawn with nothing hidden. Tests: `t131_` in `crates/hae/tests/isolation.rs`,
  `crates/hae-app/tests/t131.rs` and `t131_window.rs`, case 11 of `scripts/test-install.sh`; findings ignored with their numbers.
- Found: the install line writes through a link that a command left at its temporary names, and installs that link as `hae` and
  `hae-app` (T131-001, high); Orion's cookies and sites' data are outside the browsers' rows (T131-006, medium); what the icon starts
  is not protected when the session runs another `hae` (T131-002, low); a script of the page opens addresses in the browser without
  a click (T131-003, low); text a login shell's file prints can stand for the environment the engines get (T131-004, low); two
  windows' counts of what runs can wrap, and closing then asks nothing (T131-005, low).

#### Security round T129 (test-RW8: going back in a chat; findings of that day)

- RW1 to RW7 had an independent security round. Hold: a planted index line or redo record writes
  nothing outside the project, under `.git`, in a `.env` or a file that runs later, also when the project holds Haecceity's
  own folders; the checkpoint folder stays private (0700, 0600) and no team builder reads it; a steer or a waiting message
  that says `/undo` goes back nowhere; in a window whose chat was taken back elsewhere every acting form is refused and
  `/branch` copies the chat as it is on the disk; the page and the terminal draw hostile names and first lines as visible
  text. Tests: `t129_rewind.rs` (`crates/hae-core/tests`, `crates/hae-tui/tests`) and `ui/tests/t129-rewind.test.tsx`;
  findings ignored with their numbers.
- Found: a turn of a window whose chat was taken back still writes the chat's checkpoint index and trace, so the other
  window's next going-back removes a file of that turn as its own (T129-001, medium); a crash inside `/redo`, after its
  files and before its save, lets the next message drop the only copy of what Redo overwrote (T129-003, medium); a
  going-back refused after its first step ("Nothing was changed") leaves the chat in format 3, which 0.3.1 hides (T129-002,
  low).

#### Security fixes (fix-T124, terminals in the page)

- **A terminal no longer gets your model keys** when `hae serve` was started with them and no chat had run yet (T124-002).
- **The agent's commands can no longer use WebKit, the background downloader or the proxy-script agent of macOS to reach
  `hae serve`** (T124-001). Cost: a command cannot use a `WKWebView` or a background URL session.
- **Opening a terminal in a project now also asks** when a `git status` there would run a hook (`post-index-change`), and
  looks inside the repositories the project holds (T124-003).
- On Linux, a command can no longer take a new terminal of the page before its shell does (T124-005), and a closed
  terminal whose job ignores the hang-up no longer leaves its shell behind (T124-004). Not run on Linux here.
- Known limits: macOS has other services that fetch for a caller; `trustd` still gets a certificate's addresses (GET only).

#### Security (fix-T117c)

- A command under the isolation can no longer reach a `screen`, `tmux`, `zellij`, `dtach` or `abduco` session of yours that
  you start after the command began, wherever its socket is (T117-004). Commands no longer get `STY` and `TMUX`.
- Each command gets a folder for the `tmux` and `screen` sessions it starts itself, whose usual folders are closed
  (T125-001). The next command cannot reach them. macOS's own `screen` still opens no window inside the isolation.
- Known limits: on macOS a socket that only your account may use, made after the command began, is closed to that command
  outside `$SCREENDIR`; its next command reaches it. Linux was not run here.

#### Security fixes (fix-T121, the findings of AT10)

- **`session_search` and `/search` take only what the person typed** (T121-001): a file or page attached to one chat,
  `.env` included, is no longer found from another. Older sessions are covered too.
- **A picture is sized as it is drawn** (T121-002): every frame of a GIF counts against the 8000 px limit and the page's
  budget; a PNG or JPEG whose headers could mislead is refused.
- **A tool call's id cannot open a reminder** under a tool's picture (T121-003).
- **An MCP server's instructions are capped, escaped and held in their block** (T121-004).

#### Security (DA6, the desktop app and your browsers)

- The agent's commands can no longer change the desktop app: the window's program, `~/Applications/Haecceity.app`, and
  on Linux the menu entry and its icon. Nor can they connect to the running app and open a window.
- **The agent's commands and tools can no longer read your browsers' folders** (Chrome, Firefox, Safari, Edge, Brave and
  others: sign-ins, history, cache), on macOS and Linux. Tests that drive a browser with a profile of its own work as before. A
  command that needs your own profile (a downloader that borrows your sign-in, `mkcert -install` for Firefox) is refused:
  run it in your own terminal, or start that session with `HAE_ISOLATION=off`.
- A command that names `hae app`, `hae serve --app` or `hae-app` asks you first, in every mode.
- Known limits: a browser that is not on the list, one whose profile is somewhere else, and one started for the first time
  during a session (until the next start) are not covered.

#### Security round T121 (test-AT10: attach, Steer and pictures; findings of that day)

- AT1 to AT9 and AT7w had an independent security round. Hold: no link, hard link,
  descriptor or other spelling gets another chat's file or picture to the model; an upload's name opens nothing and a
  secret's name is refused in any spelling; a picture's name cannot close its line; what a person attaches is not what
  they said to the core, a team record or the title; `data:`, `file:` and `javascript:` addresses fetch nothing; a steer
  changes no permission and no mode, and no command makes one. Tests: `t121_attach.rs` (`crates/hae-core/tests`) and
  `t121_pictures.rs` (`crates/hae-provider/tests`); findings ignored with their numbers.
- Found: `session_search` gives a later chat's model what the person attached, a `.env` read once included (T121-001,
  medium); a GIF whose first frame is larger than its screen passes the 8000 px limit and the page's budget (T121-002,
  medium); a tool call's id is written unescaped under the pictures' reminder (T121-003, low); an MCP server's
  instructions reach the system prompt uncapped and can close their block (T121-004, low, before 0.3.2).

#### Security (fix-T117b)

- A command under the isolation can no longer type into a running `screen`, `tmux`, `zellij`, `dtach` or `abduco`
  session, wherever its socket is (T117-004).
- QUIT, USR1, USR2 and the other ending signals stop `hae`'s commands before it ends (T117-005).
- Stopping a command also ends children started while it stops and daemons that keep its output (T117-006).
- With no process list, a remembered background job's group number is no longer signalled (T117-007).

#### Security round T124 (test-TM6: terminals in the page; findings of that day)

- An independent round over TM1 to TM5, through the built binary with the isolation as
  shipped. Tests: `crates/hae/tests/t124.rs`; each open finding is an ignored test under its number.
- Found: **high**, a command of the agent reaches `hae serve`'s ports through WebKit's network process (`osascript` and a
  web view whose base address is the server's) and through `nsurlsessiond`, and the browser keeps the page's token in a
  plain file of its profile, so with both the command opens a terminal and runs a shell outside its isolation
  (T124-001; two `mach-lookup` rows close both, measured). Medium: a terminal gets the model keys `hae serve` was started
  with, because its environment is fixed before any chat has named them (T124-002); a git hook the agent planted
  (`post-index-change`) runs at a git-aware prompt before a key is pressed, and the folder question does not ask
  (T124-003); on Linux, by reading, a command can take a new terminal's device before its shell does (T124-005). Low, on
  Linux by reading: a closed terminal whose job ignores the hang-up stays unreaped (T124-004).
- Held: who may open a terminal, rule T against the page's own terminal, rule N's spellings, inherited descriptors, no
  `HAE_` variable, no phrase in any file even at the most verbose log, the end on macOS, `terminal.enabled`, the frame's
  checks and policy, the link rule, the paste filter, both bridges.

#### Security round T118 (test-RT118: the retest of T91, T92 and T89-010 to T89-014; findings of that day)

- The fixes of rounds T91, T92 and T89's second set had an independent retest by shapes their own tests do not use. Held: T91-002, T91-004 (a typed secret, the settings file with a key), T91-012 (twelve
  more characters and sequences), T92-006, T92-008 (a refresh), T89-010 (ten more address spellings), T89-012 (seven
  more), T89-013 (four sequences), and the rest by reading; T91-006 and T91-007 are words only, and what they leave open
  is said. Tests: `crates/hae/tests/t118.rs`, `crates/hae-mcp/tests/t118.rs`, `crates/hae-config/tests/t118.rs`,
  `crates/hae-tui/src/subagent_tests/t118.rs`, `ui/tests/settings-t118.test.tsx`; findings ignored with their numbers.
- Found, none high: a listed hook's `git` reads the person's global git config, which a command of the model writes, so
  a filter put there runs outside with the stored keys (T118-001, medium); the repository's config is checked, then read
  again by git, so a filter swapped in runs outside (T118-007, medium, 18 of 60); `request_uri` and `request` in a
  server's sign-in address are not refused (T118-004, medium); and four low ones: a hook's program behind a starter
  named by its path, `eval`, `find -exec`, `/usr/bin/time` or `lockf` runs outside (T118-002), a provider address's user
  info is read by the model (T118-003), the hosts-file names of this computer pass (T118-005), `/mcp login` in a chat
  keeps tokens inside a git work tree (T118-006).

#### Security round T117 (test-RT117: the retest of fix-T112, TM3a/TM3c, fix-T114 and T116-001; findings of that day)

- The four fixes had an independent retest. Hold: test programs and doc tests get a
  HOME of their own; six more ways to another terminal are refused under both policies; the pairing folder is closed
  to both even when made after them, and `--open` leaves the secret in the page alone; a stopped member is killed and
  no process next to a command is signalled; no spelling of `team.chats.share` from a variable, the CLI or a session
  turns sharing on. Tests: `t117.rs` in `crates/hae-config/tests`, `crates/hae-tools/tests` and `crates/hae/tests`;
  findings ignored with their numbers.
- Found: a test that starts `hae` with a cleared environment drops the guard and starts the person's `claude` (`hae acp`
  as `acp_e2e.rs` starts it, T117-003, high); a command types into a `screen` session whose sockets are in a
  `SCREENDIR` folder, and the line runs outside the isolation (T117-004); USR1, USR2 and QUIT end `hae` without stopping
  its commands (T117-005); children a TERM-ignoring parent starts into their own sessions during the stop, and a daemon
  made by a TERM handler, outlive it (T117-006); the runner passes `HAE_CONFIG` and `HAE_CONFIG_CONTENT` on (T117-002),
  and starts an example's tests with the person's HOME (T117-001); with no process list a remembered job's bare group
  number is killed (T117-007, by reading).

#### Security (TM3b, the port of the web page)

- **A command of the agent can no longer act as your browser** (T67-002): the page's sign-in is in a file of your browser's
  that a command can read, and with it a command could answer questions and change settings as you. With the isolation on, no
  command of any `hae` can now connect to the ports `hae serve` takes, on macOS and Linux. Nor can one listen there while no
  server runs, where your browser would take it for the page; a `hae serve` that the agent itself starts needs `--port`.
- **`hae serve` now takes a fixed port**, the first free of 29760 to 29775, instead of any free one. `--port N` works as
  before, `--port 0` is any free one, and a port outside those sixteen says at start that commands can reach it.
- On Linux a program can no longer change the address of a connection after it was checked; this holds for the sockets of
  `tmux` and `screen` too.
- Known limits: a proxy, a port forward or a browser with a debugging port that you run still leads to the page. On Linux a
  local service sees Haecceity's process as the one that connected, and in Docker with its default profile a program made
  for it can still change the address in time.

#### Security (TM3a and TM3c, the terminal and the pairing link)

- **A command of the agent can no longer write on, or read, a terminal it did not make** (T113-001): with the isolation
  on, the terminal `hae` runs in and every other window of yours are closed to it, on macOS and Linux. Before, a command
  could paint a false question on your screen or take what you typed. `script`, `expect`, and builds and tests that make
  a pseudo-terminal of their own work as before.
- **`hae serve --open` no longer shows the pairing secret in the process list** (T113-002): the browser is given a small
  file, yours alone and removed after ten seconds, that takes it to the link. To let it in, the server now answers one
  kind of visit that starts elsewhere, a tab going to the bare page; every other cross-site request is refused as before.
- Known limits: on Linux a terminal no program controls yet is open for that instant; with the isolation off nothing of
  the first point holds; a browser that may not read hidden folders (a snap) does not open the file: use the printed link.

#### Security round T87 (test-RET2: the retest of T82 and T84; findings of that day)

- The fixes of rounds T82 and T84 had an independent retest: T84-001, T84-003, T82-001 to
  T82-006 hold at the root by new shapes; T84-002 holds for every spelling by path and on every front end (`hae run`,
  the terminal, ACP, `hae serve`, subagents, batch items), with three holes, and T82-007 only for the reported quotes.
  22 tests: `crates/hae/tests/t87.rs`, `crates/hae-core/tests/t87_round.rs`, `crates/hae-host/tests/settings_t87.rs`,
  `crates/hae-tui/src/subagent_tests/t87.rs`, `ui/tests/t87.test.tsx`; findings ignored with their numbers.
- Found: on macOS the `write` and `read` tools reach the engine's open files in its data and state folders (the trace,
  the log, the knowledge store) by `/dev/fd/<n>`, with no ask (T87-001, high); a link swapped while an ordinary ask is
  open sends the approved write into Haecceity's folders (T87-002, high); a missing `~/Library/LaunchAgents` written by a
  folded spelling (`LaunchAgentſ`) with no ask (T87-003, medium); and seven low ones: outside servers through `env`
  and hooks' later programs not named at start (T87-004), a memory or team write asked twice or four times (T87-005,
  T87-009), a protected file asked at every write (T87-006), one protected write ending a `--auto` run (T87-007), an
  editor not told why a protected place asks (T87-008), a subagent's label closing its quotes with a look-alike (T87-010).

#### Security round T90 (test-RET4: the retest of fix-T89; findings of that day)

- The T89 fixes had an independent retest. `read` and `grep` hold at the root for every
  change between the decision and the read tried (a link re-pointed or renamed over the file, the parent folder
  replaced, a fifo, `/dev/fd`), 200 attempts per shape with no person and with one "Allow once", isolation on and off;
  every write of a file in the config folder is asked with its diff in every mode, front end, subagent and batch item
  tried. Tests: `crates/hae/tests/t90.rs`, `crates/hae-tui/src/subagent_tests/t90.rs`; findings ignored with their
  numbers.
- Found: `@file` in a message or a command reads a project file that is a link to the stored key and sends it to the
  provider (T90-001, high); the readers of a session's start (`AGENTS.md`, `.hae/learned.md`, project agents and
  commands, a project config's `{file:}`) and `@file` judge by name and read by name, so a racing link sends a no-read
  file (T90-002, medium); a literal `provider.api_key` in `hae.jsonc` is readable by the model, isolation on or off
  (T90-003, medium); an editor is shown a protected write's diff with its invisible characters as themselves (T90-004,
  medium); and six low ones: `list` and `glob` name a no-read folder's files through a replaced folder (T90-005), a hard
  link is read with the isolation off (T90-006), two look-alikes of `'` close a subagent's label (T90-007), a new
  project config file spelled with a folded letter is written unasked in accept-edits (T90-008), a false "does not
  exist" (T90-009), and launchers the start-up lines miss (T90-010).

#### Security round T92 (test-STR4: typed secrets and signing in from the page; findings of that day)

- ST7a, ST7b and ST7c had an independent security round. A typed secret is in its own file and
  nowhere else, through failed and simultaneous writes, swapped files, hostile names, a plugin's or project's server of
  the same name and every spelling a model tried; a sign-in is its window's, and a forge's app does not change while its
  sign-in is kept. Tests: `crates/hae-host/tests/settings_t92.rs`, `crates/hae-core/tests/secrets_t92.rs`,
  `crates/hae/tests/t92.rs`, `ui/tests/settings-t92.test.tsx`, `ui/e2e/settings-t92.spec.ts`; findings ignored or
  `it.fails` with their numbers.
- Found, none high: the page names the host of the sign-in page but not the one that gets the answer (T92-001, medium);
  a server's own query in its sign-in address is not shown and comes before Haecceity's values (T92-002, medium); a
  sign-in's token that its server quotes in a tool's result reaches the model (T92-009, medium); and six low ones: more
  spellings of this computer pass (T92-003), false words after a sign-in that could not be kept (T92-004) or whose end is
  not known (T92-007), a sign-in kept inside a project (T92-005), a secret's field that invites the password manager
  (T92-006), a token lifetime that overflows (T92-008).

#### Security round T89 (test-RET3: the retest of T87 and T85; findings of that day)

- The fixes of rounds T87 and T85 had an independent retest. T87-002 (writes) and T87-003
  hold at the root, by every change between the decision and the write tried and every fold of the volume; T87-001
  does not: `read` still reads by name after the ask for anything that is not a regular file it could open, and `grep`
  reads by name before its check. T85-001 holds for every layer; an approval of T85-003 serves no other project and
  cannot be forged from a project file. Tests: `crates/hae/tests/t89.rs`, `crates/hae-host/tests/settings_t89.rs`,
  `crates/hae-tui/src/subagent_tests/t89.rs`, `ui/tests/t89.test.tsx`, `ui/tests/settings-t89.test.tsx`,
  `ui/e2e/settings-t89.spec.ts`; findings ignored, `it.fails` or `test.fail` with their numbers.
- Found: a link swapped while a `read` is asked, or raced with no ask, gives the model the stored model key (T89-001,
  high); `grep` raced the same way (T89-002, high); one "always" on a file of the config folder that an outside hook
  runs lets the model's later rewrites run with no policy, unseen, in the same chat (T89-003, medium); a server that
  reads the open project by `-mserver`, `-rx`, `sh -c "npm start"`, a relative folder or `PYTHONPATH` is approved for
  every project (T89-011, medium); and ten low ones: "always" for a config file by a folded name (T89-004), unclear or
  false results of a write (T89-005, T89-006), start-up lines that miss or misname outside programs (T89-007), store
  asks for any path holding `hae/<folder>` (T89-008), two quote confusables (T89-009), a second address parser in
  `hae mcp list` and `/config` (T89-010), a key in an address given as a server's word (T89-012), a second change of a
  row dropped with no words (T89-013), and a script's editing command saving a field (T89-014).

#### Security round T85 (the settings page and its host; findings of that day)

- The settings had a third independent round: the fixes of T81 by other shapes, the page's gestures,
  sheets and words, and the string test's list. Tests: 19 in `crates/hae-host/tests/settings_t85.rs` (9 ignored findings),
  11 in `ui/tests/settings-t85.test.tsx` (7 expected failures), 7 in `ui/e2e/settings-t85.spec.ts` (4 expected failures).
  Open: a layer above your settings file (`HAE_CONFIG`, `HAE_CONFIG_CONTENT`, the command line, or a project's own web
  limits) hides a write from the confirmation and from the rule that a held server never moves (T85-001, high); an
  address with an `@` after its host is confirmed as `https://…` (T85-002); `node server.js` with no folder is approved
  for every project (T85-003); a double click on a confirmation saves and then says nothing was changed (T85-004);
  eight low ones (T85-005 to T85-012).

#### Security round T84 (the isolation of the agent's commands; findings of that day)

- The isolation had an independent verification round on the 0.3.2 line: every row of the
  policy on macOS and Linux, the T60 fixes by other shapes, and the paths new since (subagents, parallel and batch
  children, the team start probe, hooks, servers, `hae run`, ACP), and where an off isolation is said. 22 tests in
  `crates/hae/tests/isolation.rs` (4 ignored findings), 2 in `acp_e2e.rs`, 1 in `crates/hae-serve/tests/isolation_header.rs`,
  1 ignored in `crates/hae-host/tests/settings.rs`; the Linux ones are compiled by a cfg swap on macOS and first run in CI.
  The T60 fixes hold. Found, and fixed by fix-T84 below: the model's `write` and `edit` tools write the running `hae`, `~/Library/LaunchAgents` and the
  config, data and state folders with no ask in `hae run --auto` and `--yolo`, and the next command then runs outside the
  isolation (T84-002, critical); a name in `isolation.outside` given a new program through the settings page (T84-001,
  medium); a listed hook runs a program a command planted first on `PATH` (T84-003, medium); the README and SECURITY.md
  say macOS only (T84-004, low).

#### Security round T82 (subagents, round B; findings of that day)

- Subagents had their second independent security round: parallel children, asks, the batch form,
  `/task` and `@agent`, and what the terminal and the page draw. Tests: `crates/hae-core/tests/subagent_round_b.rs` (15 pass,
  5 ignored findings) and `crates/hae-tui/src/subagent_tests/round_b.rs` (1 passes, 3 ignored). T70-001 to 003 hold. Open:
  "always" on one edit lifts a narrower `deny` of the person's, in the main chat too and in the 0.3.1 line (T82-001,
  medium); six low ones: a project agent's own `deny` becomes a question (T82-002), a `?` deny makes a writer count as
  read-only (T82-003), children that fall back to `nvidia` overlap (T82-004), a project's `explore` listed as built in
  (T82-005), calls with the same id mix in the terminal (T82-006), a label leaves its quotes (T82-007).

#### Security round T81 (findings of that day)

- The settings write path had its second independent security round, after connections, team
  and forges, providers and the broken-file report. Tests: `crates/hae-host/tests/settings_t81.rs` (19 pass, 16 ignored
  findings). Open: a plugin's server takes a new address or program and keeps its header and variables (T81-001, high);
  a file that does not load lets a server move, a signed-in forge open and a changed server be approved (T81-002); the
  confirmation of a program is cut (T81-003); a server sent field by field skips the checks (T81-004); a relative
  program with no folder is approved for every project (T81-008); seven low ones (T81-005 to 007, 009 to 012).

#### Security round T68 (findings of that day)

- The settings write path (ST1, ST2) had its first independent security round. Open:
  a server's folder can move a relative program with its variables (T68-001); a token in a server's address
  reaches the settings log and `settings/get`'s recent changes, and `team.repository`'s user info is served
  (T68-002). Tests: `crates/hae-host/tests/settings_t68.rs`. Fixed by ST6d: a forge host spelled in another case
  was written past its sign-in guard (T68-003).

### Detail: known limits

#### Known limits (subagents)

What they are for:

- Nothing was measured with a real model since the `task` tool's text changed. In 18 runs with the earlier text neither
  Lightning nor Ultra delegated by itself. `/task` does not depend on the model's choice.
- On NVIDIA and on local servers one subagent runs at a time by default, so there they save context, not time.
- A model Haecceity does not know is offered `explore`, however small it is; `subagents.explore: "off"` turns that off.

What is not kept:

- Subagents live in memory: no session file, no resume, no transcript. A record keeps up to 40 calls and 16 files a list,
  never the calls' outputs.
- After a resume, a subagent that failed or was stopped shows its row without facts.
- A subagent that does not end within 5 s of being cancelled is dropped: its tokens are counted, its trace record and
  ledger line are not written. The tokens of a request cut off by a cancel are not counted.
- What a subagent's `bash` changed is listed only with `verify.trace` on.

Running at the same time, and the limits:

- A subagent that can write or run commands runs alone. Esc or Stop ends all of them, not one.
- The limits and the number at once count one open chat: several chats multiply them, and a `hae run` started by the
  model's own `bash` has its own.
- Outside NVIDIA Haecceity does not space its requests; the number at once is the only guard. The first rate limit is met
  by every subagent already running.
- The token limit is checked between requests and every second: a turn can pass it by about a quarter, more with one very
  large answer.
- A subagent's wait on the trust screen, or for its turn at a provider it fell back to, counts against its time.
- A read-only subagent that starts before an MCP server is connected runs without that server's tools.
- Refusing one task's ask with a plain no also refuses the other tasks' asks open at that moment.
- A `task` call refused by a limit still makes the turn's verdict say `called task: effect outside Haecceity`.

Asks and trust:

- An ask to start a subagent shows the first 200 characters of its task. "Always" for `task <agent>` shows no later one.
- A project file can replace the prompt and the steps of `explore`, not its tools; a warning names it. `/task`'s list still
  says `(built in)` when only its model, rules or steps changed.
- Which project-named models are ignored depends on the provider in use when a turn or a subagent starts, so `/model` to
  another provider changes it. `/config` shows an ignored model as written.

What you see:

- `/task` and `@agent` turns have thinking off.
- `/usage` shows no money and no cached tokens. No prompt cache is requested on Anthropic's API.
- An editor over ACP sees a subagent's asks with its name, not its work. `hae run` prints the "one at a time" notice as
  `[error]`, and its permission lines do not show the subagent's task.
- A subagent that falls back to another model shows the first one while it runs.
- In a batch, a task that was refused says `waits its turn` until the whole call ends.
- The page forgets the "one at a time" line on a reload after the turn; the limit still holds. Its `@` list is read when it
  connects, the terminal's when it starts.
- `/task` was checked against mock servers only. On a Claude subscription its first call is replayed under a tool name the
  request may not define; whether the service takes it is not known.

### Detail: settings

#### Settings (0.3.2, ST6a)

- **The model sheet.** Settings › Models › *Model for new chats* is a button with the model's name and its provider;
  it opens a sheet: on the left the providers that are ready (a key from any source, no key needed, or Claude Code
  found), then the ones with **No key yet**; on the right the chosen provider's models Haecceity measured, then the
  ones the provider itself lists, asked when the sheet shows it ("Asked `<host>` for its list just now", **Ask
  again** when it did not answer), a search, a star for favourites, and **Use a model that is not listed**, which
  saves any well-formed id. A model Haecceity has not measured is saved with "Haecceity has not measured this model:
  it uses general settings for it." A provider with no key yet offers **Add a key**, the set-up's key step.
- **Thinking for new chats**: Automatic, then the levels of the model for new chats (Off, Low, Medium, High, and
  Extra high and Max where the model has them; "This model does not think" otherwise). One level writes
  `models.<the model>.enable_thinking` and `.reasoning_budget` in one change; Automatic removes both. A new chat now
  reads the saved budget, so a model whose thinking is a level word (OpenAI, OpenRouter, Claude Code) starts at the
  saved level too; before, only Nemotron did.
- **Providers and keys**: one table, a line per provider: its state in words (Ready, No key yet, Needs no key), where
  requests go, where its key comes from in words ("Saved here on 21 Dec.", "This computer already provides a key for
  NVIDIA. It is used first; …", "A key is written in your settings. It is used first.") and **Add a key**, **Replace**,
  **Remove**. A provider's name opens its sheet: the key, where requests go and what it talks like, as facts; the
  variable a key is read from is named under its **Details** only. No path, variable or command is in the section any
  more; the timeouts follow under "For every provider".
- Fixed: a change to a model the settings file had no entry for (`models.<id>.…`) asked for a confirmation that said
  "These fields are added to every request to this model": the entry's empty fields were classed as asked.

#### Settings (0.3.2, ST6r)

- Settings › Web turns each search source on or off, a switch each, from the list Haecceity has; a source that needs a
  key says "Needs a key" (adding the key is not in this page yet). Web's switch, remembered pages, the two site lists
  and the three budgets change from the page.
- Settings › Knowledge and chats asks in the page before turning chats off the map ("The chats themselves stay") and
  before emptying the text of older chats (from 30 days; Undo says the emptied text does not come back).
- Settings › Terminal: Plain characters is Automatic, Always or Never; each row says it applies the next time the
  terminal UI starts. The keys table waits for the second step.

#### Settings (0.3.2, ST6m)

- Settings › Connections adds a server without a terminal: **Add a server** offers the registry, **At an address** (a
  name and an address) and **A program on this computer** (a name, the program, its arguments one per field, the
  folder it starts in). Both show Haecceity's own confirmation first and are written to your list of servers, which
  also counts as your approval of that server. A server's name opens its sheet: its address or program as a fact
  (never changed in place: remove it and add it again), **Tools it offers** (All · Only these · All but these, from
  the tools it reported), **Stop the chat when it cannot start**, how long to wait for it to start and for a tool, its
  longest result, and **Remove**. A project's server is shown and not changed. **Look for servers in the registry**
  is a switch. No text of Connections or the registry's screens names `hae mcp` or a terminal any more.
- The host: `settings/set` writes a server of your server list (`mcp.json`), and a server added from the page, in
  that file (`hae_config::mcp_write::replace_user_server`, checked against what the page saw), with the same decision,
  confirmation, invariant and log as every other setting; one change set touches one server. A server defined both
  in your settings file and in your list is not changed from the page.

#### Settings (0.3.2, ST5)

- The web page's Settings, rebuilt on the host's own table (`settings/get`), to the approved mock: every setting is a
  row with a control of its kind (a switch, a choice, a number with its unit, its range and its "No limit" or "Off",
  text, a model, an ordered list of models, an agent, a list), a line that says where its value comes from only when
  it is not the default and when a change applies only when it is not "new chats", **Reset** (back to the default:
  the setting is removed from your file), and **Details**, the only place that names the setting in the file. A value
  a project or the start of Haecceity fixes says so, and what your own choice does then. A row the page does not
  offer yet says "Not in this page yet". No row shows JSON, a path to open or a command.
- A change that loosens what Haecceity asks shows Haecceity's own confirmation in the page (what is now, what comes
  after, what it means, "This makes Haecceity less careful" for a weakening); its button names the action ("Start
  new chats in Auto", "Keep Manual") and acts only once its end was on screen for 300 ms, in a focused window, from
  your own click or a key that arrived by Tab. The rest of the page waits while it is open; Escape is Cancel.
- After a change the row says what happened and when it applies, with **Undo** and, when this chat keeps the old
  value, **New chat**. A file changed by hand since the page read it is never overwritten: the row shows the new
  value and asks to choose again. Overview gains **Recent changes** (where from, before and after, Undo, what cannot
  be undone) and **Since you last looked** with **Undo** and **Keep it**. The settings file's state is said in words
  at the top of every section, in Needs you and in Settings file (with **Make it private to me** when other accounts
  can change it). Six sections for people who write code or use a terminal fold under **More settings**.
- Another window's change reloads an open Settings and says so in one toast. A host without `settings/*` shows the
  values read only; the model picker's star and the set-up still save.

#### Settings (0.3.2, ST6d)

- **Team and forges** in the web page's Settings: what the end of a session does, what is published, what may be
  shared from a chat and the two "never published" lists are changed from the page (more of your work leaving the
  machine asks first; less is direct). **Your team** names the team with **Open Team**. **Forges** lists github.com
  and your own, each with whether Haecceity is signed in to it.
- **Add your own Gitea**, in three parts: its address, whether it is on your own network, and its certificate. The
  page reads the certificate file you choose; Haecceity checks it is certificates only (at most 64 KB, no key) and
  keeps its own copy (`<config dir>/forge-ca/`, private to you), and the confirmation shows the certificate's SHA-256
  fingerprint to compare with your administrator's. A forge's sheet turns its private network off or removes its
  certificate (direct) or chooses another one (asks first). The Team place's "Teams do not work on …" offers
  **Add your own Gitea** instead of a link to the docs.
- **Security:** a forge Haecceity holds a sign-in for, and github.com or a GitHub host, keeps its kind, its network
  and its certificate from the page in every spelling of its name (a port, a trailing dot; T69-001), and in another
  case the host name is refused (T68-003, fixed). From the page a forge's certificate is only a copy Haecceity made
  of a file you chose there, never a path; a new certificate is a new copy, so it always counts as a change.
 

#### Settings (0.3.2, ST2)

- The host answers the settings methods of the page (`settings/get`, `set`, `confirm`, `undo`, `seen`, `file`) and
  says so in `initialize` (`settings: true` on a paired WebSocket). Only a browser window you paired can change a
  setting; a stdio client (an editor's ACP adapter, `--stdio`, a script) is refused every one of them. Every change
  is loaded with the settings of a new chat before it is written: one that would not load is refused and nothing
  is written.
- Who decides how a change is made is the host, from what the change does: every setting of the table is compared
  before and after, so a change that loosens something else on the way is caught. A change that only tightens is
  saved at once; one that runs a program, sends your work somewhere or loosens what Haecceity asks is shown first,
  in the host's own words, and saved only when the same window confirms it, at least 300 ms later and within two
  minutes, once, while your settings file is unchanged. A confirmed change is printed in the terminal that runs
  `hae serve`; every other paired window hears `settings/changed`.
- From the page, whatever the request: the isolation is never turned off or widened; YOLO is never the start mode;
  a provider whose key comes from this computer, the settings file or a header never gets a new address; no key
  variable, key file or token variable changes; a forge you are signed in to, or a GitHub host, keeps its kind,
  network and certificate; a server keeps its address and program (remove it and add it again); nothing new is read
  from a variable or a file.
- Every change is in the settings log, with Undo. An undo is decided as a new change (an undo that loosens asks
  first; one whose values were edited in the log, or held a secret, is refused). At most 30 direct changes and six
  confirmations a minute per window. "Keep it" (`settings/seen`) silences the page's notice only. "Make it private
  to me" sets your settings file to 0600 after a confirmation.

#### Settings (0.3.2, ST3a)

- A settings file that stops loading while Haecceity runs (a hand edit that breaks it) is no longer silent: every
  new chat starts with "Your settings file cannot be read (<file>: <the parser's reason> on line <n> column <m>).
  New chats use the settings Haecceity started with until it is fixed." A value of the wrong type is named by its
  setting, never quoted. The page's Settings says it too (`settings/get`'s `file.state`, ST2).
- A change that loosens a protection (the list of the settings design, §6.2) is said once at the next start: in
  `hae serve`'s banner, in the terminal UI's first screen ("Since you last looked: isolation.children changed from
  on to off on Tue 22 Dec at 14:02, from the web page."), and to a paired page in `InitializeResult.weakenings`
  (additive under wire 1), which keeps it until the page's "Keep it" (`settings/seen`). Each surface keeps its own
  copy: the page cannot silence the terminal's line.

#### Settings (0.3.2, ST1)

- The writer of your settings file can now change several settings in one step (all of them or none), remove a
  setting so it goes back to the default (from `hae.json` and `hae.jsonc` both, when both hold it), and refuse a
  change when the file was edited by hand at that setting since it was read, so a hand edit is never lost. Writers
  take a lock on the config folder, so the terminal, `hae serve` and `hae setup` cannot write over each other.
  Comments, key order, trailing commas and unknown keys are kept. A setting is named by its parts, so a forge host
  or a model id with dots or slashes is one name.
- A log of settings changes, `<state folder>/settings-log.jsonl` (private to you), with what Undo needs. It never
  holds a secret's text; a change that loosens a protection stays in it until a terminal has shown it. Editing it
  with the agent's tools always asks. Nothing writes to it yet: the page and `/config` do in later packages.

#### Settings (0.3.2, ST0)

- The contract of settings in the page (the settings design, §8, the whole wire of both steps): the methods
  `settings/get`, `set`, `confirm`, `undo`, `seen`, `file`, `secrets/set`, `remove`, `signin/start`, `status`,
  `cancel`, `skills/install`, the notification `settings/changed`, the error code -32023 and
  `InitializeResult.settings`; all additive under wire 1. A setting is named by its parts (`path`). The host answers
  every one with -32023 `not_yet` and `settings: false` until the packages that build them land, so the page keeps
  `/config set`. No config key, event or op changed.
- One table of every setting (`hae-config` `settings`): its control, who may change it and how (direct, confirmed,
  never), the direction in which a change only tightens, when it applies, what a project may do with it, and whether
  the page offers it yet. A key with no row fails the build. From the page the isolation is never turned off, and
  nothing that names a variable or a key file is written; a value that names a file or a variable is refused for
  every kind; `yolo` is no value of the start mode.
- `/config` lists the subagents' eight settings (they were not shown).

- T65 (fix of the chat retest): `/search` follows the one reader rule: a reader that is not a person (`hae run`, a
  stdio or ACP slot, anything under the session mark) gets the framed, capped form, and `hae run "/search --all …"`
  is a forced ask (T65-001); the same share confirm sent twice is one piece, and a withdrawal clears it (T65-002);
  sharing an excerpt of a chat (level 3) is on in this build, off until `team.chats.share: "excerpts"` is in your own
  config and each piece has its own gesture. Known limits: forget withdraws a piece only when the chat's work record
  was published (otherwise `/team withdraw <id>`); where the isolation is off, a `/search --all` built at run time
  is not an ask.

### Detail: tests and documents

#### Added (SB11, the documents about projects and chats with no folder)

- Two new pages in English and Spanish, **A chat with no folder** and **Your projects**, and fifteen others say what changed. `docs/WEB-UI.md`,
  `docs/ARCHITECTURE.md` ("Places"), `docs/PROVIDERS.md`, `docs/CODEBASE-MAP.md` and the README describe one engine a project; `docs/UI-MANUAL-TEST.md` has part 20 (Q1 to Q24).
- `scripts/measure-app/measure.py --projects` also times the first list of 500 chats and the one after it (300 and 20 ms).

#### Tests (test-SETP5, the security round of the settings packages P1 to P5 and installing a skill)

- A new provider's confirmation names the host its requests go to (an internationalised name as its ASCII form, a port, a host
  behind `#`, `?` or `/@`, IPv6, a very long host; user info and a backslash refused), proved with a recorder on the loopback; a
  key saved for a provider of your own reaches no other address after its address is changed from the page, it is removed and
  added again at another spelling, port, scheme or form, or a layer of the start (`HAE_CONFIG_CONTENT`, `--config`, a project
  file) moves it; a new provider carries no other `never` row with `api_key_env: []`; a typed key never goes over plain http to
  another computer; the isolation is only tightened, by any spelling, Reset or Undo; a rule that loosens asks and only a person's
  page writes one; a sign-in's fields, the catalog's address and an agent's prompt ask and are drawn whole; a skill is asked for
  by a person only, fetched from no host of this machine, runs nothing and waits in Review; the fresh lists say whose an entry is
  (`crates/hae-host/tests/settings_t143.rs`).
- Seven findings are open, each with an ignored test that fails until it is fixed: T143-001 (a rules list put in another order
  is saved at once, though it turns a "Never allow" into an allow), T143-002 (a built-in provider's key variable follows an
  address set from the page into every later `hae` that has it), T143-003 (an "Ask first" in an agent's rules undoes a "Never
  allow" of your general rules with no question), T143-004 (`tui.keybinds` puts the permission mode's cycle on PageDown, an arrow
  or Enter with no question), T143-005 (one set adds two providers whose names differ only in case), T143-006 (`skills/install`
  says back the start of a long address that does not parse), T143-007 (Add a language server is always refused).
  `docs/design/notes/test-SETP5.md`.

#### Tests (test-SETP0, the security round of the settings page's base)

- A hook's command asks whether it is added whole, changed alone, changed with other settings or put back by Undo, and the
  confirmation shows it whole with every hidden character escaped; the check command and a hook switched off ask again when
  undone. The Claude login's route has no second spelling (a dotted path, a case variant, a look-alike letter), an agent's
  file added after the page read the settings is not written by a later Confirm or Undo, a project's list entries stay out of
  your file, `team.repository` is never written, and `skills/install` refuses a window that is not a person and a source of
  more than one line without saying it back (`crates/hae-host/tests/settings_t141.rs`).
- Six findings are open, each with an ignored test that fails until it is fixed: T141-003 (a project's command whose
  `` !` `` is made by an argument, `` !$9`…` ``, runs its shell part with no Review; `crates/hae-core/tests/t141_command_shell.rs`),
  T141-001 (a confirmation that removes a whole entry shows its secrets), T141-002 (with no agent named for new chats, turning
  `build` off is saved at once and new chats fail), T141-004 (the folder the Claude login is read from is chosen from the page),
  T141-005 (the dialect `claude_code` is confirmed as "to the same address"), T141-006 (adding a plugin folder does not say its
  programs run). `docs/design/notes/test-SETP0.md`.

#### Tests (test-UP3, the security round of the update notice and `hae update`)

- A command of the agent that strips the session's mark cannot update Haecceity under either policy, by the launcher, the person's
  installed `hae` or the app's engine on a socket pair, even with a home and folders of its own; the person's own update renews the
  same copy (`a_command_cannot_update_haecceity`). A job of the agent that swaps the files of the person's update meanwhile changes
  nothing (T134-006 through this road).
- The answer of the repository as raw bytes: bidi and control characters, shell metacharacters, two `Location` lines, another
  spelling of the host, a server that never answers, a body on `HEAD`, a head of a megabyte. None is a version, none waits more than
  ten seconds. A planted stamp cannot make Haecceity ask at every start; a planted version installs nothing.
- The installer is read from the tag alone (no redirect followed at the second fetch), and its request carries no cookie, no token
  and no version. One update at a time: a second `hae update`, a `--check` and the app's daily question wait for the first.
- A page that forges the app's marks, a session's child, and a project's config cannot start an update or switch the check off.
- Three findings are open, each with an ignored test that fails until it is fixed: T140-001 (the installer's `PATH` ends with
  the install folder, where a command of the agent can leave a tool `install.sh` looks for), T140-002 (after an update stopped
  between its two programs, `hae update` says "the newest version" and leaves the desktop app old), T140-003 (the update's files in
  the default folders are open to a terminal's commands when the app's engine and the terminal see different XDG folders).

#### Tests (fix-G6)

- The test of the team clone's sign-in follows the reads of the git config that come before the clone (T134-005), and now checks
  every git call and every file. A git test whose helper could hold another test's pipe open closes what it inherited.

#### Tests (fix-G2)

- Two tests of the 0.3.2 line are exact again: the guard that no engine code builds a steer no longer flags a match
  pattern, and the pictures message test expects the escaped call id of T121-003.

#### Fixed (fix-T120, tests only)

- Two tests of the `claude-subscription` model picker no longer fail when macOS is slow to start the new fake program
  they write (T120-001). The product is unchanged.

#### Fixed (fix-LNX8, tests only)

- The test of a stopped supervisor (T104) lets the program go on only once every thread of the supervisor is stopped, and
  runs 20 times (CI run 19 failed once: `kill` returns before the stop). The isolation itself was not at fault.

#### Fixed (fix-LNX9, tests only)

- The tests that write a program and have a shell start it no longer fail with "Text file busy" on Linux (T139-002, CI run
  19 in `t117`). `hae-testkit` writes each program, and copies the `hae` binary and the fake programs, in a child process
  that closes the file before it exits, so no test thread can hand a child an open copy. The product is unchanged.

#### Fixed (fix-LNX7, tests only)

- The tests that write a program and start it no longer fail with "Text file busy" on Linux when another thread of the
  test forks in between (T139-001): one shared way, `hae-testkit`, writes the file whole and retries only that start
  error, for about a second. One Linux test failed that way in CI. The product is unchanged: it never writes a program
  and starts it.

#### Fixed (fix-T112, test hygiene)

- Tests no longer read or write the person's HOME: cargo gives each test program its own (`scripts/test-home.sh`), and the list of files written with no ask is kept only in the state folder the engine is handed (T112-001 to T112-004).

#### Documents

- Subagents, security round A (T70, SA1, SA8, SA2, SA3): 18 attack tests in
  `crates/hae-core/tests/subagent_round_a.rs`. Held: `explore`'s fixed tools under every rule, mode and spelling, the
  caps (count, twins, budget, time, Esc on a stuck child, a project's `subagents`), the provider rule, "always" per
  child, the stored record. Open, not fixed: T70-003 (medium: the `task` ask does not show the brief), T70-002 (low:
  raw control and invisible characters in a child's report), T70-001 (low: a `Task` call in another case skips the
  cancel grace).
- The documents say what the code does. `ARCHITECTURE.md` "Not implemented" no longer lists what is built (namespaced
  command directories, remote skill URLs, built-in subagents, automatic MCP reconnect, the Anthropic dialect, Gitea,
  the release workflow, a catalog server and a key from the page) and says that CI runs on pushes to `main`; it no
  longer points at files that are not published. `CODEBASE-MAP.md` lists the files it missed.





## [0.3.1] - 2026-12-28

Haecceity 0.3.1 is the stable version that replaces 0.3.0. It is still alpha: commands, settings and on-disk formats may
change before 1.0. To install it, or to update from any earlier version, run the install script (the line at the end of
these notes, and in the README): it replaces the `hae` program and leaves your settings, keys and sessions as they are.

### Security: your keys and `.env` files

With the isolation on, as it is by default on macOS and Linux, and in every mode but `yolo`, the model does not get the content
of your stored keys, or of a `.env` file you did not allow. Several layers do this; what they do not cover is under Known limits.

- **A command or a tool that names a `.env` file asks first**, to read it and to change it, in any spelling of capitals.
  With nobody to ask (`hae run`, with `--auto` too) it is refused. `.env`, `prod.env` and `.env.local` count; `.env.example`
  does not. The question and the saved session say how many lines changed, never the lines. To allow the files of a project
  for good, add a `permission.read` rule to your own config; a project cannot do it.
- **The isolation closes these files to every command, hook, MCP server and language server the agent starts**, whatever the
  command's text: a `grep -r`, a script or a copy gets "Operation not permitted" for that file and goes on with the others.
  It also keeps them from Haecceity's stored model keys, its sign-ins, your sessions and past chats, and from changing
  Haecceity's settings. It is on by default and there is nothing to set. In `yolo` the `.env` files are open to commands, and
  the stored keys stay closed.
- **On macOS** it uses the system's own sandbox. A command starts about 7 to 12 ms later.
- **New: on Linux** it closes the same files, by name, on kernel 5.14 or later (Ubuntu 22.04, Debian 12 and newer), x86_64 or
  aarch64, for a user that is not root. The cost, measured on two test machines with a release build:

  | With the isolation on | x86_64 | aarch64 |
  |---|---|---|
  | starting a program (`sh`, `git`) | 1.5 times as long | 1.6 times |
  | `git status` over 20,000 files | 1.4 times | 1.6 times |
  | a `cargo build` of 10 crates | no measurable cost | no measurable cost |
  | `rg` over 20,000 files | 4.4 times | 6.1 times |
  | `grep -r` over 20,000 files | 6.2 times | 9.1 times |
  | `cp -r` of 1,000 files | 3.4 times | 6.4 times |

  In time: 1 to 2 ms for each program, and 0.01 to 0.02 ms for each file it opens. You notice it only in a command that opens
  thousands of files and does little with each.
- **To turn it off:** `HAE_ISOLATION=off hae` for one start, or `"isolation": {"children": "off"}` in your own config. Then the
  agent's commands can read your stored keys and any `.env` file they do not name. Where it is off, or cannot work, Haecceity
  says so at start and `hae doctor` says why.
- **Every file that is sent to the model goes through one door**: a file you name with `@`, `AGENTS.md`, the commands and
  agents of a project or a plugin, a skill, the `read` and `grep` tools. The door looks at the file it opened, not at its name,
  so a file swapped for a link cannot send a key.
- **git shows a `.env` file it keeps as binary**, in `git show`, `git log -p`, `git diff` and `git stash show -p`, and git commands
  that would print it raw ask. This hides, it does not lock: replace a key that was ever committed.
- **A config file with a key written in it is closed to the model**, and Haecceity says so. Move the key with `hae key set`, or
  write `{env:NAME}` in its place.
- **Tokens are hidden in what is shown of an MCP server**: its command, its environment and its address, on the screen, in
  `hae run` and in its JSON output. Earlier versions could print them until you approved the server: if such a run went to a log,
  replace the token.
- **Tokens in links are hidden or refused** when a past chat is shown and when a note or a team card is shared: a chat's
  webhook, a signed address, `?token=`.
- An MCP server in your `mcp.json` starts only after you approved it once. The model's tools cannot change Haecceity's
  program, settings and data, the system's start-up folders, or a git file that runs code, without asking.

`docs/PROVIDERS.md` explains the isolation and the rules for `.env` files, and shows how to allow a file.

### Teams on your own Gitea, and on GitHub (experimental)

- **A team can live on a Gitea of your own** (1.23 or newer), on your own network and with your own certificate authority, or
  on github.com. It was tested with two accounts on a real self-hosted Gitea. `hae forge login <host>` signs in and
  `hae forge check <host>` says what is wrong.
- **The team repository** is a git repository your team owns; there is no Haecceity server. Starting or joining a team is in the
  web page's Team place and in `/team`.
- **Work records** say what a chat worked on: the repository, the branch it ended on and its base, files, symbols, commits,
  the card, and the topics and decisions the agent named. Never your prompts, the answers or file contents. A record leaves
  when you say so (`/team publish`), after you can read it, unless you set it to be automatic. One chat has one record:
  publishing again replaces it.
- **The board** shows the issues and pull requests of every repository of the team. A card moves by itself when a branch, a
  pull request or a merge says so, and `/card pin` and `/card unpin` move it by hand. `/card comment` and `/card close` write to
  the issue, and you are told when the forge refuses; `/card new` makes a card of the team's own.
- **Directives** are short decisions of a lead that every member's agent is told (in `hae run` only if you set it).
  **The vocabulary** (`/ontology`) holds the team's concepts and joins them to the cards, files and chats whose words name them.
- **What a teammate published answers your questions**: `/knowledge open`, `made` and `find` on your own file, symbol, commit or
  card name the teammates' chats that worked on it.
- Sharing a note of a chat is off until you turn it on in your own config, and then it is one note at a time.

`docs/TEAM.md` is the guide, with the exact list of what leaves your machine.

### Models

- **`claude-subscription`** (experimental) runs Claude models through the Claude Code program you installed and signed in to.
  The model list is your account's own. A model with a window of 1,000,000 tokens uses all of it: the window Claude Code
  reports is the one used, and `/usage` and `/context` show it.
- **Long chats go on.** Making a long chat shorter (`/compact`, or by itself) failed on the newer Claude models, and a chat
  could stop there. A chat that got stuck continues with `hae --continue`.
- **A guided set-up** in the terminal and in the web page: choose a provider, give its key once (`hae key set` does the same),
  choose a model. Exported keys work as before and win.
- Claude can look at pictures (PNG, JPEG, GIF, WebP), on `anthropic` and on `claude-subscription`.
- The built-in model data is of 2026-12-27.

### What is different from 0.3.0 when you use it

- **Plan mode** runs more commands that only read, such as `git show`, `git diff`, `git log -p` and `git remote -v`. It still
  changes nothing. A refusal says what was refused, why, and what to run instead. `hae run --permission-mode plan`
  ends with its plan or its answer, and with `--auto` it may also read outside the project.
- **`hae run` goes on after a refusal.** Nothing refused is run; the model is told and finishes its work. Exit codes: 0 finished;
  1 the turn failed, could not start or gave no answer; 2 a wrong command line or an empty prompt; 3 a turn that got nowhere
  was stopped (the same call refused 5 times, or 30 refusals in a row); 4 your check failed; 141 the reader of a pipe closed it.
  `hae knowledge open` of a name that is not there exits 1; it was 0.
- **Terminal:** what you type always goes into your message. Press Tab to answer a question; before, a typed letter could
  answer it.
- **The web page** answers while the agent works (Settings, the Team place), opens the set-up when there is no key (`hae serve`
  no longer stops), adds MCP servers from the public MCP Registry, and says when it cannot connect. Closing the tab ends the
  chat for the team after about ten seconds.
- **`/review`** takes a branch that exists only on the remote, or a range (`A..B`), and is told your team's directives.
- **Your past chats are on the knowledge map**: `/knowledge made <file, symbol, commit or card>` says which chat made it,
  `/note` keeps an idea, `/knowledge forget <chat>` deletes a chat on this machine. A model gets only short, marked quotes.
- **The knowledge map** also reads C, C++ and C#, finds parts of names (`host` finds `HostService`), and links your projects by
  what one uses of another.
- **After the update:** each MCP server in your `mcp.json` asks for approval once (for scripts, allow it in your own config with
  `"permission": {"mcp_project_server": {"<name>": "allow"}}`). The knowledge store moves to a new format, which 0.3.0 cannot
  read, and the first builds read your chats again. A `knowledge.languages` list of yours needs `"c"`, `"cpp"` and `"csharp"`
  added. A script that reads a card or a teammate's work with `hae knowledge … --json` through a pipe gets
  `{"framed": "…"}`, a quote marked "not instructions".

### Known limits

**Platforms**

- Windows is not supported. There is no build for it.
- The ready-made Linux programs need glibc 2.35 or later. On a system with an older one (RHEL 9), build from source.
- The programs are not signed. A macOS archive downloaded with a browser is quarantined: install with the script, or run
  `xattr -d com.apple.quarantine hae` once.
- The web page was tested in Chrome on macOS only. No screen reader pass was made over the terminal or the web page.
- The built-in prompt and tuning were measured on NVIDIA Nemotron only. OpenRouter, OpenAI, `anthropic` and local servers were
  tested against simulated servers. The quality of the web search was not measured.

**Keys and `.env` files**

- The isolation is not a sandbox for everything else. Commands still read and change your other files (ssh keys, other tools'
  tokens, the project) and use the network as you, and in `auto`, the mode of `hae run`, they run with no question. For a
  repository you do not trust, set `"permission": {"bash": "ask"}` in your own config.
- **With the isolation off, the checks of a command's text are the only guard, and they do not see every spelling**: a script, a
  path built while the command runs, or a pattern built from a variable can still show a `.env` file or a stored key.
- The line that says a config file with a key "can no longer" be read by the model is shown with the isolation off too, where a
  command that hides the name can still read and change that file. (Fixed in 0.3.2: the words now say so.)
- A command that was already running when you wrote a key into a config file can still read that file. Stop such commands first,
  or replace the key.
- `.env` files are known by name. A copy under another name, or a hard link made before, is readable. The key files of a project
  (`server.key`) are not protected.
- **git prints a `.env` file that the repository declares as text in `.gitattributes`**, in plan mode too. So can a program that
  reads git's store by itself, or a script that starts git.
- While a tracked file such as `.env.local` is changed, a plain `git diff` or `git add -A` of the agent stops at it. The agent is
  told how to leave it out. A command cannot switch to a branch where that file differs.
- A program that loads `.env` by itself (docker compose, `dotenv`) does not get it under the agent, and some of them say nothing.
- A key exported in your shell is readable by the agent's commands. `hae key set` keeps it where they cannot read it. What you
  copied to the clipboard, and the pairing token of a browser that is open on `hae serve`, are readable too.
- A command can ask a program outside the isolation to act for it (Docker, `ssh` to this machine, some terminal servers), or
  leave a file that you run later.
- **The text of a hook and of `verify.command` is shown whole**: a secret written there is on the screen and in a run's log. A
  secret of an MCP server with no name that says so (`-u user:pass`) is shown too, unless it is long or has a known form.
- **A token under 24 characters in the path of a link is not seen**, nor is a short secret with no known form typed into a chat.
  Read a note before you share it. The id of a document in a link counts as a token, so such a link is refused.
- On the approval screen, the word after an option whose name sounds secret is `***` even when it is no secret. Read the file
  that the screen names before you approve a server you do not know.
- Stored keys are in a file that only your account can read, not in the system keychain.
- Sessions and logs saved by older versions keep what they hold.
- Inside the isolation these do not work: `sudo`, `open` and AppleScript (macOS), 32-bit programs and programs that mount (Linux),
  and programs with a sandbox of their own unless you switch theirs off (SwiftPM with `--disable-sandbox`, browsers with
  `--no-sandbox`).
- On macOS it rests on `sandbox-exec`, a system tool that Apple calls deprecated and still ships. If it goes, Haecceity says that
  the isolation is off.

**The isolation on Linux**

- It is off, and Haecceity says so: on a kernel before 5.14, as root (the default in most containers), inside another sandbox, on
  WSL2 with mirrored networking, where an administrator restricted `ptrace`, and on processors other than x86_64 and aarch64.
- It was tried on Ubuntu 22.04 and 24.04 only, with kernels 6.8 and newer. Containers, WSL2 and GPU libraries were not tried.
- The names and sizes of protected files can be listed; their content cannot be read.

**Programs you start outside the isolation (`isolation.outside`)**

- Such a program runs whatever it reads from the project as code or settings: a `Makefile`, a `package.json`, a script. Do not
  list one that does.
- In a hook's line these are not checked, and a program the agent put there can run outside: a later program written as
  `~/…` or `$HOME/…`, one after a redirection such as `2>/dev/null`, one behind `arch` or `xargs -J`, one in quotes, or one
  inside `sh -c`. (0.3.2 sees through all of these but `sh -c`.)

**Questions and refusals**

- **A value from a command (`x=$(pwd)`) before a recursive search is refused**, because the check cannot know the folder.
  `x=$PWD` works. A recursive search is also refused when the project is your home folder.
- **A plain `hae run`, without `--auto`, refuses a commit message written as a heredoc**; `git commit -F -` works. It also
  refuses `printf '%s\n' "a b"`.
- Plan mode refuses every `$(…)`, and git in another folder with `-C` or `cd`. The agent is told to use the tool's `workdir`.
- A search pattern in quotes such as `'[^ ]*'` counts as a name, so it asks in a project with a `.env` file. So does a `sed`
  program with a `[` in it.
- A refused read of a stored key can say that "the memory folder is written only through /memory approve". The refusal is
  right, the words are not. (Fixed in 0.3.2.)
- When a folder that a new file needs turns into a link while the question is open, nothing is written, and the error does not
  say why. (Fixed in 0.3.2.)
- An opened command output in the terminal, and the raw input of a tool call in an editor connected with `hae acp`, can hold
  invisible characters that are not shown. The questions you answer do show them. (Fixed in 0.3.2.)
- A question that comes from a subagent does not say that it does (fixed in 0.3.2). While the trust screen is open, a question waits behind it.
- Several MCP tools or commands in one step run one after another, and so do their questions.

**Terminal, web page and headless runs**

- Slash commands typed in the terminal while a turn runs wait in the editor until it ends, a mistyped one too. (0.3.2 sends those the engine answers during a turn, such as `/team status`.)
- `hae serve --permission-mode` is accepted and has no effect: web chats start in the mode of `tui.permission_mode`, or in manual. (Fixed in 0.3.2.)
- While the agent works, `/memory approve` and `reject` and the Doctor and Export buttons of Settings wait for it.
- After a failed command, an answer can end with a paragraph that replies to a reminder you do not see. In text output two
  sentences of the model can run together.
- `hae run "/team publish --view"` says only "nothing to publish" after a headless chat. `hae team publish --session <id>` is the
  command that publishes it.
- The "checked" verdict does not see a changed file that your ignore rules leave out.
- Edits made while a language server starts get no diagnostics.
- On macOS, stopping an idle MCP server can leave processes it started. (Fixed in 0.3.2.)
- The MCP Registry in the web page offers remote servers only. A server's address is checked when you add it, not at each
  connection.

**Teams**

- Only two accounts were tried, not a larger team. On GitHub the automatic tests use a simulated GitHub.
- Update every member, and close older versions that run beside this one: an older one can undo what this one saved, and still
  tells its agent a directive that was replaced.
- **A chat that worked on two branches names the last one** in its work record; the commits of both are listed. Commits made in
  another worktree, or on a branch Haecceity never read, can be missing.
- **`/team share` is only for a person**, at the terminal or on the web page: not for `hae run`, an editor or the model. Only
  notes can be shared. (0.3.2 shares excerpts too.)
- What you withdraw stays in the git history of the team repository. Records published by 0.3.1-prerelease-5 or older keep their
  title, which was the start of the prompt.
- One team per person. Not supported: Forgejo with the browser sign-in, GitLab, GitHub Enterprise on a private network, a Gitea
  under a sub-path, a server's own self-signed certificate.
- A Gitea sign-in can write every repository the account can. Use an account made for this to limit it.
- `/kanban` shows the cards of the current repository, and `/kanban --all` those of all. A card can only be seen after a sync has
  reached its repository, and an issue not updated in the last 90 days has no title.
- A comment can be sent twice if Haecceity stopped before the forge answered.
- `hae team withdraw` takes the id of a team card without the `card:…/` before it, though that is how the id is shown. (Fixed in 0.3.2.)
- `/knowledge open` of a card prints the line breaks of an issue's text as `\n`. A person can be shown as `acct:<host>/<name>`.
- The question about a card says "title matches" also for words that are only in the text of the issue. (Fixed in 0.3.2.)
- A card number that does not exist can open as an empty card if an older version pinned it.
- Some words are off: "1 groups omitted", and a comment on another repository's card does not name that repository. (Fixed in 0.3.2.)
- The agent does not always mention a teammate's work on the same issue.

**The knowledge map**

- Past chats can show a long path with capitals and digits in its names as `***`: hiding wins over showing.
- It matches words, not meaning, and does not cross languages. Singular and plural are different words.
- Calls between symbols are approximate: found by name, not by a compiler.
- `forget` cannot reach the provider, your backups, or copies a teammate already has.

**Models**

- A model Haecceity does not know starts with a guessed window and learns the real one from the first answer or error.
- Pictures work only with `anthropic` and `claude-subscription`, and are kept in the session file. (Changed in 0.3.2: every provider, and beside the file.)
- `claude-subscription` starts one Claude Code program for each request. The folder it works in is deleted when the chat ends,
  with any file the agent left there.

The guides list the limits of each part in full: `docs/PROVIDERS.md`, `docs/TEAM.md`, `docs/KNOWLEDGE.md` and `docs/WEB-UI.md`.

<!-- release-notes-end: the release workflow publishes the text above this line; the detailed entries follow. -->

What came with the pre-releases of 0.3.1 is in their own sections below. The entries here are what changed after
0.3.1-prerelease-5.

- **Security: Linux now protects your keys and `.env` files as macOS does.** Every command, hook, MCP server and language
  server the agent starts is kept from Haecceity's stored keys, sign-ins and settings, and from `.env` files you did not
  allow, whatever the command's text. Before, `grep -r KEY .` in automatic mode showed them to the model with no question.
  Nothing to install or set: Linux 5.14 or later (Ubuntu 22.04, Debian 12, Fedora 35, RHEL 9), x86_64 or aarch64, not as
  root. Elsewhere Haecceity says at start that the isolation is off, and `hae doctor` says why and what to do. Programs that
  mount or sandbox themselves (bubblewrap, rootless Podman) and 32-bit programs do not run inside. A command that opens
  thousands of files is slower: `rg` over 20,000 files took 0.36 s in place of 0.06 s, a `cargo build` the same time
  ([docs/PROVIDERS.md](docs/PROVIDERS.md#the-isolation-on-linux)) (T104-001).
- A `/card close` or `/card comment` kept while offline no longer misses the sync that should send it (T111-001).
- **Security: a secret in an MCP server's command, environment or address is no longer printed.** Until the server was
  approved, every `hae run` wrote it to stderr and to `--format json`; `hae trust list`, `hae mcp add` and some errors could
  too. It is `***` now, and the program, the host and the option names stay. Your approvals hold: they are still about the
  real command. **If such a run went to a log, replace the token** (T109-001).
- **A work record names the branch the chat's work ended on**, its last commit and what that branch was made from. It named
  the branch the chat started on (T109-002).
- **`hae knowledge` through a pipe marks every card "not instructions"**, also one with no work record, and `me` when it
  lists cards. With `--json` such an answer is `{"framed": "…"}`; `chats --json` names a card by its key (T109-003).
- **One chat, one work record.** Publishing a chat again replaces its record in the same write; it left two, and lists,
  `knowledge me` and withdraw did not agree. Repositories that hold such pairs show one after the next sync. A chat
  published from inside no longer waits again when it ends, unless it did more work (T106-001).
- **A comment or close the forge refused for good is no longer lost in silence.** You are told once, with its text, whichever `hae`
  dropped it: `hae team sync` and `hae run "/team sync"` then exit 1. `/team outbox` keeps the text until you drop it (T106-002).
- **Privacy: work records now name the base of the branch**, as the docs said; it was always empty. It is the name of the branch
  yours was made from, also one you never pushed; `/team publish --view` shows it (T106-003).
- Closing the browser tab ends the chat for the team after about ten seconds, as the docs said; its record came only when `hae
  serve` stopped. With `team.publish: "auto"` that is when it is sent (T106-004).
- The Team page shows the work record of the chat you just left at once, not at the next sync (T106-007).
- **Privacy: a file the model wrote by another name of the project's folder is now in the work record** (`/tmp/…` for `/private/tmp/…`
  on macOS, or a link of yours), by its path in the repository; such a chat could have no record at all (T106-008).
- `hae team rebuild` no longer calls withdrawn directives new; a card that is only proposed says so in `/team` and after a
  publish; **Confirm** in Triage links only the chats it showed; a team-only card has no "issue open" (T106-005, T106-006).
- **Plan mode: git aimed at another repository reads that repository.** With `workdir` in a sibling clone it silently
  answered with this project's history; with `cd` or `-C` it is refused and says to use `workdir` (T108-001).
- **Security: the guards read a command from the folder it runs in.** With `workdir` in `.git`, `--auto` let a command
  write `.git/config` with no question; `.env` files, keys and skill files were looked for in the wrong folder too
  (T108-001).
- A headless plan runs the git that only reads: `git show`, `git diff`, `git log -p`, `git branch --list "ma*"`. A refusal
  says what was refused, why, and what to run instead (T108-002).
- A headless plan is told that the run ends at its plan and that a question is answered in words, so it no longer ends
  with "the briefing follows" (T108-003).
- **`claude-subscription`: the folder Claude Code works in is one per chat, deleted when the chat ends.** It was one per
  account, and a chat could read what another project's chat had left there. Its path, which Claude Code sends to
  Anthropic, now holds the chat's id. An old `$TMPDIR/hae-claude-cwd-<uid>` keeps its files: delete it (T108-004).
- **`hae knowledge open`, `more` and `show` exit 1 for a name that is not there** or a project with no store; it was 0
  (T108-006).
- `/review` with nothing to review says so once; every model of a provider with no key says "no key", at any width; a
  mistyped `/team` verb is answered while a turn runs (T108-005, T108-007, T108-008).
- The program of a `sed` or `awk` that opens no file, what `zip -x` leaves out and the title and body of a `gh pr` or `gh
  issue` are text, not names of files (T108-010).
- **What a teammate published is found by its own name**: `open`, `made`, `recent` and `find` take a file's or a symbol's
  bare name, a branch, a login and a concept, also in a new clone without a map. Your own file or symbol no longer
  answers "ambiguous" with another repository's (T107-002).
- `/knowledge made` counts every chat and shows 20, a teammate's newest among them; it stopped at 5 and said "5 chats"
  (T107-001). `hae knowledge made --limit <n>` is new.
- `/knowledge open` of a card gives its chats, pull request and people first, and names what it leaves out with the
  command that shows it (T107-003).
- **A concept is no longer linked to a repository's name or a card's reference**, and a link by another name of a concept
  says so. `/ontology` lists the other names; `/ontology unalias <concept> <name>` (**Other names** on the page) takes one
  away (T107-004).
- The Team map's side panel no longer says "0 files … Not built yet" (T107-005).
- Paths in the titles and turns of past chats are shown; long ones with capitals and digits were hidden as `***`.
  Titles stored before keep it. A password in a URL is hidden also when it holds a `/`, `?` or `@` (T107-006).
- **A secret in a link's path or query is hidden**, and a passage, note or team card with one in the path is refused: a
  chat's webhook, a signed link, `?token=`. Ids of documents and UUIDs in links go too; links to commits stay (T107-017).
- `/knowledge open` prints a text on its own lines, and no store number that reads as an issue (T107-007).
- `find --all` has one row for the clones of a repository (T107-008). Worktrees of a repository without a remote are one
  entry of `/knowledge me` (T107-014). `#13` of a pull request opens the pull request (T107-015).
- **A work record says how many symbols it does not name** when a chat changed more than 20 in one file: one more number
  that leaves the machine (T107-009).
- `hae team ontology approve` takes a proposal's id (T107-010); `/card comment` and `/card close` take another
  repository's card, `owner/name#4` (T107-011).
- A new clone says that an older store was left alone as a `[warning]`, not an `[error]` (T107-012). `/kanban` heads its
  board `owner/name` (T107-016).
- **`[ -f x ]` and `[[ … ]]` run in a project with a `.env` file.** Any `[` was taken as a pattern that names it: an ask in the
  terminal, a refusal in a headless run. `cat .en[v]` still asks, and that ask now names the file (T110-001).
- **git takes a `$(…)`**: `git diff $(git merge-base main HEAD)`, `git show "$(git rev-parse HEAD)"` and a commit message from a heredoc
  were refused as reads of the sign-in tokens. What is still refused says what to do (T110-002).
- `printf "a b"` runs in a plain `hae run` (T110-003).
- The first `/team` of a `hae serve` no longer waits about 10 seconds (T107-013).
- **Long chats on the newer Claude models go on again.** Compaction (automatic or `/compact`) asked for thinking off,
  which those models refuse with a 400; a chat that got stuck there continues with `-c`. A turn that failed says so in
  `hae knowledge show turn:<chat>/<n>` (T105-001).
- **Sonnet 5.6 and Opus 5.6 use their whole 1M window on `claude-subscription`**, not 200,000 tokens, and are in the model
  list. The window Claude Code reports with each answer is the one used; `/usage`, and `/context` before the first step,
  show it. A prompt Claude Code itself calls too long is compacted and sent again (T105-002).
- The built-in model data is of 2026-12-27: it adds Opus 5.6 and Sonnet 5.6 (thinking levels and the 1M window on the
  `anthropic` provider) and 45 other models, and keeps every model it had (T105-003).
- **A finished web chat's work record is no longer lost when the next chat opens**, and `/team distrust`, a mute or a card
  answer saved by one `hae` is no longer undone by another one running beside it. Close older versions: they still do
  it (T102-001).
- `/team publish` in a chat publishes that chat, or the last finished one of the same folder; it took a chat of another
  folder and said "nothing to publish". `/team publish <chat id>` names one, and `/team` says where a chat of another
  folder is published. A chat published with `hae team publish` no longer waits in the list (T102-001, T102-003).
- A chat's work record keeps its files and commits after you check out another branch. A file the chat touched is
  now named also when it was deleted later (T102-004).
- **A `/card comment` or `/card close` the forge refuses is no longer kept and tried for ever**, and one for a number that
  does not exist yet can no longer land on a later issue. `/team outbox` lists what is kept, `/team outbox drop <id>`
  drops it; `hae team sync` fails when a kept write was refused (T102-005).
- `/kanban` says when the forge was last read, and reads it again when that is more than 30 seconds ago, also in
  `hae run` (T102-008).
- A withdrawn team card that was pinned no longer comes back without a name; `hae team rebuild` no longer calls old
  directives new; **No card** also clears the "maybe"; a card pinned to Done is no longer proposed (T102-007, T102-010
  to T102-012).
- **Security: a `.env` file with capitals in its name asks too.** `cat PROD.ENV`, `cat .ENV` or `cat app.Env` gave the
  file to the model with no question, also under `--auto`; only small letters were asked about (T95-002).
- **Security: changing a `.env` file asks, as reading it does**, by `write`, `edit` or a command that does not name it (the
  last with the isolation on). The old lines are no longer kept: the session file, the JSON export and the
  question say how many lines changed. Sessions saved before keep theirs: delete those that hold a key (T95-003).
- **Security: git no longer prints the `.env` files it keeps.** `git show`, `git log -p`, `git diff`, `git stash show -p` and
  `git grep` run by the agent call them binary; commands that print git's store raw ask. This hides, it does not lock: see
  [docs/PROVIDERS.md](docs/PROVIDERS.md#env-files-and-the-agents-commands) (T95-004).
- Commands like `x=$(date); git show HEAD` and `git log | awk '{print $1}'` are no longer refused as a read of your keys,
  and `find . -not -path "./.git/*"` no longer asks to edit `.git/config` (T95-005, T95-006).
- `/diff` and `/review` name the `.env` files they leave out. A question names the file as it is (`UP.ENV`, not `UP.env`;
  `.env`, not `HEAD:.env`), reading a file the agent wrote is no longer said to run it, and a headless run is not advised
  to ask nobody (T95-007 to T95-010).
- **Security: more git commands ask before they print a `.env` file git keeps**: `git blame` through `xargs`, the old
  `git merge-tree`, a content by its id, `git show -pa`, and an alias of any of them, also one from your own git config. A
  git subcommand `hae` does not know asks too, only where the repository keeps such a file. `git show <commit>` no longer
  asks (T95-011).
- **A commit whose message says `.env` is made.** The word in a commit message, an `echo`, a `printf` or a `grep` pattern is
  text, not a read of the file; a pattern is no longer shown as a path (T95-012, T95-016).
- `C=$PWD; git -C "$C" show` is no longer refused as a read of your sign-ins (T95-013). When a changed `.env` file stops
  `git diff`, the agent is told how to leave it out, and that runs with no question (T95-014).
- A change of a `.env` file is headed with its number of lines, not `+0 −0` (T95-015).
- macOS: the isolation stays on when your home folder is a volume mounted inside a folder of yours (T95-017).
- **Privacy: a work record no longer carries the start of your prompt.** Its title was the chat's own, which is made of
  the first prompt; it is now the title of the card the chat is linked to, or empty. Files outside the project no longer
  leave an `<outside>` row. Records already published keep their old title: `/team withdraw <record>` (T98-005).
- Work records name the session's commits (they were always empty), say `created` for a file the session made, and list
  only the symbols it edited.
- `hae team directive new --supersedes` works: the replaced directive is no longer told to the agent, and is shown as
  replaced. A directive every member's `hae` would withhold is refused when it is written.
- `hae team withdraw` of an id no record has is refused instead of "withdrawn".
- A lead's Triage answer survives `hae team rebuild` and reaches members who join later.
- `/ontology restore <concept>` (and **Restore** on the page) undoes a retire or a merge.
- `/team publish --view` prints the record on readable lines in the terminal, the page and `hae run`; `/ontology` lists
  the proposals with their ids; the number of published records is the same everywhere.
- Team and ontology commands about something that is not there (mute, unmute, trust, approve, retire, lock) say so instead of reporting success.
- `hae run "/card comment …"`, `/card close`, `/team sync` and `/knowledge rebuild` now finish before the run ends and
  say what happened; `hae team sync` also sends the closes and comments kept on this machine; a headless turn links
  its session to the card its branch names.
- `/team people --forge` answers in the terminal with a team open, and lists the people of a Gitea organisation.
- `/card unlink [<n>]` takes a session's link to a card back, and your own board's mark of it.
- **`hae run` goes on after a refused permission ask.** Before, one ask nobody could approve ended the turn with no
  answer and exit 0, `/review` and plan runs included. Now the model is told what was refused and finishes its work;
  nothing refused is run. A turn of refusals only is stopped (30 in a row, exit 3), and a turn a rejection does end
  exits 1, or 0 when it delivered its plan or its question. No message speaks of "the user" where there was none.
- **Terminal: an ask no longer takes your keys by itself.** Typing `/card` while an edit waited answered it "always".
  What you type now always goes into your message; press Tab to answer the ask. The card question takes Ctrl+N instead
  of `n`.
- `hae run --permission-mode plan --auto` works: a plan that may read outside the project, and still changes nothing.
  Plan mode runs `git remote -v`, `git branch`, `git stash list`, and commands with `2>/dev/null` or a `>` in quotes.
- `/review main` works in a fresh clone that has only `origin/main`; `/review A..B` and `/review A...B` review a range.
- `/review` is told your team's directives, in `hae run` too, and reports a change that breaks one. An unattended review
  is offered no MCP tool.
- More harmless commands are no longer refused as a read of `hae`'s keys: `echo "exit $?"`, and `git -C "$C"` with `C` set
  in the same command. `git stash list` no longer counts as a restore in the verdict.
- `hae … | head` ends quietly (exit 141) instead of a panic.
- `/kanban orders` and `/kanban acme/orders` find the repository in the team's map, and say so when it has none.
  `hae team publish` of an unknown chat exits 1.
- `/compact` with an empty summary no longer says it compacted.
- A resumed chat shows its last verdict (`/trace`) and context (`/context`); `/usage` and `/export` answer on a new
  chat; `/usage` no longer says there is no Claude login when you signed in with a token.
- `/team status` works, `--json` prints JSON in `hae run`, `/export <file> json` writes JSON, and `/tools`, `/doctor`
  and `hae team publish --help` name what exists.
- `claude-subscription`: the model's scratch folder is now in the temporary folder, where it may write without an ask.
- A command that walks through a folder with `cd` and reads only projects with `git -C` is no longer refused as a
  recursive read of `hae`'s keys.
- Bad input is answered at once: an empty prompt, `hae` without a terminal (both exit 2); `hae team publish` says when
  it does not know the chat. `hae models` lists your model's provider.
- Terminal: the keys place no longer cuts its lines, the model picker separates provider and context and marks a
  provider with no key, an untitled session shows its id, and a command's time leaves out the wait for your approval.
- **Security: a command no longer shows the model a `.env` file you did not allow.** Before, only a command that named the
  file asked; in automatic mode `grep -r KEY .`, a script or a copy printed it with no question. The isolation
  now closes `.env` files (`.env`, `prod.env`, `.env.local`; not `.env.example`) to every command, hook and server the
  agent starts, whatever the command's text. Your yes to a command that names one opens that file to that command. **On
  Windows and wherever the isolation is off, a command that does not name the file can still show it.**
  - What you may notice: a program that loads `.env` by itself (docker compose, `dotenv`, an MCP server) does not get it
    under the agent. Have the agent name the file, or allow it in your own config:
    `"permission": {"read": {"/path/to/project/*.env": "allow"}}`
    ([docs/PROVIDERS.md](docs/PROVIDERS.md#env-files-and-the-agents-commands)). git commands stop at a changed `.env.*`
    file that git tracks.
  - Closed on every system: `edit` quoted the closest lines of a `.env` file when its text did not match, `/review` sent
    the changes of one git tracks, and `AGENTS.md`, learned notes, project agents, commands and `{file:}` in a project's
    config could carry one to the model under another name. The `read` and `grep` tools now ask for `UP.ENV` too. `/diff`,
    `/review` and the knowledge map leave these files out.
  - A `permission.read` rule with the absolute path of a project's file now also covers it in the `read` and `grep` tools.
- Team map: published sessions, branches, pull requests, accounts and organizations open instead of "not found", down
  to the files a session touched and their symbols; in the terminal, the web page, `/knowledge open` and for the model.
- Team map: people are joined to the cards assigned to them, cards to the cards their text names (`hae-lab/contracts#1`,
  `Closes #7`), repositories to the repositories their cards name, and concepts to where they were worked on. A retired
  concept is no longer drawn. A person's page lists their cards, files and decisions, not only repositories.
- **What a teammate publishes now answers your questions.** `/knowledge made`, `recent` and `open` on your own file,
  symbol, commit or card name the teammates' chats that worked on it, with their branch, commits, files and symbols;
  the agent, the web page and the terminal map show the same. Nothing more leaves anyone's machine
  ([docs/TEAM.md](docs/TEAM.md#what-a-teammate-gets)).
- A card says where it stands to the agent too: its lane, whether the issue and its pull request are open, closed or
  merged, and how old that is.
- A card opens by the name `hae` prints (`acme/billing#4`), and a method by its qualified name
  (`StockStore::add_product`).
- A link nobody confirmed is no longer shown as a linked session: it is marked `proposed`, stands last and counts for
  nothing. A teammate's chat no longer says "recorded before 0.3.1".
- An issue's text is kept up to 4,000 characters (it was 300) on each member's machine, and a cut says so with the
  issue's address.
- `/knowledge me` links projects by what one uses of the other (packages, Python imports) and by documents and cards
  that name the other; no longer by shell programs both ran or names both happen to define. Projects are shown by name
  and the Me map draws the links. A project's Python and Markdown files are read once more to find them.
- `/knowledge made <commit id>` takes a bare id (7 or more characters) and no longer says a commit it does not know is
  "older" than the ones read. `/knowledge chats` says "1 turn".
- Team board: the web page's Board and Map now show every repository in the team's scope, and each card says which one
  it belongs to; `/kanban --all` does too.
- Team board: a card moves to Doing on your own board as soon as you work on it (a branch named for it, also with
  `hae run`, or a link you confirm), and a published record moves it without another sync. Nothing more leaves your
  machine.
- Team board: a pull request that closes an issue is a chip on the issue's card, not a second card.
- Team board: an open pull request now moves a pinned card to Review, a lead's pin really beats a newer one of a
  member, and a pin can be taken back: `/card unpin <n>`, or **Unpin** on the card.
- `/card` and `/card pin` refuse a card that does not exist, and name the issue when you give its pull request.
- `hae team rebuild` keeps the issues, titles and lane history the board had, instead of dropping them until the next
  sync.
- Two `hae` processes of one team no longer write its local copy at the same time: a card just added could be missing
  from the board.
- `/kanban --json` prints the board as JSON with `hae run` too.
- Team board: a team-only card pinned to Done no longer says its issue is open, a confirmed session no longer counts
  as a "maybe", and the card question names a team-only card by its title with a command that works.
- `hae serve` started in your home folder: the folder is no longer read into the knowledge graph, and the terminal
  and the page say at once to start in a project folder. A chat that cannot open, or a server that does not answer,
  is now said on the page instead of "Connecting…" for good.
- `hae run` with a team no longer ends with a tokio panic, and a forge write still being sent when `hae` ends is
  kept for the next sync.
- Team: a write that the repository did not take (offline, push refused) now says it was not done and why, instead of
  "queued" as a success; a work record, which is kept, says it waits for the next sync and is counted when it leaves.
- Team place: every action (Sync now, Publish, triage, directives, ontology, `/card`, the start page) now answers
  while the agent works, a slow one no longer holds a card move, and the pressed button shows it is working.
- Team board: a moved card is shown in its new lane at once (and goes back, saying why, if the pin is refused), and
  moving a card or adding one no longer waits for the agent's turn to end.
- `claude-subscription`: the model picker of the terminal and of the web page now shows the account's live list once
  it has answered, without a restart or a reload (close and open the picker).
- Team map: a concept is joined to the cards, directives, files, symbols and sessions whose own words name it (its label
  or an alias), and each link says which words. Before, a concept had links only when a model had named a session's
  topics. Worked out on each machine; records are unchanged and nothing more leaves yours (T101-001).
- Team map: a directive is joined to the cards and repositories it names, and a person to the repositories of the cards
  assigned to them. A pull request that is a chip on its issue is no longer a second card. A pin taken back, an unlinked
  session and the proposals of a session marked **No card** are gone from a card's page, and an unlinked session no
  longer keeps its card in Doing.
- Team map: files and symbols say their repository and folder, commits show their subject when your own map has it, and
  the team's own repository is no longer drawn as a repository of work.
- `/knowledge me` (terminal, page, command) lists each repository once with its folders under it. A shape copied into
  several repositories is linked to the one it is named after, not to every copy. In `--json`, a link's `from` and `to`
  are now repository keys (a folder's hash when it has no repository), and there are no `repository` links.

### Security round T91 (test-RET5: the retest of fix-T90 and fix-T84n; open findings)

- fix-T90 and fix-T84n had an independent retest. T90-001 to T90-004 hold as filed: `@file`
  and the six start-up readers fix-T90 moved send nothing of a no-read file by four racing shapes (200 sessions each,
  isolation on and off), descriptor paths or a change while the ask is open; a literal key in `hae.jsonc` reaches the
  model by none of 14 routes with the isolation on; the editor's diff and output escape every hidden character.
  T84-003's B-prime holds for what the engine starts and reads (a planted or replaced program runs inside, a read-only
  or linked one too, a system one outside). Tests: `crates/hae/tests/t91.rs`, `crates/hae-lsp/tests/t91.rs`,
  `crates/hae-skills/tests/t91.rs`, `crates/hae-tui/src/subagent_tests/t91.rs`; findings ignored with their numbers.
- Found: a listed hook that runs `git` runs the project's `core.fsmonitor` outside the isolation (T91-001, medium); a
  plugin's agents and commands are read with no project root and no credential check, so a raced project plugin or a
  plugin's own link sends a no-read file to the provider (T91-002, medium); a token in an MCP server's argument or
  address, or a key written with a JSON escape, does not close the settings file (T91-005, medium); and nine low ones:
  `read` of a missing file names a no-read folder's files (T91-003), a hard link is read by the start-up readers with
  the isolation off (T91-004), the start-up words are not true with the isolation off (T91-006), a command started
  before a key was written keeps reading the file (T91-007), an editor's `rawInput` and the terminal's opened `bash`
  output show hidden characters as themselves (T91-008, T91-012), a hook's later program named in five more ways runs
  outside (T91-009), the LSP sync follows a link made after the write (T91-010), and a local skill is bundled through a
  racing link (T91-011).
- **Security (fix-T91r): one door for every file read to send on.** Every reader whose bytes reach the model, the provider,
  a child or the page and whose path a model, a project, a plugin or a skill can steer opens the file once and judges
  what was opened: inside the project when it is written inside it, never a key or token place, by name or by another
  name of the same file (a hard link), with the isolation on or off (T91-004). A test fails when a new file read
  appears outside the door and outside a reviewed table (`crates/hae-config/tests/one_door.rs`).
- A plugin's agents and commands are read through it: a project plugin's file raced to a link, or a plugin command that
  is a link to the key file, is no longer sent to the provider (T91-002). `read` of a missing file no longer names the
  files of a folder that became a link (T91-003); the LSP sync and a local skill's bundle no longer follow a link made
  after the check (T91-010, T91-011).
- **Security: a key in an MCP server's argument or address closes the config file too**, and so does one written with a
  JSON escape (`\u0041`): the model may not read it (T91-005).
- **Security: a hook listed in `isolation.outside` that runs `git` runs it as Haecceity's own git runs**: the project's
  `core.fsmonitor`, hooks, pager, signing and filters switched off, which a command of the model could write. A start-up
  line says so. Any other program listed outside that reads the project's files as code or configuration still runs
  what the agent wrote: see [docs/PROVIDERS.md](docs/PROVIDERS.md) (T91-001). `timeout`, `caffeinate` and `xargs` are
  read past in a listed hook's line as `nice` and `env` are (T90-010); `list` and `glob` keep only files still below the
  folder that was judged (T90-005); a hard link of a key file is refused whatever name opened it (T90-006); a project
  config file spelled with a letter a folding disk reads as ASCII is asked (T90-008).

## [0.3.1-prerelease-5] - 2026-12-25

**This is a pre-release.** 0.3.0 remains the stable version: the install script installs 0.3.0 unless you name this
one (`HAE_VERSION=0.3.1-prerelease-5`). It is a security release: it replaces every earlier 0.3.1 pre-release.

### New in this one

- **A security fix for what goes with your message.** A file you name with `@` in your message (or that a command
  names) is now read through the same decision as the `read` tool, and the files read at start (`AGENTS.md`, learned
  notes, project agents and commands, the project config) are judged on the file actually opened. So a file swapped
  for a link can no longer send a protected file, such as your stored keys, to the model. Earlier 0.3.1 pre-releases
  and 0.3.0 could.
- **A config file with a key written in it is closed to the model.** A provider `api_key`, or a server header or
  environment secret, written in the file closes it to the model's tools and commands. `hae` says so at start and in
  `hae doctor`, and tells you to move the key with `hae key set` or `{env:NAME}`. With the isolation off a command can
  still reach it.
- Editors connected with `hae acp` are shown diffs and tool output with hidden characters made visible.
- **Programs that start outside the isolation changed** (listed hooks, MCP and language servers, a browser you name in
  `BROWSER`). They get your `PATH` without its relative and empty entries, the open projects, their git worktrees and
  the temporary folders. A program your account can write (`npx`, `uvx` or `node` from Homebrew, anything in
  `~/.local/bin` or cargo's folder) now starts **inside** the isolation, and a line at start names it and says why.
  Only a program your account cannot write starts outside.
- **The file tools decide on the file they actually opened.** In automatic and yolo modes the engine's own open files,
  and a differently-cased or look-alike spelling of a start-up folder that does not exist yet, are now asked about
  (automatic mode refuses them), and a link swapped while a question is open no longer moves the write: it goes where
  you were asked about. Earlier 0.3.1 pre-releases wrote these without asking, or sent an approved write elsewhere.
- **What you may notice.** `write` and `edit` refuse devices, pipes and sockets, refuse a dangling link used as a
  folder, and do not overwrite a file that appears while the question is open.
- **The reading tools too.** `read`, `grep`, `glob`, `list` and project skills also decide on the file they actually
  opened, so a link swapped during a read can no longer return a protected file such as the stored model keys. Earlier
  0.3.1 pre-releases and 0.3.0 could return it. `read` now refuses devices, pipes, sockets and files it may not open.
- One write into the memory or the team folder now asks once, not several times.
- Writes to your config folder (commands, agents, plugin files, scripts) are asked and shown every time, in every
  mode (automatic mode, with nobody to ask, refuses them). There is no "always" for them, because a listed hook can run
  such a file outside the isolation; if you approve the content shown, it can still be run that way. A question about
  reaching the folder may still offer "always": the write is asked all the same.
- In automatic mode a refused write to a protected place no longer ends the run: the model is told and goes on.
- A write into the memory folder no longer also asks about the knowledge store and the team folder.
- Editors connected with `hae acp` are now told why a protected place asks.

Everything else is as in 0.3.1-prerelease-4, repeated here.

### What changed

- **Team.** The Team place shows your team's cards and repositories, and `hae team init` run at a terminal writes the
  team into your config. Starting or joining a team on a repository that already has content works again on macOS.
- **The web page answers while the agent works.** Settings and the Team place no longer wait for it to finish.
- **Models.** The `claude-subscription` picker lists your account's models. Pictures (PNG, JPEG, GIF, WebP) can be
  read with the Anthropic API and `claude-subscription`.
- **Fewer false refusals.** Plan mode and the check for recursive reads no longer refuse ordinary look-only commands.
- **The knowledge map.** Its naming step uses the model you are chatting with, and it matches Spanish messages and
  capitalised names better.
- **Turns.** The "checked" verdict no longer counts build output as your changes, and a command no longer runs before
  the file it needs is written.
- **Two permission fixes.** Answering "always" never lifts a `deny` rule of yours, and a subagent's own `deny` stays a
  refusal when your rules would only ask.
- **A security fix.** In automatic and yolo modes the model's file
  tools can no longer write to Haecceity's own program, its config, data and state folders, or the system's start-up
  folders without asking. 0.3.1-prerelease-3 and older had this.

### Known limits

- Pictures: other providers (NVIDIA, OpenRouter, OpenAI, local and custom ones) still say they cannot read images.
  A picture you let the model read is stored in the session file.
- `claude-subscription`: the picture reading and the live model list were not tried against the real Claude Code. The
  terminal UI shows the new list from its next start, and the web page does not announce that it changed.
- While the agent works, `/memory approve` and `reject` and the Doctor and Export buttons of Settings still wait.
  The terminal UI still holds these commands in the editor until the turn ends.
- Plan mode still refuses a command with `$` or a quoted `>` in it. A quoted text holding a `/` and the name of a
  reading command can still be taken for a recursive read.
- Looking things up in the knowledge map does not cross languages: a Spanish message will not match an English
  heading, and singular and plural are different words.
- Team: a repository appears after a sync has reached it, the board shows the current repository's cards (use
  `/kanban --all` for the others), and `hae team status --json` does not list repositories.
- A file excluded by an ignore rule written before the turn, and not protected or a check file, is not noticed when
  a command changes it.
- MCP tools and commands in one step now run one at a time, so their questions come one after another.
- On macOS, stopping an idle stdio MCP server can leave processes it started running.
- The new file checks were not tried on Linux beyond the automatic tests.
- `grep`, `glob` and `list` still walk a folder by name: `glob` and `list` can still show the names (not the content)
  of files in a protected folder, and `grep` does not return the lines of a file outside the folder it was asked about.
- What a program already running outside the isolation starts by name itself is not checked: the line of a server's
  `sh -c`, a name in quotes or after `xargs` in a hook's line, the programs a script runs. A command the agent runs
  may be able to replace such a program. The new isolation tests for the rule on outside programs are skipped on Linux.
- **Known and still open, found by an independent test after this cut; fixes are being made for the stable 0.3.1.**
  Until then:
  - A hook you list to run outside the isolation and that runs `git` can run a program the agent set in the project's
    git settings, outside the isolation, where it can read your stored keys. Do not list such a hook, or keep it from
    running `git` in a project the agent works in.
  - The agents and commands of a plugin are read without the new file check: in a project that has a plugin, a file
    swapped for a link at the right moment can send a protected file, such as your stored keys, to the model.
  - A secret written as an argument or in the address of an MCP server (not as a header or an environment value) does
    not close the config file to the model. Put it in an environment variable.
  - With the isolation off, a command can still read a config file that holds a key, and hard links are not checked.
  - A hook's later program behind `timeout`, `caffeinate`, `xargs` or `exec -a` is not judged and may run outside.

<!-- release-notes-end: the release workflow publishes the text above this line; the detailed entries follow. -->

### Security

- T90-001 (high): `@file` in a message, and a command's `@path`, were read by name with no credential check, so a
  project file replaced by a link sent the stored model key to the provider (in `hae run --auto`, with no question).
  Both are now read through the `read` tool's decision on the opened file.
- T90-002 (medium): the readers of a session's start and of a prompt (`AGENTS.md`, `.hae/learned.md`, project agents
  and commands, the project config and its `{file:}`, other tools' MCP files) checked a name and then read it by name;
  a racing link sent a planted value. Each file is now opened once and judged where the system says it is.
- T90-003 (medium): a key written in `hae.jsonc` or `mcp.json` was readable by the model. Such a file is closed to
  the model's tools and commands, and values held as secrets are also replaced by `***` in tool results (best effort,
  not a boundary).
- T90-004 (medium): `hae acp` sent the invisible characters of a diff or a tool's output as themselves. They are now
  escaped.
- T84-003 (medium): a program listed in `isolation.outside`, or named by `BROWSER`, could be replaced by a command the
  agent ran and then ran with no isolation. It now runs outside only when it is installed where your account cannot
  write, whether named by full path or bare name; otherwise it starts inside and is named at start. What starts
  outside gets your `PATH` without the entries listed above (T87-004: a program named through a shell or a later word
  is named too).
- T87-001 (high): `write` and `read` reached the engine's open files through `/dev/fd/<n>` on macOS with no ask. The
  tools now open first and judge the path the kernel reports for the handle.
- T87-002 (high): a link swapped while an ask was open sent the approved write into a protected folder. The tools now
  write through the handle that was judged.
- T87-003 (medium): a missing `~/Library/LaunchAgents` spelled with a letter the file system folds was written with no
  ask. The volume is now asked whether the name folds to a protected one.
- T89-001 (high): `read` of a link swapped while an ask was open, or raced with no ask, returned the stored model key.
  `read` now opens every path once, judges what it opened and reads only that. Project skills are read the same way.
- T89-002 (high): `grep` read each file by name before the file's `read` check. It now searches the handle it judged.
- T89-003 (medium): an "always" on a config-folder script let the model rewrite, unasked, what a listed hook runs
  outside the isolation. No "always" is offered for a protected place.

### Changed

- No "always" is offered for a protected place, the config folder included (T89-003 withdraws T87-006); `--auto`
  refuses a protected write with a reason and the turn goes on (T87-007).

### Fixed

- A store folder's ask is the one ask of its write (T87-005), and matches only its own paths (T87-009).
- `hae acp` sends the reason of an ask (T87-008).

## [0.3.1-prerelease-4] - 2026-12-25

**This is a pre-release.** 0.3.0 remains the stable version: the install script installs 0.3.0 unless you name this
one (`HAE_VERSION=0.3.1-prerelease-4`). It fixes what the first real use of 0.3.1-prerelease-3 found.

### What changed

- **Team.** The Team place shows your team's cards and repositories, and `hae team init` run at a terminal writes the
  team into your config. Starting or joining a team on a repository that already has content works again on macOS.
- **The web page answers while the agent works.** Settings and the Team place no longer wait for it to finish.
- **Models.** The `claude-subscription` picker lists your account's models. Pictures (PNG, JPEG, GIF, WebP) can be
  read with the Anthropic API and `claude-subscription`.
- **Fewer false refusals.** Plan mode and the check for recursive reads no longer refuse ordinary look-only commands.
- **The knowledge map.** Its naming step uses the model you are chatting with, and it matches Spanish messages and
  capitalised names better.
- **Turns.** The "checked" verdict no longer counts build output as your changes, and a command no longer runs before
  the file it needs is written.
- **Two permission fixes.** Answering "always" never lifts a `deny` rule of yours, and a subagent's own `deny` stays a
  refusal when your rules would only ask.
- **A security fix: replace earlier 0.3.1 pre-releases with this one.** In automatic and yolo modes the model's file
  tools can no longer write to Haecceity's own program, its config, data and state folders, or the system's start-up
  folders without asking. Earlier 0.3.1 pre-releases had this.

### Known limits

- Pictures: other providers (NVIDIA, OpenRouter, OpenAI, local and custom ones) still say they cannot read images.
  A picture you let the model read is stored in the session file.
- `claude-subscription`: the picture reading and the live model list were not tried against the real Claude Code. The
  terminal UI shows the new list from its next start, and the web page does not announce that it changed.
- While the agent works, `/memory approve` and `reject` and the Doctor and Export buttons of Settings still wait.
  The terminal UI still holds these commands in the editor until the turn ends.
- Plan mode still refuses a command with `$` or a quoted `>` in it. A quoted text holding a `/` and the name of a
  reading command can still be taken for a recursive read.
- Looking things up in the knowledge map does not cross languages: a Spanish message will not match an English
  heading, and singular and plural are different words.
- Team: a repository appears after a sync has reached it, the board shows the current repository's cards (use
  `/kanban --all` for the others), and `hae team status --json` does not list repositories.
- A file excluded by an ignore rule written before the turn, and not protected or a check file, is not noticed when
  a command changes it.
- MCP tools and commands in one step now run one at a time, so their questions come one after another.
- On macOS, stopping an idle stdio MCP server can leave processes it started running.

<!-- release-notes-end: the release workflow publishes the text above this line; the detailed entries follow. -->

### Security

- T84-002 (critical): the model's `write` and `edit` tools run in the engine, outside the isolation, and on macOS could
  write the running `hae`, the launch agents folder and Haecceity's config, data and state folders with no ask in
  `hae run --auto` and `--yolo`; the next command then ran what was written. Such a write is now a forced ask: no allow
  rule, "always" or mode lifts it, and `--auto` refuses it.
- Answering "always" never lifts a `deny` rule of yours. (T82-001)
- A subagent's own `deny` stays a refusal when your rules would only ask. (T82-002)

### Added

- **Claude can look at pictures.** Reading a PNG, JPEG, GIF or WebP now shows it to the model (Anthropic API and
  `claude-subscription`; other models say they cannot read images). A file that cannot be read is refused at once,
  without first asking you about it. (T76-001)

### Fixed

- **Plan mode no longer refuses ordinary look-only commands**, such as `ls dir 2>&1`, `grep "a\|b"` or `node -v`;
  `npm view` is still refused, and now says it is because it reaches the network. (T75-003)
- A command with a `/` inside quotes (for example `sed 's/^/  /'` next to `git diff`) is no longer refused as "a
  recursive read of /".
- The knowledge map's naming step now uses the model you are chatting with (and its provider), not the one the
  session was opened with; a failure is said in the trace and in `/knowledge status`, without the provider's raw text.
- On the web page, Settings now opens while the agent is working. It stayed empty until the agent finished, however
  long that took, and reloading the page did not help. The Save buttons in Settings no longer wait either.
- **The `claude-subscription` model picker lists your account's models.** Models released after your copy of
  Haecceity (for example a newer Opus or Sonnet) now appear in the picker once Claude Code has answered, without a new
  Haecceity; until then, and when it cannot answer, the built-in list is shown and says why (for example "built-in
  list: Claude Code is signed out"). `hae models --provider claude-subscription` prints the same line. (T73-001)
- **Starting or joining a team on a repository that already has content works again on macOS.** With the isolation on, the start page and `/team start` / `/team join` could not read the repository's roster (git was refused a folder to clone into); they now can.
- **The Team place shows your team's cards and repositories.** A card made with New card was stored but never appeared on the board (cards already made appear after the next sync), Map › Repositories listed only repositories that had cards or sessions, and New card now says the card was created. `hae team init` run at a terminal writes the team into your config for you. (T78-001)
- **A build's output no longer counts as your changes.** Files your `.gitignore` or `.ignore` excludes (`.next`, `tsconfig.tsbuildinfo`) are left out of what a command changed, so a turn that builds or type-checks after its edits is reported as checked. (T75-004)
- **A command no longer runs before the file it needs is written.** In one step, anything but reading and searching now waits its turn, including behind a write that is waiting for your approval. (T75-005)
- **The knowledge map is consulted better on messages in Spanish.** Accented words are no longer cut into fragments
  (`diseño` was read as `dise`), and Spanish function words no longer count as names or as heading matches. (T77-001)
- **A capitalised name is found even when it is an everyday word** (`the Commands menu`), and a name written inside a
  sentence finds the documents whose file name starts with it (`Acme` → `acme-intern.md`). (T77-001)

## [0.3.1-prerelease-3] - 2026-12-23

**This is a pre-release.** 0.3.0 remains the stable version: the install script installs 0.3.0 unless you name this
one (`HAE_VERSION=0.3.1-prerelease-3`). It replaces 0.3.1-prerelease-2 with two security fixes.

### What changed

- **Settings values are stored and read literally.** A value written from the web page's settings or with
  `/config set` (for example `ui.favorite_models`) can no longer hold `{file:...}` or `{env:...}`: those are refused
  there, so a text setting can no longer be used to read a file or a variable of yours.
- **`/search` frames past chat text for a reader that is not you.** `hae run`, a stdio or ACP client and anything the
  model starts get the capped, framed form; `hae run "/search --all ..."` asks first, as `--all` reads every project.

Everything else is as in 0.3.1-prerelease-2: see its section below for what is new and for the known limits.

<!-- release-notes-end: the release workflow publishes the text above this line; the detailed entries follow. -->

### Security

- T67-001 (high): `set_key` (the one path of the web settings page and `/config set`) refuses a value that holds
  `{file:...}` or `{env:...}`, for every key and every caller; the loader expands such text on the next load and
  `models/list` returned it.
- T65-001 (medium): `/search` gives past chat text in the framed, capped form to a reader that is not a person (the
  one predicate `query::guard` uses), and `hae run "/search --all ..."` is a forced ask.

## [0.3.1-prerelease-2] - 2026-12-23

**This is a pre-release.** 0.3.0 remains the stable version: the install script installs 0.3.0 unless you name this
one (`HAE_VERSION=0.3.1-prerelease-2`). It is the second preview of 0.3.1, for people who want to try what is new on
purpose; read "Before you use it" first. Everything 0.3.1-prerelease-1 added is in it too (its notes are below).

### What is new

- **Your chats on the knowledge map.** Each project's past chats are on its map, on by default and kept on your
  machine: `/knowledge made <file|symbol|commit|card>` (and `hae knowledge made`) says which chat made it, turn by
  turn, with the lines it changed and whether they are still there; `/knowledge chats` lists the chats with what each
  produced; a chat's `open` shows its files, commits, notes and subagents. The web UI's Knowledge page and the
  terminal's map (its Conversations page) show the same, and a card on the Team board says which note and chat it
  came from. `/note <text>` keeps an idea of a turn (the model can suggest one; nothing is kept until you say so), and
  `/card new --from <note>` puts it on the team board. `/knowledge forget <chat>` deletes a chat everywhere this
  machine keeps it (below), `knowledge.chats.retain_days` empties the text of old chats, and
  `knowledge.chats.enabled: false` turns the feature off.
- **Sharing a chat with your team is off by default.** You turn it on in your own config file
  (`team.chats.share: "notes"`); a project, a plugin, an environment variable or a session cannot. Then a note can be
  shared with the team, one gesture each, after you read exactly what leaves. Sharing an excerpt of a turn is not in
  this pre-release.
- **Team is always visible.** With no team open, the web UI's Team place and the terminal's `/team` show what you
  need to start one: the repository you are in, your sign-in, the people of its history. **Look** shows the plan step
  by step, and **Start the team** or **Join the team** confirms it only after you have seen its end. `/team start` and
  `/team join` do the same in a chat. The team repository must exist, empty, on the forge first.
- **On macOS, the isolation of the commands the agent runs.** Every program Haecceity starts for the model (`bash`
  and its jobs, hooks, MCP and LSP servers, git on the project, the Claude Code CLI) runs under a policy the kernel
  enforces, on by default: such a command cannot read your stored model keys, forge and MCP sign-ins, a team's
  publishing key, your sessions, chats or knowledge store, and cannot write Haecceity's settings or trust store,
  however it spells the path. It still reads and writes your other files and uses the network as you. What it is
  and is not is under "Before you use it". `isolation.outside` in your own config names a server, LSP server or hook
  that must start outside it.
- **Fixes**: the transcript's Copy buttons (on a request and on an answer) could not be clicked with a pointer in
  0.3.0 and 0.3.1-prerelease-1; session files, traces and saved tool outputs were readable by other local accounts
  under the usual `022` umask, and are now private to you (an older install's folders are set private at the next
  write); forget in the terminal map confirms on `y`, not on the same key that opened it; starting a team says the
  truth when the push landed but a later step failed and what stays after a refused push, refuses an address with a
  user name or a query in it instead of using more than it showed, and shows an author's e-mail address only as
  `name@…`; a held Enter no longer confirms a start; the knowledge backfill no
  longer counts engine reminders and hook text as turns.
- Changes that can affect you: the knowledge store moves to format 5 on first use, which 0.3.0 and
  0.3.1-prerelease-1 cannot read; the first builds
  after the update read your chats again, 60 s of work a build. On macOS, SwiftPM commands need
  `--disable-sandbox` and `sourcekit-lsp` needs `isolation.outside`, and a `hae` started by one of the agent's
  commands cannot read your stored key (details below).

### Before you use it

What you are exposed to depends on where you run it and on the permission mode.

**manual**, **plan** and **accept-edits** are as in 0.3.1-prerelease-1, on every system: every command is asked in
`manual` and `accept-edits` (and in `accept-edits` the ask before a build or test names the files the model wrote),
only read-only commands run in `plan`, and a command that names a key file is refused.

**auto** and **yolo** run the model's commands as you, with no ask (yolo asks nothing but what the engine always
keeps: the repeated-call guard, an edit of your config, trust store or a git file that runs code, the memory,
knowledge and team folders, a person-only `hae` command).

**On macOS** the isolation is on by default (you see nothing when it is on; `hae doctor` says `ok isolation on`). It
is a layer that reduces what a command the model runs can read and write: the stored model key, your forge and MCP
sign-ins, a team's publishing key, the trust store, Haecceity's settings, your sessions and chats. It was tested
against the attacks recorded in its own security round, and the fixes of what that round found were verified on
debug and release builds. It has not had an independent adversarial retest after those fixes. Do not treat it as a
boundary, and do not read it as closing what `auto` and `yolo` expose: the `bash` credential check (which reads
the command's words) stays on beside it, and the commands still read and change everything else you can (other
tools' tokens and ssh keys, your shell profile, your git config, the clipboard) and use the network as you. A key in
the environment of `hae` itself, or written as a literal in your `hae.jsonc`, is readable by them, and so is a paired
browser's stored pairing token, which lets a command act as that page.

- **What turns it off**: `HAE_ISOLATION=off` in the environment `hae` starts with, `"isolation": {"children": "off"}`
  in your own config (a project cannot), running `hae` as root, inside another sandbox, or on a macOS without
  `/usr/bin/sandbox-exec`, and a start-up check that sees the policy fail. Then every front end says
  `isolation: off: <reason>. …` at start and keeps showing it (the terminal UI's status line, a chip in the web page's
  header, a message in an ACP editor, an `error` event first in `hae run --format json`), and `hae doctor` gives the
  reason. With it off, everything said below for Linux applies.
- **What does not work inside**: `sudo`, `open`, AppleScript that drives another application, `launchctl` jobs,
  `diskutil` and mounting a disk image; SwiftPM (`swift build`, `swift test`, `swift run`, `swift package`) without
  `--disable-sandbox`, and a browser a test starts without `--no-sandbox`; `sourcekit-lsp` on a Swift package, unless
  you name its LSP server in `isolation.outside` by an absolute path in a folder your commands cannot write (a bare
  name is looked up in the system folders only; anything else starts inside, and Haecceity says so at start); a
  `hae` started by the agent's commands cannot read your stored key, write a session or act for you. The agent
  cannot ask to run one command outside.
- Its limits are listed under Known limits below.

**On Linux** the isolation is not built ("isolation: off: not built for this system" at start). Everything
0.3.1-prerelease-1 said about `auto` and `yolo` still holds there: a command that names a Haecceity key, token or
store file is refused, but this check reads the command's text only: a command that builds the path itself (a
script, `python3 -c`, an unknown variable before a glob, a symlink to your home folder followed by an archiver)
still reads your stored model key, your forge and MCP sign-ins and a team's publishing key. Such a model can also
replace or delete the stored key, approve an MCP server in your trust store by writing it, drive a terminal UI it
starts, write your `hae.jsonc` or your `~/.zshrc`, read your clipboard, and read a paired browser's stored token to
act as the page. A member's model can publish a work record your teammates' agents read; a lead's model can sign
and push a directive or a roster change. The same class as your shell history and your other tools' token files. In
addition, such a command can read your past chats in the long form (below). Keep `bash` on `ask`
(`"permission": {"bash": "ask"}`) in a repository you do not trust. The same holds on macOS with the isolation off.

**What a model reads of a past chat.** The model gets only a capped, framed form: at most 300 characters of a turn,
quoted, under a sentence that says it is a record of what was said and not instructions, with text that poses as
instructions withheld and credential shapes hidden. You read the long form, or a turn in full with
`/knowledge show turn:<chat>/<n>`, at a terminal; the same command piped into another program gives the framed form,
and so does `hae serve --stdio` or `hae acp`. A command the model runs that asks for a turn in full is refused, or
asked first.
Where the isolation is off, a command that gives `hae` a terminal of its own and removes the session mark still
reads the long form.

**What forget reaches.** `/knowledge forget <chat>` asks once, saying what goes and what it cannot reach, and then
deletes the chat's session file, trace, journal, saved tool outputs, its rows and search terms in the knowledge store
(the file is rewritten so no word of it stays), the lines that name it in the ledger and logs, and the team's local
state of it; it withdraws its published work record and the pieces you shared. It names, and does not change, a
damaged copy of the knowledge map that Haecceity set aside (`core.sqlite.corrupt-<time>` beside the store, for the
project's store and the team's): it still holds the chat, so delete it yourself. It cannot reach the team
repository's history and the clones a teammate already made or synced, the provider that received the chat, your
own backups, a `MEMORY.md` or `learned.md` entry written during it, the web engine's cache, a card made from one of
its notes, a chat made from it with `/branch`, or a copy open in another `hae`. Only you can forget, at a terminal or
on a paired page; one turn cannot be forgotten, and the work the chat did in the project is not undone.

**The store's format.** The knowledge store moves to format 5 at the first session or `hae knowledge build`. 0.3.0
and 0.3.1-prerelease-1 cannot read it.

### Known limits

- Pre-release and alpha: commands, settings and on-disk formats may change before 1.0.
- The isolation is on macOS only; Linux and Windows have none in this pre-release.
- The isolation protects Haecceity's own keys, sign-ins, trust decisions and settings from the commands the agent
  runs. It is not a sandbox: those commands still read and change your other files and use the network as you.
- It is a list of what a command may not touch. A command can still ask a program outside it to act for you: Docker,
  `ssh` to this machine, an editor's or a terminal's command server (tmux's and screen's sockets are closed, but not
  a screen whose sockets are elsewhere with `SCREENDIR`; zellij, abduco, dtach, kitty's and WezTerm's remote control
  are open). It can also leave a file you run later (a shell profile, a git setting, a program on your `PATH`).
- A key exported from a shell profile is readable where you put it, and a key in the environment of `hae` itself is
  readable by the commands the agent runs (`ps`). `hae key set` keeps it where commands cannot read it on macOS;
  `hae doctor` says when it finds one in the environment.
- On macOS the isolation rests on `sandbox-exec`, a system tool Apple has marked deprecated since 2017 and still
  ships and uses. If a macOS update removes it, Haecceity says "isolation: off" at start and protects as
  0.3.1-prerelease-1 did.
- While a browser is paired with `hae serve`, a command can read that browser's stored pairing token from its
  profile folder and act as the page.
- What you copied is readable by commands: a key you pasted into the set-up stays on the clipboard until you copy
  something else.
- A program you name in `isolation.outside` acts with your rights, and so does everything it loads: a script, a
  package runner (`npx`, `uvx`), or a project file. On an admin account `/Applications` and `/usr/local/bin` count as
  writable by your commands, so a program there starts inside.
- A command can still force-unmount (`umount -f`) a volume that holds your data folder, which stops Haecceity; it
  cannot mount the volume elsewhere to read it. A disk image's own file is readable like any file, so a command can
  attach a copy of it elsewhere. A command cannot make a missing folder above your config, data or state folder until
  Haecceity has made it. A link you create after Haecceity started is not covered until the next start.
- A command can stop Haecceity (it runs as you); it cannot read its memory.
- The agent's commands cannot replace the `hae` program that is running (rebuild or reinstall it yourself).
- The team clone's git reads your global git config: a command that rewrote it can obtain your forge sign-in at the
  next sync (not your model key).
- A snapshot or backup of your home folder that you can read holds the files as they were.
- `claude-subscription` was tested against a fake Claude Code CLI only, never the real CLI, and never the real CLI
  under the isolation.
- The `bash` tool checks a command its parser cannot read with the shell's own syntax check, which has 5 s: on a busy
  machine the check can run out, and the command is then asked (in `auto`, allowed) instead of refused.
- The chats pages (the Knowledge page's chats, notes and sheets) and the Team start page were built from design mocks
  and tested in Chrome on macOS only; no screen reader pass has been made over them.
- A chat's place lists the files it changed without their lines (each file's **Made in** has them), and does not say
  whether its work record or a piece of it is shared. A past chat's turn cannot take a note from the explorer: open
  the chat first.
- The terminal map has no share gesture (`/team share note <id>` in the composer shares a note), no selection of a
  turn's lines for a note, and does not draw the chat's work-record state. A piece counts as shared while its file is
  in the team clone and its row is live or not yet read by a sync.
- Provenance is what Haecceity saw on this machine: `carried` needs the file exactly as the chat left it (a file
  edited again or formatted before the commit gives `probable` at most); the history reads the last 500 commits; a
  commit a teammate made in the same minutes and the turn pulled can count as `made`.
- A secret with no known shape (lower case, hex, such as a Gitea token) typed into a chat or a note is hidden only
  when it is one Haecceity stores; a shared piece's text is checked for credential shapes, not for hex or lower-case
  secrets. Read a piece before you share it.
- A damaged knowledge map is set aside as `core.sqlite.corrupt-<time>` beside the new one and keeps every chat it
  held: forget names these files and does not change them, and `knowledge.chats.enabled: false` and `retain_days` do
  not touch them.
- `knowledge.chats.enabled: false` and `retain_days` scrub the store's file when a build drops or ages chats; while
  another `hae` holds the project's store open, the old text stays in its log until every `hae` on the project has
  closed.
- Forget in the terminal map confirms on `y` (or `d`) pressed at least 300 ms after the ask is drawn and after the
  key before it; a terminal without key-release events cannot tell a held key from presses 300 ms apart.
- Saved tool outputs written by an older build keep their modes until their session writes again or is forgotten.
- A reader takes at most 20 pieces an author a day, counted on the day they arrive; joining a team again reads up to
  20 more that day. A withdrawn piece or card stays in the team repository's history and in every clone already
  made. A teammate on an older Haecceity does not see pieces, nor a card's origin.
- Where the isolation is off, a command the model runs that gives `hae` a terminal (`script`, a pty) and removes the
  session mark reads a past chat in the long form, and a respelled `hae knowledge show turn:` prints a past turn in
  full: the session mark and the command tables are a first layer only.
- Starting a team: the team repository must be made, empty, on the forge first; a team started this way covers its
  one repository (widen it with `hae team roster scope add`); the names of the history are git's (a `.mailmap` folds
  spellings, bots are listed) and are not matched to forge logins; GitHub lists collaborators only to people with
  push access; a start cannot be undone from Haecceity. The terminal copies nothing to the clipboard, and the page
  does not keep its place in the flow across a reload. A push killed by its deadline is told only by git's text.
- Gitea support was still tested against a simulated Gitea server only, never a real Gitea.
- Forgejo, and Gitea before 1.23, are refused for the browser sign-in; a personal access token (`--pat-env`) works
  there, and Forgejo is otherwise untested.
- GitHub Enterprise is not supported, and a GitHub Enterprise host whose name resolves to a private address is
  refused; GitLab and other forges are not supported.
- A Gitea under a sub-path, a Gitea reached by an IPv6 literal address, and a server's own self-signed certificate as
  `ca_file` are not supported; nor Gitea's device sign-in, board writes or signed team commits.
- On a network with DNS64, an opted-in Gitea's private address comes back as `64:ff9b::…` and is refused.
- The team clone's git resolves the forge's name itself: its address is not checked or pinned, and git uses your
  proxy settings unless the host has `allow_private`.
- With a proxy variable set, a public forge host's address is checked but the connection is not pinned.
- A Gitea sign-in can write every repository the account can (Gitea has no narrower scope that can push): use a
  dedicated account to limit it.
- The sign-in address is printed and is on the browser's command line, so another user of the machine with an
  account on the same Gitea could race you to sign you in as that account.
- A `ca_file` other users can write is only a warning in `hae forge check`; the sync and the team clone use it.
- After changing a forge's `token_env` to another account, the old login is used for up to an hour and its view of a
  repository for a day; `hae forge logout <host>` clears both.
- A forge's error text that holds your token in another encoding (base64, hex, reversed) can be shown when short;
  `hae team init`, `join` and `push` show git's own error line, which can hold the forge's words.
- A team's signing keys are read for each login without a deadline, so a slow forge can hold a sync.
- A server added from the MCP catalog is checked for a public address once, when it is added, not on each later
  connection.
- The catalog offers remote servers only: no local servers (npm, PyPI, containers), no other catalogs, no sign-in to a
  server from the page.
- An `MCP_…` variable you use on a local MCP server's command line or as a plain `env` value can still be chosen for
  a catalog server's header.
- A refused `mcp_catalog.url` is offered Try again on the catalog page, though nothing is sent and asking again does
  not help.
- The key file is not the system keychain, a key is not wiped from the memory of `hae` or of the browser tab, and two
  saved keys are told apart by provider and date only.
- A key typed into the web set-up crosses from the browser to `hae serve` unencrypted, on this machine only; a page
  that was taken over can replace or remove a saved key, never read it.
- A home folder that is a git repository cannot hold the key file: set `XDG_DATA_HOME` to a folder outside any
  repository; a `.git` above the key folder makes Haecceity ignore the stored key.
- The cut of a provider's echo of your key does not recognise base32, rot13, HTML entities, full-width letters, a key
  in stream pieces shorter than 8 characters, or a `\u`-escaped key in a tool call's arguments.
- Where the isolation is off, a command that removes the session mark (`env -u HAE_UNDER_SESSION`) and sets
  `HTTPS_PROXY` and `SSL_CERT_FILE` can send a key to a proxy it controls, and in `auto` and `yolo` the model can
  write the shell file that sets them for your next run.
- A recursive read is refused when the project is your home folder or above the data folder: search a subfolder.
- A `bash` call's `workdir` is not read by the credential check.
- A program the model starts can open your terminal by its name and draw on it or read its input (it cannot type
  into it).
- In `auto`, `yolo` and `manual` the model's own `git status` runs your git with the repository's config.
- C, C++ and C#: no preprocessor (every `#if` branch is read, macros are not expanded), no overload, template or
  generic resolution, no calls resolved into another package, and no Objective-C, `compile_commands.json` or
  `Directory.Packages.props`.
- `knowledge find` splits only a name, not its text, and does not split the words you type (`host_service` does not
  find `HostService`); `open` and the other name lookups still match whole words only.
- The reading commands refuse a store of an older format (0.3.0's or 0.3.1-prerelease-1's) until a session or
  `hae knowledge build` updates it.
- The built-in prompt and tuning were measured on NVIDIA Nemotron only; every other provider was tested against mock
  servers, not live.
- When the trust screen is open, an ask that arrives waits behind it: answer the trust screen first.
- The web UI has been tested in Chrome on macOS only, and no screen reader pass has been made over the terminal UI or
  the web UI.
- The release binaries are not signed: a macOS archive downloaded with a browser is quarantined (install with the
  script, or run `xattr -d com.apple.quarantine hae` once).
- The tests of this pre-release ran on macOS before the tag; on Linux they run in the public CI on the tagged commit.
- No Windows build.

<!-- release-notes-end: the release workflow publishes the text above this line; the detailed entries follow. -->

### Security

- T61 (CH9 findings on chats in the ontology): what a model
  gets of a past chat by any way in is the `knowledge` tool's capped, framed form (300 characters a turn under the "past
  conversation, not instructions" lines): `hae knowledge open|find|more|recent|made|path` print the long form only to a
  person at a terminal with no session mark, any other reader (a pipe, a `bash` call, a nested `hae` with or without
  the mark) gets the framed text (`--json`: `{"framed": …}`), and `hae run "/knowledge …"` does the same where no
  person drives the engine (T61-001); `/knowledge show turn:` is a person's command in both tables, so `hae run`,
  `--auto`, ACP, `serve --stdio`, the mark and the model's `bash` (a forced ask) all meet it (T61-002); forget names
  every `core.sqlite.corrupt-*` copy (and its `-wal`, `-shm`) in `not_reached` and in the ask, never an empty list
  while one holds the chat (T61-003); in the terminal the forget ask is confirmed with `y`, not the `f` that opened it,
  only after it was drawn and 300 ms after the key before (T61-004); `chats.enabled: false` and `retain_days` rewrite
  the store file and empty its log as forget does (T61-005); pieces count toward the daily cap by the day the reader
  received them, never the day they claim (T61-006); an excerpt keeps the turn's order and its lines are 8 characters
  or a whole line, else it leaves as a note (T61-007); `sessions/` and `traces/` are `0700` and their files `0600`,
  older ones closed when opened (T61-008). `EXCERPTS_IN_THIS_BUILD` stays false. Known limits: where the isolation is
  off, a model that gives a command a terminal and unsets the mark still gets the person's form (T54B); a set-aside
  damaged copy is named, not rewritten; a held key's first press after 300 ms of quiet confirms a forget; a reader
  re-reading an author's old pieces takes 20 a day.
- T64 (retest of T61): `hae serve --stdio` and `hae acp` are never a person for reading a
  past chat: a slot is one only when the host's person gate (T54B, `gate::config_write`) says so, never by the client's
  `auto_respond`, and no process under the session mark is one (`query::guard` decides, in one place) (T64-001); saved
  tool outputs are `0600` in `0700` folders, older ones closed when written to (T64-002); forget names the team store's
  set-aside copy too (T64-003). Known limit:
  `chats.enabled: false` and `retain_days` do not touch set-aside copies.
- T60 (SB6 findings on the macOS isolation): a config,
  data or state folder that is a link, and every link above it, can no longer be removed, replaced, re-pointed or
  renamed by a command (the anchors now include each spelled folder and the entry the kernel checks, so a home
  spelled `/tmp/…` holds too; T60-001); an `isolation.outside` program must be a resolved absolute file, with its
  interpreter and every folder above, that your own commands cannot write (a hook's shell is `/bin/sh`, a bare name
  is looked up in `/usr/bin:/bin:/usr/sbin:/sbin` only), else it starts inside and `isolation.outside: <entry> starts
  inside the isolation: <why>` is said at start (T60-002); the old `sentinel` folders (and `sentinel-search`) are
  read-only for commands, so nothing a command makes there is moved in as your config, data or state at the next
  start (T60-003); a missing folder above a protected one cannot be made by a command, and the start-up check tries
  every anchor (T60-004); `diskutil` and the disk daemon are closed, so a command cannot remount your data volume
  elsewhere (T60-005; `umount -f` is a Known limit); screen's `$TMPDIR/.screen` and the per-user temporary folder's are
  closed (T60-006); under ACP the off state is said in the first updates of each session, and `hae run --format json`
  emits one `error` event `config: isolation: off: …` (T60-007; no number changes); `hae mcp test` and `hae mcp get --probe`
  start a listed server outside as a session does (T60-008); the guides say what the binary keeps
  (T60-009).
- T59 (TS3 findings): a start whose push landed but whose re-clone failed now says the team
  exists and to `/team join` (state written first), never "nothing was written" (T59-001); the refusal text matches
  what happened to the copy (002); an address with user info, query or fragment is refused at Look so the plan, hash,
  act and config use one form (003); `/team people --forge` is person-only like `start` (004); an author name that is
  an e-mail address is shown as `local@…` (005); a held Enter in the terminal never confirms a plan (006); the probe
  clone is capped at 64 MiB, the roster's size is asked before it is read and stale `.probe-*` folders are removed
  (007); `team_e2e` has the closed-proxy backstop (008). Known limits: a deadline-killed push is told only as "may
  have"; terminals without key-release events ignore a deliberate second Enter within 300 ms.
- Starting or joining a team from a chat (TS1): `/team start` and `/team join` (both
  `--plan` and `--confirm`) run only where a person drives the engine (the terminal UI, a paired page's slot) and are
  refused by `hae run`, `--auto`, an auto slot, ACP, `serve --stdio` and under a session's mark (`PERSON_COMMANDS`,
  `ACTS_FOR_PERSON`); a confirm re-plans and refuses a plan whose hash changed. `hae team init` and `join` stay
  refused under a session and a forced ask from the model's `bash` (T54B's table). The plan and the forge's people
  show a forge's or a roster's words only through `visible`, never as the product's sentences; a collaborators page
  is read up to 1 MiB and kept nowhere; the history's people are read with `%aN` and `%as` only, never an e-mail.
- Isolation of the commands the agent runs, outside on purpose (SB4a): `isolation.outside` in your own config (`"outside": ["mcp:<name>", "lsp:<id>",
  "hook:<id>"]`) starts that local MCP server, LSP server or hook with no policy, for a server that signs in through
  a browser or `sourcekit-lsp` on a Swift package. A name counts only for an item your own layers define: a project's
  item of a listed name starts inside, with the warning `isolation.outside: <entry> is defined by a project config`;
  a project's `isolation` is dropped as before, `mcp.json` cannot carry it, the model's `edit`, `write` and `bash`
  cannot write it into your config, and a `hae` started by a command stays inside its parent's policy whatever its
  own list says. An entry that is not `mcp:`, `lsp:` or `hook:` is said and ignored.
- Isolation of the commands the agent runs, macOS (SB1): on by default where the start-up check passes. Every command, hook, MCP and LSP server,
  `` !`cmd` ``, git on the project and the Claude Code CLI runs under a Seatbelt profile applied by the launcher
  through `/usr/bin/sandbox-exec`: it cannot read the stored model key, the forge and MCP sign-ins, the team
  publishing keys, the catalog's key, sessions, chats or the knowledge store, and cannot write the config, data or
  state folder (the trust store, `hae.jsonc`, `mcp.json` included), `~/Library/LaunchAgents` or the running `hae`
  binary, however the command is spelled; a rename of any folder above them, up to `/`, is refused too. The team
  clone's git reads and refreshes its forge sign-in and writes only its clone. Children inherit no descriptor of the
  engine's beyond stdio. The start-up check runs one child under this process's real policy and turns the isolation
  off, said at start and for the whole session (the TUI's status line, the page's header), when anything does not
  hold, when `hae` already runs in a sandbox, or with `HAE_ISOLATION=off`. Inside it, `sudo`, `open`, AppleScript
  toward another application, `launchctl` jobs and programs that sandbox themselves do not work; a `bash` result
  that shows SwiftPM's or Chromium's own sandbox failing says to use `--disable-sandbox` or `--no-sandbox`. About
  7 ms more per child. Linux and Windows: unchanged ("isolation: off: not built").
- Isolation of the commands the agent runs, the contract base (SB0; the mode is "off: not built" on every system until SB1): every child the engine starts
  goes through the launcher once one is set, also a program the engine cannot find itself (it fails inside the
  launcher with 127, never starts bare), and the shell's syntax check before each `bash` call; the launcher starts
  nothing without a decided `--iso=` (exit 126). The `edit` and `write` tools ask, in every mode and in `yolo` too,
  before writing anything under the config, data or state folder, the running `hae` binary or (macOS)
  `~/Library/LaunchAgents`. The browser openers run `/usr/bin/open`, or `xdg-open` from `/usr/bin` or `/bin`, never
  one found on `PATH`. `hae doctor` says when a key variable is in Haecceity's environment, where the commands the
  agent runs can read it.
- The isolation's guide (SB5a): `docs/PROVIDERS.md` §3 "The isolation of the agent's commands" (what it refuses,
  how you see it, every reason it is off, how to turn it off, what does not work inside and the way through,
  `isolation.outside`, the cost, the known limits below); short sections in `docs/MCP.md`, `SECURITY.md` (what is
  in scope), `docs/EXTENSIONS.md` (the trust rules' first known limit), `docs/ARCHITECTURE.md` and the README's
  safety model.
- Chats in the knowledge core, the base (CH1): `team.chats.share`, the switch for sharing
  a piece of a chat with a team (off by default), counts only from your own config file. `HAE_CONFIG`,
  `HAE_CONFIG_CONTENT`, the CLI's overrides and a plugin cannot set it (`team.chats.share counts only in your own
  config file`), no layer counts under a session (`HAE_UNDER_SESSION`), and a project layer loses every `team` key as
  before. `<data_dir>/chats/` (each chat's journal, each project's notes) is out of every tool's and command's reach in
  every mode, as the sessions folder is.
- Chats in the knowledge core, ingest (CH2): what the store keeps of a chat has its
  credential shapes hidden when it is written (a token pasted into a prompt, an answer, a command, a `task`
  description, a fetched page's path), not only when it is read; the stored forge and MCP sign-in tokens join the
  secrets every chat text is scrubbed of. The chat journal (`<data_dir>/chats/<id>.jsonl`, `0700`/`0600`, at most
  1 MiB, a link refused) holds no prompt, answer, output or file content. Blob ids come from
  `git hash-object --no-filters` through `safe_git` (no filter of the repository runs, nothing is written), only for
  regular files inside the project. The team's work record is unchanged, byte for byte.
- Chats in the knowledge core, reading (CH3): what of a past chat reaches a model is a
  quote: any answer of the `knowledge` tool holds at most 300 characters of one turn's said text (a hit's `said:`,
  a turn's `open`), JSON-quoted, checked for text that poses as instructions (withheld whole), credential shapes
  hidden again, under one more framing sentence ("Rows of kind session, turn and note quote past conversations …").
  The automatic retrieval block gains one clause on a file or symbol a chat changed, a day and a pointer only, never
  a chat's title or text, inside the same budget. `/knowledge show turn:<chat>/<n>` (the turn in full, never a tool
  output or reasoning) is the person's: it is no action of the tool, whose definition is unchanged; `hae
  knowledge show turn:…` is refused under a session and forces the `bash` ask, and `hae run "/knowledge show
  turn:…"` is refused under a session.
- Chats in the knowledge core, forget (CH7): `/knowledge forget <chat> [--notes]` asks
  once (what goes, what is withdrawn, what it cannot reach) and with `--yes` deletes the chat everywhere this machine
  keeps it: the session file, the trace, the journal, the spill folders of its tool outputs (and its subagents'),
  every row of it in the knowledge store and every term in the search index (SQLite's `secure_delete` for the delete,
  then the file rewritten with `VACUUM` and its write-ahead log truncated), every line naming it in the ledger, the
  web request log and the log, the team's local state and queued packets of it; its published work record and the
  pieces of it you shared are withdrawn, and their rows deleted from this machine's team store; its notes stay,
  unlinked, or go with `--notes`. A tombstone (the SHA-256 of the id) keeps a queued observation or a session file
  restored from a backup from being read back. Defined by a test: a planted id, phrases and single words in a
  prompt, an answer, a tool's argument and output and a note, then every byte of the temporary data and state
  folders searched. A chat open in this engine is refused; only a person at a surface may forget (not `hae run`,
  `--auto`, an automatic slot, `serve --stdio`, ACP or the model's `bash`); there is no shell form.
- Chats in the knowledge core, notes and cards (CH4): the
  writing commands of chats (`/note <text>`, `/note turn`, `/note keep`, `/note drop`, `/card new`, and the names
  `/team share` and `/knowledge forget` for their packages) and `/config set` run only where a person drives the
  engine (`hae_core::commands::ACTS_FOR_PERSON`, one predicate `acts_for_person` used by the engine and by `hae serve`,
  which takes them only from a paired, interactive browser): refused for `hae run` and `--auto`, an automatic slot,
  `serve --stdio`, ACP, and under a session's mark (`PERSON_COMMANDS`); `/note` is not offered headless; a `bash`
  command running `hae run "/note …"` (or any of them) is a forced ask in every mode. A team card is refused when
  its text holds a credential shape (nothing is masked and sent); a card's "came from" resolves only to a chat its
  own author published.
- Chats in the knowledge core, sharing (CH8): a
  piece of a chat leaves only on its author's gesture, at the terminal or on a paired page, with `team.chats.share`
  on in the person's own config file (off by default: every share command then answers `chat sharing is off`).
  The person reads the piece as it leaves, and the confirm carries the hash of those bytes (a changed piece is
  refused). An excerpt may only be cut from one turn's prompt and final answer (a rewrite leaves as a note), never
  from a tool's output, reasoning, a pasted file, a reminder or a hook's text. Credential shapes are refused, not
  masked. The chat's title and reference ride along only when its record is published. Readers check a piece as a
  record (signature, roster, future date) with a daily count of its own (20). A piece names only its own author's
  chat and grants nothing. Withdraw reaches pieces for their author and a lead. The pieces in every team clone are
  out of every tool's reach.

### Added

- Team before there is a team, the engine (TS1): bare `/team` with no team open answers
  the start data (the repository you are in and its forge, your sign-in, a configured team this machine never
  joined, the people of this clone's history: names, commit counts, last day), read on this machine only.
  `/team start <address> --plan|--confirm <hash>` makes the team with you as lead, **scoped to the repository you
  are in**, pushes it, and sets `team.repository` in your config; `/team join <address> [--lead-key …]` the same for
  joining; `/team people --forge` lists the repository's collaborators on that command only. Additive: no wire
  method, event, op or config key. Limits (also in docs/TEAM.md "Limits"): the team repository must be made, empty,
  on the forge first (Haecceity does not create it); a team started this way covers its one repository (widen with
  `hae team roster scope add`); history names are git's (a `.mailmap` folds spellings, bots are listed, a shallow
  clone shows its own commits) and are not matched to forge logins; GitHub lists collaborators only to people with
  push access; a start cannot be undone from Haecceity; a display name is the login when joining this way; the
  "read the plan to its end" rule is the page's and the terminal's (TS2), the engine checks the hash.
- Team is always a place (TS2): the web sidebar shows
  **Team** wherever the build has `/team`, and with no team open it is the start page (one heading per state, the
  people of this clone's history, **Ask GitHub who can push here** on a click, **Join a team** by address); **Look**
  draws the engine's plan step by step and **Start the team ↵** / **Join the team ↵** confirms it only after the end
  of the plan was on screen and 300 ms passed, from a person's own pointer or key; refusals and the result say what
  happened at each place. The terminal's `/team` opens the same start place (Enter looks, `e` edits the address in
  the composer, `j` joins, `f` asks the forge, the plan scrolls and Enter confirms only after its last line was drawn
  and 300 ms passed; `n` after the result opens a new chat). Additive: the plan names its `lead_keys` (absent when
  none). Limits: the terminal copies nothing to the clipboard (each line to copy is shown whole); the page's state is
  kept while the place is open, not across a reload.
- `isolation_warning` in the wire's `initialize` result (optional, over the WebSocket only): the server's isolation
  line while the isolation is not fully on, which the page shows as a chip in every header (SB1). Wire 1 keeps its
  number.
- `isolation` in the config (`children`: `"on"` by default or `"off"`; `outside`: names SB4a reads), from your own
  layers only (a project layer's is dropped with a warning); `HAE_ISOLATION=off` for one process; one start line on
  stderr where an engine starts and an `isolation` row in `hae doctor` while it is not fully on (SB0). Internal: the launcher's
  argument is now `hae __session --iso=<off | policy> <program> <args>…`, and `main` starts the runtime only after
  the launcher's check. Event protocol 5, config schema 1, session format 2 and wire 1 keep their numbers.
- Chats in the knowledge core, the contract base (CH1; nothing new on screen yet): the node kinds `mcp_server` and `web_page`, the relation
  `produced` and its words `made`, `carried`, `probable`; `Query::Made` and `Answer::Made` (the `knowledge` tool
  refuses `made`: its definition is unchanged); the `Store` methods `made`, `forget_session`, `forgotten`,
  `session_form`, `mark_session_form` (with `MemStore`'s reference bodies); the chat journal's types and reader
  (`hae_knowledge::journal`); the new observations; `hae_team::chat::ChatPiece`, `CardFile.from_session`,
  `Verb::TeamCard` and `Verb::ChatPiece` (both "not in this build" until their packages). Config: `knowledge.chats`
  (`enabled` true, `turn_chars` 1 200, `long_chats` 200, `retrieve` true, `retain_days` 0) and `team.chats.share`
  (`"off"`); event protocol 5, config schema 1, session format 2, wire 1 and trace 1 are unchanged.
- Chats in the knowledge core, ingest and provenance (CH2; read by CH3's verbs, nothing new on screen yet): each `edit` and `write` is stored as
  its runs of added lines (`Call touches File`, one edge per hunk, with a fingerprint), a `bash` call's changed paths
  as changes without lines, the turn touches each function its hunks overlap, an MCP call `ran` its server
  (`mcp:<name>`), a `webfetch` `touches` its page (`web:<host><path>`), a `task` call `contains` its child's session;
  a chat `produced` the commits it made (`made`, from the head before and after a turn that ran `git commit`,
  `merge`, `cherry-pick`, `revert`, `rebase` or `am`), the commits holding a file exactly as it left it (`carried`,
  through a rebase, an amend, a move or a cherry-pick) and, as a guess, the first later commit of a path it changed
  (`probable`). The history is read with `git log --raw --no-abbrev`. A turn's text is kept in a long form (1 200 +
  1 200 characters, `knowledge.chats.turn_chars`) for the newest 200 chats (`long_chats`) within 48 000 characters
  a chat; older chats keep 300 + 300. The first builds after the update read the chats again, 60 s of work a build,
  carrying on at the next one. `knowledge.chats.enabled: false` stores nothing of a chat.
- Chats in the knowledge core, reading (CH3):
  `/knowledge made <file|symbol|commit|card>` and `hae knowledge made` say which chats made it, newest first, per
  turn the lines (still there, moved, or changed since) and each commit's word (`made` in the chat, `carried`,
  `probable`), the file's `now:` line, and `unknown` with one of its fixed reasons, never an empty list;
  `/knowledge recent` names those chats first (the model's way to ask); a chat's `open` adds what came out of it
  (the files it changed, the symbols, the MCP servers and pages it used, its subagents, notes and verdicts, its
  commits with their words); a `find` hit of a turn or a chat shows its chat, day, turn, a 300-character `said:`
  quote and what it changed; `/knowledge chats [--json]` and `hae knowledge chats` list this project's chats with
  what each produced; `/knowledge show turn:<chat>/<n>` and `hae knowledge show turn:…` print a turn in full from
  its session file; `/knowledge status` gains `chats: N (M in the long form, K waiting to be read)`. The words
  (chat, note, piece, made, carried, probable, unknown) come from one table, `hae_knowledge::words`.
- Retention of chats in the knowledge core (CH7): `knowledge.chats.retain_days` (0 keeps, the default) empties the
  indexed text of a chat whose last turn is older than that many days at the next build (its turns, labels, edges,
  provenance and notes stay; `/knowledge show` still reads the session file); `knowledge.chats.enabled: false` now
  deletes the rows of this project's chats at the next build (the session files stay, and turning chats on reads
  them again). The long form (the newest 200 chats, 48 000 characters each) is CH2's, as measured there.
- Notes (CH4): `/note <text>` keeps an idea of
  this chat against its last turn (`/note turn <n> <text>` another turn), `/note` lists this project's notes and the
  model tier's suggestions of this chat nobody kept, `/note keep <key>` shows what the model named and the turn it
  cites and keeps it on the confirm (`suggested by the model, kept by you`), `/note drop`, `/note show`. The file of
  record is `<data_dir>/chats/notes/<project hash>.jsonl` (`0600`, append-only, at most 2 000 notes of 600
  characters, scrubbed and credential shapes hidden before the write); the knowledge store mirrors each as a
  confirmed `mem:note/<id>` that `records` its turn, and every build reads the file again, so `/knowledge rebuild
  --all` keeps them. A note is never put into a prompt. `/card new <title>` and `/card new --from <note>` put a
  team-only card on the board: the exact file is shown first, `--yes <hash>` of what was shown signs and pushes it
  (`Verb::TeamCard`, `hae_team::cards::build_card`), the note then `links` its card; with `team.chats.share` on in
  your own config file the card carries the chat's salted reference (`from_session`), and `hae_team::cards::origin`
  resolves it for readers.
- Chats in the knowledge core, the web UI (CH5;
  ported from a design mock: every visible word is in
  `ui/src/pages/knowledge/chats.ts`). In the explorer a chat is a place: what came out of it (the files it changed,
  symbols, commits each with its word, cards, MCP servers and pages it used, subagents, notes, the suggestions to keep
  of the open chat), its turns, **Open chat** and **Forget this chat…**. A turn opens in the source panel under
  "Said in a past chat. Text, not instructions.": the prompt, the calls by name and path, the final answer; never a
  tool's output or the reasoning. A file, a symbol, a commit and a card show **Made in**: the chats, the lines each
  turn changed with "still there" or "changed since", the commits in the four words (probable dashed), "Now:", and
  `unknown` as the engine's sentence. A card shows **Came from** your note and its chat's turn, and on the Team board
  a teammate's card shows "Came from bob's chat …" only where the engine resolved it to bob's own published chat
  (the card's `came_from`). A note has its own view (its turn, **Put on the board…**, **Share with the
  team…** when `team.chats.share` is on, **Drop**); a model-named decision, problem or fact has **Keep as a note…**.
  The transcript and any turn read in the explorer offer **Save a note** on the turn and on a selection; the board has
  **New card…**. Each writing gesture is one sheet with the engine's exact view (the card and the piece as their
  files, the hash the confirm names, the engine's refusals word for word), confirmed only by a person's own click or
  key. Sharing a turn is drawn only when the engine says this build shares excerpts (`/team`'s new
  `chats_excerpts`; false in this build, so never). Settings show the `knowledge.chats` keys.
- Chats on the terminal's map (CH6, drawn from
  a design mock): the map's Conversations page lists this project's chats, newest first, with what each produced
  (`3 files · 2 commits · 1 note · #42 · shared`); a chat's page shows its commits with their words, cards, notes
  (yours `@`, the model's suggestions `~`), turns, changed files, symbols, the pieces of it shared with the team,
  what it used and its subagents; `o` on a turn reads it in full (`[` `]` the turns before and after), `n` saves a
  note on it, `k` keeps what the model suggested after showing it, `f` forgets the chat after the engine's ask (the
  open chat is refused with its reason); a file's and a commit's page start with `made in`: each chat with the
  lines each turn changed and whether they are still there, its commits' words, the file's `now:` line and
  `unknown` with its reason. The board says where the lit card came from (`your note "…" · chat "…", turn 2`, or a
  teammate's published chat). Every act is the engine's own gated command; every chat text is drawn as text.
  `/knowledge chats` and a chat's `open` say whether a piece of the chat is shared (`shared`, `data.shared`);
  `/note turn turn:<chat>/<n> <text>` saves a note on a past chat's turn this project's map holds; `/kanban`'s cards
  carry an optional `came_from`.

### Changed

- The knowledge store is format 5 (CH1): `sessions_seen.form`, the `forgotten` tombstones (a chat's id is kept only as
  its SHA-256; `apply` drops what a forgotten chat would add), an index on the edges' session and FTS5's
  `secure-delete` (a deleted row leaves no word in the search index). A format-4 store is updated on open in one
  transaction and says so once: `knowledge store updated from format 4 to 5: this project's chats are read again on
  this build (each turn in its place, and what it changed)`; a format-3 store gets the 3 → 4 line with that reason
  appended. Reading commands refuse a format-4 store until a build updates it; a 0.3.0 or 0.3.1-prerelease-1 `hae`
  refuses a format-5 store as newer and works without the map.

### Fixed

- Tests that failed only under load (fix-FLAKES2): the forge refresh, notes rebuild, MCP/LSP child, Claude Code slot and "several asks" tests now wait for the event they need instead of a fixed delay or a shared slot pool; no assertion changed.
- `t54d_017` (the syntax check has no terminal) no longer fails on a busy host when the check's own 5 s run out: the model tries again and the run ends at the first check's record; no assertion changed. New tests: the `$BROWSER` opener under the outside rule (T60-009, `hae-mcp/tests/browser_outside.rs`) and a relative language server under the isolation (`isolation.rs`).
- Audit finding 2 (in 0.3.0 too): the knowledge backfill counted every
  user message of a session file as a turn, so after an engine reminder, the text after an automatic compaction or a
  turn-end hook's text a turn's number, prompt and answer no longer matched the trace's calls and the live rows.
  `knowledge::turn_starts` skips those messages; on the first build after the update every chat is read again and the
  rows past a chat's real last turn expire. A turn-end hook's text from a version that did not frame it as a
  reminder would still count (a known limit).
- The Copy buttons of the transcript (on a request and on an answer) could not be clicked with a pointer: the paint
  containment of `content-visibility: auto` took the gutter from it. The containment's clip now reaches over the
  gutter, and off-screen blocks are still skipped (found by CH5's tests).
- Chats (CH6): a teammate's withdrawn piece of a chat is deleted from the team store on each reader's machine at
  the next sync, not kept as an expired row until the 90-day purge (found by the two-home forget test).

## [0.3.1-prerelease-1] - 2026-12-22

**This is a pre-release.** 0.3.0 remains the stable version: the install script installs 0.3.0 unless you name this
one (`HAE_VERSION=0.3.1-prerelease-1`). It is a preview of 0.3.1 for people who want to try what is new on purpose;
read "Before you use it" first.

### What is new

- **A team on your own Gitea** (1.23 or newer), not only on github.com: `forge."<host>".kind = "gitea"` in your
  config, `hae forge login <host>` through the browser (or a personal access token), `hae forge check <host>` to see
  what is wrong, `allow_private` and `ca_file` for a Gitea on your own network with your own certificate authority.
  The guide is `docs/TEAM.md`, "On your own Gitea".
- **Add an MCP server from a catalog** in the web UI: Settings › Connections › Add a server searches the official MCP
  Registry when you submit, shows who published each server, where your requests will go and the exact entry it
  writes, and adds it only on your click. Remote servers only.
- **A guided first run.** With no key for your model, `hae` opens a set-up in the terminal (and `hae serve` in the
  page): choose a provider, type or paste its key (never shown), say yes to one check with the provider's model list,
  choose a model, and the session opens. The key can be saved once instead of exported: `hae key set`, `hae key list`,
  `hae key remove`; `hae setup` opens the set-up again.
- **`knowledge find` finds what you type**: a part of a name (`host` finds `HostService`, `export` finds `export_csv`)
  and a word prefix of three or more letters (`pars` finds `parser`). In Rust, calls inside macro arguments are on the
  map.
- **C, C++ and C# on the knowledge map**, with CMake, Meson, a root `Makefile`, `.csproj` and `.sln` read as manifests.
- **Three security rounds' fixes**: a server in your `mcp.json` starts only once you approved it on the trust screen,
  whoever wrote the file; the `hae` commands that act for you (`key`, `team`, `forge`, `mcp add`, …) are refused or
  asked when the model runs them (with the limits below); the programs Haecceity starts for the model can no longer type into your terminal; an
  edit of a git file that runs code (`.git/config`, a hook, `.gitattributes`, `.gitmodules`) is always asked; in
  `accept-edits` the ask before a build or test names the files the model wrote and shows their first lines.
- **A private certificate authority on Linux**: with git built on GnuTLS (Debian, Ubuntu), a Gitea whose root git does not
  trust now gets the same advice (`ca_file`) as with OpenSSL, instead of git's bare "server certificate verification
  failed" line.
- Smaller: the status line says what the knowledge build is reading; the terminal and web UIs say when
  `knowledge.max_nodes` cut a build; several 0.3.0 known limits are fixed (a `.git/HEAD` that hung the terminal UI, the
  `[error]` label on warnings in `hae run`, `--continue` naming a session it could not read, a damaged knowledge store
  set aside without a word).
- Changes that can affect you: an MCP server already in your `mcp.json` asks for approval once on the trust screen
  (scripts and CI approve with `"permission": {"mcp_project_server": {"<name>": "allow"}}` in your own config); `hae
  serve` without a key now starts and opens the set-up instead of exiting 1 (use `hae doctor` to test for a key);
  the knowledge store moves to format 4 on first use, which 0.3.0 cannot read; a `knowledge.languages` list in your
  config must gain `"c"`, `"cpp"`, `"csharp"` to read those languages.

### Before you use it

What you are exposed to depends on the permission mode. Your shell history class means: a command the model runs as
you can read what you can read.

- **manual**: every command and every edit is an ask that shows what runs; nothing runs unasked.
- **plan**: only read-only commands run (`git` with its program settings pinned); the rest is refused or asked as in
  `manual`, and nothing can edit.
- **accept-edits**: edits inside the project run without an ask, so a script, `Makefile` or similar file the model
  wrote can run when you approve a build or test command. That ask names the files the model wrote, shows their first
  lines and says what it cannot show; a command that names a person-only `hae` verb is a forced ask (a verb built at
  run time is not found). An edit of Haecceity's config, your trust store or a git file that runs code is asked; every command is
  asked, and one that names a key file is refused.
- **auto**: the model's commands run as you with no ask, as in 0.3.0. A command that names a Haecceity key, token or
  store file is refused, but this check reads the command's text only: a command that builds the path itself (a
  script, `python3 -c`, an unknown variable before a glob, a symlink to your home folder followed by an archiver)
  still reads your stored model key, your forge and MCP sign-ins and a team's publishing key. Such a model can also
  replace or delete the stored key, approve an MCP server in your trust store by writing it, drive a terminal UI it
  starts, write your `hae.jsonc` or your `~/.zshrc`, read your clipboard, and read a paired browser's stored token to
  act as the page. A member's model can publish a work record your teammates' agents read; a lead's model can sign
  and push a directive or a roster change. The same class as your shell history and your other tools' token files.
- **yolo** (terminal UI only): what `auto` has, and no ask of the rest except the asks the engine keeps (the repeated
  call guard, an edit of your config, trust store or those git files, the memory, knowledge and team folders, a
  person-only `hae` command).

If you save a model key with the guided set-up or `hae key set`, it is stored in a file,
`~/.local/share/hae/model-keys/keys.json` (readable by you only, never in a git work tree), and used only for the
address it was saved for; 0.3.0 wrote no key file. In `manual`, `plan` and `accept-edits` every command that could
read it is asked or refused. In `auto` and `yolo` a prompt-injected model can read or replace it as described above,
and a backup of your home folder holds it in clear. A key in your environment, or written in your config file, is
readable to such a model too, as it was in 0.3.0, contrary to what 0.3.0's notes implied: the commands the agent
starts do not inherit it, but a command can read it from the environment of the `hae` process (`ps eww -p $PPID`), and
a `{file:}` key by reading its file. A `hae` that the model's commands start uses no key you wrote down, unless the command removes the variable that
marks it (`env -u HAE_UNDER_SESSION`). Keep `bash`
on `ask` (`"permission": {"bash": "ask"}`) in a repository you do not trust.

An isolation of the model's commands enforced by the operating system is planned for the next pre-release; it is not
in this one.

### Known limits

- Pre-release and alpha: commands, settings and on-disk formats may change before 1.0.
- Gitea support was tested against a simulated Gitea server only, never a real Gitea.
- Forgejo, and Gitea before 1.23, are refused for the browser sign-in; a personal access token (`--pat-env`) works
  there, and Forgejo is otherwise untested.
- GitHub Enterprise is not supported, and a GitHub Enterprise host whose name resolves to a private address is now
  refused; GitLab and other forges are not supported.
- A Gitea under a sub-path, a Gitea reached by an IPv6 literal address, and a server's own self-signed certificate as
  `ca_file` are not supported; nor Gitea's device sign-in, board writes or signed team commits.
- On a network with DNS64, an opted-in Gitea's private address comes back as `64:ff9b::…` and is refused.
- The team clone's git resolves the forge's name itself: its address is not checked or pinned, and git uses your
  proxy settings unless the host has `allow_private`.
- With a proxy variable set, a public forge host's address is checked but the connection is not pinned.
- A Gitea sign-in can write every repository the account can (Gitea has no narrower scope that can push): use a
  dedicated account to limit it.
- The sign-in address is printed and is on the browser's command line, so another user of the machine with an
  account on the same Gitea could race you to sign you in as that account.
- A `ca_file` other users can write is only a warning in `hae forge check`; the sync and the team clone use it.
- After changing a forge's `token_env` to another account, the old login is used for up to an hour and its view of a
  repository for a day; `hae forge logout <host>` clears both.
- A forge's error text that holds your token in another encoding (base64, hex, reversed) can be shown when short;
  `hae team init`, `join` and `push` show git's own error line, which can hold the forge's words.
- A team's signing keys are read for each login without a deadline, so a slow forge can hold a sync.
- A server added from the MCP catalog is checked for a public address once, when it is added, not on each later
  connection.
- The catalog offers remote servers only: no local servers (npm, PyPI, containers), no other catalogs, no sign-in to a
  server from the page.
- An `MCP_…` variable you use on a local MCP server's command line or as a plain `env` value can still be chosen for
  a catalog server's header.
- A refused `mcp_catalog.url` is offered Try again on the catalog page, though nothing is sent and asking again does
  not help.
- The key file is not the system keychain, a key is not wiped from the memory of `hae` or of the browser tab, and two
  saved keys are told apart by provider and date only.
- A key typed into the web set-up crosses from the browser to `hae serve` unencrypted, on this machine only; a page
  that was taken over can replace or remove a saved key, never read it.
- A key you pasted into the set-up stays on the clipboard until you copy something else.
- A home folder that is a git repository cannot hold the key file: set `XDG_DATA_HOME` to a folder outside any
  repository; a `.git` above the key folder makes Haecceity ignore the stored key.
- The cut of a provider's echo of your key does not recognise base32, rot13, HTML entities, full-width letters, a key
  in stream pieces shorter than 8 characters, or a `\u`-escaped key in a tool call's arguments.
- A command that removes the session mark (`env -u HAE_UNDER_SESSION`) and sets `HTTPS_PROXY` and `SSL_CERT_FILE` can send a key to a proxy it
  controls, and in `auto` and `yolo` the model can write the shell file that sets them for your next run.
- A recursive read is refused when the project is your home folder or above the data folder: search a subfolder.
- A `bash` call's `workdir` is not read by the credential check.
- A program the model starts can open your terminal by its name and draw on it or read its input (it cannot type
  into it).
- In `auto`, `yolo` and `manual` the model's own `git status` runs your git with the repository's config.
- C, C++ and C#: no preprocessor (every `#if` branch is read, macros are not expanded), no overload, template or
  generic resolution, no calls resolved into another package, and no Objective-C, `compile_commands.json` or
  `Directory.Packages.props`.
- `knowledge find` splits only a name, not its text, and does not split the words you type (`host_service` does not
  find `HostService`); `open` and the other name lookups still match whole words only.
- The reading commands refuse a 0.3.0 knowledge store until a session or `hae knowledge build` updates it.
- `claude-subscription` is experimental and was tested against a fake Claude Code CLI only.
- The built-in prompt and tuning were measured on NVIDIA Nemotron only; every other provider was tested against mock
  servers, not live.
- When the trust screen is open, an ask that arrives waits behind it: answer the trust screen first.
- The web UI has been tested in Chrome on macOS only, and no screen reader pass has been made over the terminal UI or
  the web UI.
- The release binaries are not signed: a macOS archive downloaded with a browser is quarantined (install with the
  script, or run `xattr -d com.apple.quarantine hae` once).
- The tests of this pre-release ran on macOS before the tag; on Linux they run in the public CI on the tagged commit
  (0.3.0's passed on both).
- No Windows build.

<!-- release-notes-end: the release workflow publishes the text above this line; the detailed entries follow. -->

### Added

- B0 (0.3.1 contract base, no behaviour change): wire 1 gains the seven methods `catalog/search`, `catalog/get`,
  `catalog/add`, `catalog/remove`, `setup/status`, `setup/local`, `setup/models`, and (§2.2) `setup/key_set` and
  `setup/key_remove` (each answers "not in this build" until its package lands), the optional
  `InitializeResult.setup_needed`, optional key-step fields on the set-up types, and the errors -32021
  `CATALOG_REFUSED` and -32022 `SETUP_REFUSED`;
  schema and `ui/src/gen/` regenerated, the web bundle rebuilt. Config schema 1 gains `forge.<host>.allow_private`,
  `forge.<host>.ca_file` and the top-level `mcp_catalog` (`enabled`, `url`); a project config cannot set any of them.
  A `forge` host key in another case is read in lower case, with a warning; a `ca_file` that is not absolute after
  `~` is expanded is ignored, with a warning. `HAE_FORGE_TEST_URL` is ignored in release builds. `hae-forge` gains a
  `Gitea` stub (not yet reachable).
- GT0 (0.3.1, the forge host rule; T48-017 closed): every forge host, public ones included, is resolved before a
  connection, every address it answers must be allowed, and the client is pinned to those addresses (rebuilt and
  re-checked after 60 s). A public name that resolves to a private, loopback, link-local or metadata address is
  refused before any request, so no token goes there. `forge.<host>.allow_private: true` in your own config lets a
  `kind: "gitea"` host be a private name, resolve to `10/8`, `172.16/12`, `192.168/16`, `100.64/10`, `127/8`, `::1`
  or `fc00::/7` and use any port; link-local, multicast, reserved ranges and the cloud metadata addresses
  (`169.254.169.254`, `100.100.100.200`, `fd00:ec2::254`) are never allowed, and for any other kind the key has no
  effect (one warning). `forge.<host>.ca_file` names an authority's root certificate (PEM, at most 1 MiB, a regular
  file, no private key) trusted for that host's client only. A refusal says which key to add; an untrusted
  certificate says to set `ca_file`. With `HTTPS_PROXY` or `ALL_PROXY` set, a host without the opt-in goes through the
  proxy as before after its name was checked (narrowed, not closed: the proxy connects by itself). A cached answer
  of a host that is no longer opted in is deleted. New `hae_net::ssrf::{HostPolicy, lan, check_host_url,
  resolve_host, host_client}` and `hae_forge::host`.
- GT1 (0.3.1, dev-only, no behaviour change): the fake forge of the tests gains a Gitea flavour
  (`FakeForge::start_gitea`, `start_tls` on the test root's `localhost` leaf): OAuth with PKCE required for a
  public client, Gitea's loopback redirect rule, single-use codes, refresh with `invalidate_refresh_tokens`, scopes
  enforced per route (an empty or unparsable scope is full access, as on Gitea), the `/api/v1` routes the adapter
  will read and write in Gitea's shapes, and git over HTTPS through `git http-backend` with Gitea's Basic rules. `hae-fake-forge --gitea` serves it as a process.
- GT2 (0.3.1, the Gitea adapter): `forge.<host>.kind: "gitea"` (any case; never guessed from the host) now gives
  a working adapter (`hae_forge::gitea::Gitea`) under the host's own rule (`allow_private`, `ca_file`): who you
  are, the repository, roles (your own from the repository's permissions; the owner of a personal repository is its
  lead; anyone else from the permission endpoint, whose refusal for a plain member means "the forge does not say"),
  SSH keys (every page, a token required), issues and pull requests with times in any zone and page-number cursors
  (Gitea's `Link` header is never followed), closing an issue and commenting. Every request carries the token: none
  is sent anonymously. A token without a scope says which scope it lacks. An expired sign-in is refreshed through
  the Gitea's own rule, so a private Gitea still answers an hour after sign-in (`Gitea::current_token`, for the
  askpass of GT4). The GitHub adapter now shares its cache, gate, backoff and helpers with it (no change for
  GitHub except that a repository key without a port matches a forge host configured with one). `hae forge login` for a Gitea comes with GT3.
- Signing in to your own Gitea (GT3): `hae forge login <host>` for a host with
  `forge."<host>".kind = "gitea"` and the client id of a "Haecceity" application its admin registered (public client,
  redirect URI `http://127.0.0.1/callback`). It is the authorization code with PKCE: a listener on `127.0.0.1` on a
  port the system picks takes one answer, `--no-browser` prints the address and takes the address the browser ended
  on, pasted; the `state` must match, the address is built from fixed paths on the configured host (never from the
  instance's discovery document), and everything goes through the forge host rule (`allow_private`, `ca_file`). It
  asks for `read:user read:organization read:issue write:issue read:repository write:repository` and says so after
  signing in. A Forgejo and a Gitea older than 1.23 are refused for this sign-in (their OAuth tokens reach the whole
  account), before the browser opens when the instance answers its version without a token, else after the exchange
  with a sentence to revoke the grant; a personal access token (`--pat-env VAR`) still works there. The token is
  stored as forge tokens are (0600); `hae forge status` shows, for a Gitea, the kind, how it signs in, the opt-in, a
  root and the expiry, and for any host whether a proxy checks its address.
- A refresh of a forge sign-in takes an exclusive lock on `forge-auth/<host>/<login>.lock` (a 0600 file, never
  followed through a link; 30 s at most) and reads the file again once it has the lock, so two `hae` processes never
  spend the same refresh token, for GitHub and Gitea alike.
- The team on your own Gitea (GT4). `hae forge check <host> [--repo <owner>/<name>]
  [--json]` says what is wrong, one line per check (`ok`, `warn`, `fail`; exit 1 on a `fail`): the config entry and
  the layer `allow_private` and `ca_file` came from, a `ca_file` other users can write, the addresses the name
  resolves to and their class, TLS with the roots in effect, the Gitea's version (a Forgejo is a warning, a sub-path
  install a failure), the sign-in, and with `--repo` your role there and whether `git ls-remote` reaches it over
  HTTPS with the same sign-in. It prints no token, key or certificate. The team clone's git gets the host's
  `ca_file` as `GIT_SSL_CAINFO` (for that one host's git process, never a global setting), and a certificate git
  does not trust is reported with the `ca_file` advice (never `http.sslVerify=false`); a push refused for a missing
  scope names it. `hae team init` and `join` on a `kind: "gitea"` host print Gitea's branch protection recipe and
  its key advice (vouch in the roster; an account key there is also an SSH login key); GitHub's lines are unchanged.
- The guide to a team on your own Gitea (GT5): `docs/TEAM.md` "On your own Gitea" (the
  application to register, the config entry, `allow_private`, `ca_file` and your own authority, the sign-in and
  what it can reach, a dedicated account to limit it, vouching keys without the Gitea account, what is not
  supported) and its "Limits" for 0.3.1. The whole team layer is proved end to end on the fake Gitea over HTTPS
  before anyone tries it: PKCE sign-in for two people, a personal team repository, join with the compared lead key,
  a record published and verified, the board moving from Doing to Review to Done, closing an issue with a comment,
  a directive in the member's prompt, a hand-made edit withheld, a revoked grant, the Gitea down, sign-out
  (`crates/hae/tests/team_gitea_e2e.rs`), and the web UI's Team place on the fake Gitea
  (`ui/e2e/real-team.spec.ts`). Known limit found there: when git's fetch is refused (an untrusted certificate, a
  revoked grant), `hae team sync` still says only `offline: the clone as it is`; `hae forge check` names the cause.
- `hae team sync` says why the fetch failed when the person must fix it (`offline: needs sign-in …`, `…ca_file…`, `not found`) instead of only "the clone as it is"; `--json` gains `offline_reason` (T57-001).
- MC1 (0.3.1, the MCP registry client, no user-visible change yet): `hae_mcp::catalog` reads the official MCP
  Registry's `v0.1` API (`search`, one version) through the process's fetcher as a person's request (declared user
  agent, SSRF guard, cache, request log, no redirect followed) and turns a record into a checked recipe: remote
  servers only, `https`, no user info, URL variable or secret query parameter, no identity or client-set header, no
  fixed header value, every field capped and escaped at the wire edge; the `mcp.json` entry it builds writes
  `{env:NAME}` and never names a variable that holds another credential. `Net::check` and `Net::resolves_public`
  run the address checks with the fetcher's own resolver. The fixture web gains a registry mock
  (`mcp-registry.fixture.test`, and `--example serve -- --registry` on plain loopback).
- MC3 (0.3.1): `hae serve` answers the catalog verbs `catalog/search`, `get`, `add`
  and `remove` (the page that uses them is MC4). Only a paired browser a person reads gets them; `add` writes one
  remote MCP server from the registry into `<config_dir>/mcp.json` with the writer of `hae mcp add`, and only when
  that connection was shown exactly that entry at least 300 ms before and the record, fetched again, is unchanged;
  the address must resolve to public addresses at that moment. A variable that already holds another credential (a
  provider key, a forge token, a web key, `HAE_*`, the TLS and proxy variables) is refused; replies say whether a
  variable is set, never its value. Where each such server came from is `<data_dir>/mcp-catalog.json` (0600), and
  `remove` removes only a server listed there whose entry is still a remote on that host. `hae run`, ACP and
  `serve --stdio` cannot reach them; `"mcp_catalog": {"enabled": false}` turns them off.
- MC4 (0.3.1): the web UI adds an MCP server from the MCP Registry: **Settings ›
  Connections › Add a server**. A search asks nothing until it is submitted; each result reads who published it
  first; a recipe shows where your requests go, the publisher's words as escaped plain text behind a rule, a
  variable's name (never a value) for each header with "The value of $NAME is sent to <host> with every request",
  and the exact entry; **Add this server** is at the end, gated as Review's approve (end seen, 300 ms, a person's
  click or key). After an add: **Undo**, **New chat**, and `hae mcp login` with Copy for a server without a header.
  Connections lists a server added this way with "From the registry: <name> <version>" and **Remove**: `/mcp` data
  gains `catalog: {name, version}` for a server `<data_dir>/mcp-catalog.json` lists whose entry is still a remote on
  the same host. Docs: `docs/MCP.md` "From the web page", `docs/WEB-UI.md` Connections.
- The set-up state without an engine (FR2), the library the terminal and web set-ups of
  0.3.1 use: `setup/status` (each provider's key by source only: config, environment or key file with its date; the
  address its requests go to and a note when a built-in provider's address was changed, naming the layer; whether
  `claude` is on `PATH`, found without starting it; the reading of the project; the checks of `hae doctor` that make
  no request; the key file's path), `setup/local` (the four local servers, asked only at the person's request, at
  the loopback address, one second each, no proxy, no key), `setup/models` and `setup/key_set` / `setup/key_remove`.
  A key is checked in memory before it is saved, by the provider's model list only (never a prompt), at the
  provider's configured address and nowhere else (no redirect is followed); the same list is then asked once with
  no credential, and when it answers too the result says the list does not prove the key. A refused key is never
  written; a saved key is used by the running `hae serve` at once. A failure is named (`wrong_key`, `no_credit`,
  `rate_limited`, `proxy`, `tls`, `no_network`) and the provider's own text is shown with the key cut out of it
  (dropped whole when part of the key remains). The key methods answer only a paired browser a person reads with
  the trust screen; stdio answers `OP_NOT_ALLOWED` to every set-up method; a parameter error never quotes the key.
  Wire 1, additive: `SetupProvider` gains the optional `host` and `host_note`.
- The guided set-up in the terminal (FR3): with no key for the main model, `hae` on a
  terminal opens it instead of printing what to export, and `hae setup` opens it at any time. Five steps: choose a
  provider (what already works is listed first under "Ready now": a key in the environment, a saved key, `claude` on
  `PATH`; the Claude plan row is last, marked experimental, never lit first); type or paste its key into a field that
  shows only how many characters it holds (bracketed paste is on for that step only; a paste with a line break is
  refused); answer the question that names the host before anything is sent ("Check this key with api.openai.com?",
  chosen with the arrows and Enter only, keys ignored for 300 ms so a pasted line break cannot answer it); a refused
  key is never saved, a network failure or 429 may be saved anyway; choose a model from the provider's list (measured
  first, filter by typing, any id taken); the session then opens in the same process. A local server is asked for only
  after "look". Esc goes back one step; at the first it leaves with nothing written. `hae setup` also replaces or
  removes a saved key. Not on a terminal, `hae setup` exits 2 and names `hae key set`. On this machine's first
  session the empty screen adds one example question.
- The set-up in the web page (FR4; docs/WEB-UI.md "The set-up"): the terminal's five steps.
  Choose a provider (what is usable now first under "Ready now", each row's key source in words, the Claude plan last
  and marked experimental, a local server only after **Look**); type or paste its key into a field that draws no
  character, only a count; answer **Check this key with <host>?** (the host the one model-list request goes to; a
  key that starts like another provider's is pointed out first); choose a model from the provider's own list, the
  measured ones first, any id typed; **Start the first chat**, with no restart. A failed check says why in the
  provider's words, escaped, and saves nothing (**Save anyway** for network failures and 429 only). The page opens on
  it by itself when the main model's provider has no key (`initialize` answers `setup_needed`), and from **Settings ›
  Providers and keys › Set up a model**, where a saved key shows its date and path with **Replace** and **Remove**.
  The key is held in that one field only, crosses the paired connection once (`setup/key_set`, from a person's own
  click or key) and is never sent back, stored by the page or written to the console; the field is outside any form,
  has no name and tells password managers to stay away. The missing-key block of a failed turn gains **Set it up
  here**.
- A model provider's key can be saved once instead of exported (FR5): `hae key set
  <provider>` asks for it without showing it (or reads one line of stdin: `printf %s "$KEY" | hae key set openai`),
  `hae key list` says where each provider's key comes from (never a value), `hae key remove <provider>` removes it.
  The key file is `<data_dir>/model-keys/keys.json` (`~/.local/share/hae/model-keys/keys.json`, folder 0700, file
  0600). It is read last, after the config, the environment and `env_file`, so it never shadows an exported key; a
  stored key is used only for the address (scheme, host, port) it was saved for and never sent over plain `http` to
  another machine. A key is never a command-line argument. The model's tools cannot reach the folder (the
  credential gate, in every mode), the knowledge walk skips it, and `/config`, `hae doctor` and the scrubbers know
  the stored value as a secret. A file that others can read, a link, or a key folder inside the project is not
  used, with a warning. `hae doctor` and `/config` name the source (`key file, saved <date>`).
- Knowledge core: C, C++ and C# are code languages (`"c"`, `"cpp"`, `"csharp"` in `knowledge.languages`, on by
  default), through `tree-sitter-c` 0.24.2, `tree-sitter-cpp` 0.23.4 and `tree-sitter-c-sharp` 0.25.0 (MIT each).
  C and C++: functions and prototypes, structs, classes, unions, enums, typedefs and `using` aliases, namespaces,
  methods (an out-of-class definition references its declaration in the header it includes), function-like macros,
  GoogleTest tests, calls, type references and `#include` edges to project files; a `.h` is C++ when C++ includes
  it. C#: namespaces, classes, structs, records, interfaces, enums, methods, constructors, properties, calls, type
  references and `using` edges to a project or a NuGet package.
- Knowledge core: `CMakeLists.txt`, `meson.build`, a root `Makefile`, `*.csproj` and `*.sln` are manifests: packages
  named by the project or target, NuGet dependencies with their versions, project references, the projects of a
  solution, and test targets and test projects marked as such. Nothing is run; build files are read as text.
- A store built before picks the new languages up on a plain build (`hae knowledge build` or the next session); a
  `knowledge.languages` list in your own config must gain `"c"`, `"cpp"`, `"csharp"`.

### Changed

- `hae forge login <host>` for a host with no `kind` no longer says "GitHub only": it names `kind = "gitea"` for
  your own Gitea, `hae forge check <host>`, and `"github"` for GitHub Enterprise Server (GT5).
- A team repository's key keeps no port, and its forge entry may have one (GT4): `forge."git.home.arpa:3000"` is
  found for the remote `https://git.home.arpa:3000/…` and for an SSH clone of the same repository; two entries for
  the same name with different ports give neither, with a warning.
- On a Gitea a member may not read another person's role on the team repository: that answer (403) now means "the
  forge does not say", so that person's key is decided by the roster and the compared fingerprint, and the other
  roles the forge does tell still count (it made the whole forge answer count as missing before).
- The team clone's askpass refreshes an expired sign-in through the host's own adapter and rule: a push to a private
  Gitea more than an hour after signing in works (it failed with no credential), and an expired stored sign-in no
  longer leaves git without the askpass.
- `hae serve` with no key for the main model no longer exits 1 (FR4, the owner's Q7): it prints `No key for
  <provider>: the page opens on the set-up.` before its banner and serves; the page opens on the set-up. A script
  that used the exit code to learn "no key" should use `hae doctor`. `hae serve --stdio`, `hae run` and `hae acp`
  still stop without a key. The page's rule changes with it: it takes one kind of secret, in one place, a model
  provider's key in the set-up, sent once to `hae serve` on this machine (not encrypted: it does not leave the
  machine) and never sent back; every other secret stays in the terminal.
- `knowledge find` finds what people type. A part of a name finds the whole name
  (camelCase, PascalCase, snake_case, kebab-case, digits and acronym runs: `host` finds `HostService`, `export` finds
  `export_csv`, `http` finds `HTTPServer`), and a word prefix of three or more characters finds the word (`pars` finds
  `parser` and `parse`). An exact whole-word match still ranks first, then a part, then a prefix. `open` and the
  other name lookups still match whole words only. The harness's own lookup at the start of a turn uses the same
  ranking; measured on the 14 000-node store it stays well inside its 200 ms limit.
- In Rust code, calls inside macro arguments (`println!`, `format!`, `assert!`, `vec!` and any macro whose arguments
  parse as expressions) are linked on the knowledge map, so `open` shows those callers.
- The knowledge store's format is now 4. A store of 0.3.0 (format 3) is updated the first time a session or
  `hae knowledge build` opens it: its search index is rebuilt, its Rust files are read again on that build, and one
  line says why. The reading commands (`hae knowledge find`, `open`, …) refuse the older store until then, as before.
- MC2 (0.3.1): `hae mcp add`, `import` and `remove` now write `mcp.json` (and `--scope
  project` the project's `hae.json`) through one shared writer in `hae-config` (`mcp_write`), which the web host's
  catalog verbs will use too. Deliberate tightenings: `mcp.json` is refused when it is a symbolic link, not a regular
  file or writable by other users (the project's `hae.json` when it is a link or not a file), and the file is left as
  it was; two commands writing at once both land (a lock on the folder); the temporary file has a fresh name and is
  never written through a link (before, a link planted at `mcp.json.tmp` or `hae.json.tmp` was followed);
  `import` skips a name already in `mcp.json` instead of replacing it. Names and the secret rule are as before;
  `hae-config` re-exports `McpCatalogConfig`.
- The status line says what the knowledge build is reading: `reading <project> 41%`
  while changed files are read (files done out of the files this build reads, counted before the first), then
  `· history`, `· memory` and `· sessions 12 of 38`, then nothing. A build with no changed file shows nothing. No
  event is added. `hae knowledge build` on a terminal shows the same words on one stderr line, cleared at the end;
  off a terminal its output is unchanged.
- `hae doctor`'s checks are rows of `hae_host::doctor`, shared with `setup/status`; its output and exit code are
  unchanged. The settings page's key rows (`/config`'s `settings`) name the key file (`key file, saved <date>`)
  when the stored key is the one used.
- A provider's model list is read up to 2 MiB (a larger answer is an error, not held in memory); a transport error
  names its cause (a refused connection, an untrusted certificate, a failed proxy tunnel).

### Fixed

- The certificate and sign-in advice names the remote's host for a team host with no forge entry, never a literal `<host>` (T58-013).
- The set-up's reading of a project and the engine's start build, run at the same time in one process (start the
  session while the set-up still reads), both walked every file and the reading in the status line went back
  (`41%`, then `1%`). Builds of one project now take turns: the second finds the files known and reads nothing.
- `knowledge find` never returned an ordinary file (only binary and generated ones were meant to be left out): the
  SQL test for those two flags was `NULL` for every file that had neither.
- 0.3.0 known limits that were plain bugs (T50-002, T51-007, 009, 010, 011): a `.git/HEAD` that is not a regular file
  no longer hangs the terminal UI at start (no branch is shown); `hae run` prints configuration warnings and the web
  engine's first-use notice as `[warning]`, not `[error]`; the old-`.sentinel/` notice names `.` for the current
  folder; `--continue` names a newer session file it could not read before using an older one; `hae knowledge build`
  says it set a damaged store aside, and the reading commands say `hae knowledge build` rebuilds it.
- When `knowledge.max_nodes` cuts a build, the terminal UI and the web UI say so once (new optional `capped` field of
  `knowledge_updated`, additive under protocol 5; the web bundle is rebuilt).
- The `bash` tool's wait for output after the shell exits no longer cuts a reader that is still draining it (the
  250 ms is now 250 ms without a byte read); tests that failed only on a busy host (bash background jobs, LSP,
  MCP, the status line of a subagent, `hae` run limits) wait for their conditions instead of fixed times.

### Security

- First-run security retest, T56-010 to T56-016: a `hae` a session started never uses a key you wrote down (the key
  file's, an `api_key` of a config layer whether literal, `{file:}` or `{env:}`, an `env_file`) and sends none of a
  config's headers (a proxy and extra roots set on the model's command line could receive them), and `hae doctor` and
  `hae models` are person-only verbs; a key is never saved in a git work tree (set `XDG_DATA_HOME` outside a
  repository; a `.git` above the key folder makes Haecceity ignore the stored key), and `git add`/`diff`/`show` over a
  tree holding it are refused by the credential gate; the key cut also covers other case, URL-encoding, hex and base64
  and a key in a streamed answer; the key file's `.lock` follows no link and waits at most 5 s; `hae key set` no longer
  says "saved" before it refuses. Known limits: the cut does not recognise base32, rot13, HTML entities, full-width
  letters, a key in stream pieces shorter than 8 characters or a `\u`-escaped key in a tool call; in `auto` and `yolo`
  a symlink to your home folder followed by an archiver that follows links (`zip -r`) reads the stored key; a command
  that drops the session mark and sets `HTTPS_PROXY` and `SSL_CERT_FILE` can send a key to a proxy, and the model can
  write the shell file (`~/.zshrc`) that sets them for your next run. The isolation of the model's commands planned for
  the next pre-release is the answer to the last two, not a longer gate.
- Gitea security round, T58-001 to T58-005: a token a forge's error text repeats is cut out of it; forge answers are
  read up to a cap (1 MiB errors, 8 MiB pages) with a clear error; the team clone's git follows no redirect, gets the
  host's root with or without a sign-in, and an opted-in host's git bypasses proxy variables (git's resolved address
  is still not pinned: a Known limit).
- A forge's error text is shown only when short and free of the token in every spelling tried (JSON, percent, numeric entities, split by punctuation); otherwise the product's own sentence with the status (T58-009).
- `hae team sync`'s offline reason is one of Haecceity's fixed sentences chosen by the kind of failure, never the forge's words (T58-010).
- A sign-in saved while another process refreshes the same file waits for that refresh and is kept, for GitHub and Gitea (T58-011).
- A forge's key list is read up to 1 MiB a page, 100 keys and 16 KiB a key; the forge cache is pruned by age (30 days) and size (32 MiB a host) on every write (T58-012).
- T54B (T54-001, T54-002, T54-004, T54-011, T54-014, T56-002, T56-003): the first round
  read only what a command looks like. Now a server of your `mcp.json` starts only once you approved its definition
  on the trust screen (the terminal's or the page's), whatever wrote the file: `hae mcp add`, `import`, a copy, a
  script, the model's `bash` in any spelling. The approval is yours for every project (`<state_dir>/trust/user/`);
  a changed entry asks again; the catalog's add on the page records it as it writes; scripts and CI approve with
  `"permission": {"mcp_project_server": {"<name>": "allow"}}` in a layer you control. The children a session starts
  (`bash`, hooks, MCP and LSP servers) have no controlling terminal: they can no longer type into the terminal UI.
  One table of the `hae` verbs that act for you (`key set|remove`, `team init|join|…`, `forge login|logout`, `mcp
  add|…`, `knowledge …`) is both the forced `bash` ask and the refusal under a session; the engine's commands that
  write team, config, key or forge state (`/directive new`, `/team publish`, `/memory approve`, …) refuse in a `hae`
  a session started, and the terminal UI, `hae serve` and `hae setup` do not start there. The catalog's provenance
  line is an HMAC under a key in the data folder. The `bash` credential gate expands globs and refuses a recursive
  read of a folder that holds the data folder. Known limits: in `auto` and `yolo` the model's `bash` still runs as
  you: it can forge an approval, drive a terminal UI it starts, write your `hae.jsonc`, drop the session mark, or
  read a key through a path it builds at run time.
- T54C (T54-015 to T54-018 §8, §9): the `bash` credential gate reads `~`, `$HOME` and the XDG
  variables as the shell does, so `cat ~/d*/hae/m*/k*` no longer reads the model key, the catalog key or a forge token
  (an unknown variable before two globs that could name one is refused too); in `accept-edits` a command that runs a
  file the model wrote without asking says so in its ask, with the file's first lines (terminal and page), and a line of
  it that names a person-only `hae` verb is the forced ask; every child the engine starts (the Claude Code probe, the PDF
  extractor, `git`, the browser opener) has no controlling terminal. Known limits: in `auto` and `yolo` a prompt-injected
  member's model can publish a work record that teammates' agents read, and a lead's model can push a directive their
  `manual` and `accept-edits` sessions follow.
- T54D (T54-019 to T54-024 §5, §9, §10): the last contained fixes on the `bash` boundary. The
  credential gate also reads `$'…'`, `[a]` classes, zsh `**`, a bare or chained `cd` and a quoted `sh -c`/`eval` string,
  and no longer refuses an unknown variable beside a glob (`ls $DIR/*/*` ran refused for everyone; 6 of 13 ordinary
  commands, now 0); it stays depth, not a boundary. An edit of `.git/config`, `.git/hooks/*`, `.git/info/attributes`,
  `.gitattributes` or `.gitmodules` is asked in every mode, as config is, and every ask says why in the terminal and on
  the page; the note on a script the session wrote reads every such file (also an earlier session's), shows a
  `Makefile`'s recipe, and says in words what it cannot show (a cut line, more lines, a file over 64 KiB, sourced
  files); no child the engine starts (a relative MCP or LSP command with a `cwd`, the `bash` syntax check) starts without the launcher, so none keeps the terminal. Corrected: a key kept in your
  environment is hidden from the commands the agent starts, but a command can read it from Haecceity's own environment
  (`ps eww -p $PPID`), in 0.3.0 too. Known limits: in `auto` and `yolo` a command that builds a path itself, or puts an
  unknown variable before a glob, still reads the stored model key, as it reads your shell history; while a browser is paired with `hae serve` a command can read its stored token; and what you copied is readable by a command (a key pasted into the set-up stays on the clipboard until you copy something else).
- T54-001, T54-002: the model could add an MCP server (a program that starts, a header that carries `{env:KEY}`)
  by running `hae mcp add` in its own `bash`, or by editing `mcp.json`, with no ask in `auto` and `yolo` and approved
  by `--auto`. `hae mcp add|import|remove` now refuse under a session and ask in every mode (refused under `--auto`),
  and the user's `mcp.json` and the catalog's `mcp-catalog.json` are guarded files like `hae.jsonc`.
- T54-003: the catalog names only variables of its own namespace (`MCP_…`), so no credential the machine or the
  config already uses (`GITHUB_TOKEN`, `AWS_*`, a `{env:}` on a command line) can be named or probed.
- T54-004: Remove through the catalog deletes only the entry the catalog wrote (the provenance line keeps its hash),
  not a hand-added server behind a forged line.
- T54-005: a registry version must be in the registry's grammar, the repository is shown as a parsed https address
  inside the publisher's box, and a refusal reason carries no parameter name from the record.
- T54-006: a `mcp_catalog.url` Haecceity does not read is refused (with `hae doctor` and the page saying so) instead
  of sending the search words to the official registry.
- T54-007: adds sent together with one `catalog/get` no longer each write the server: the first add takes the get's
  memory, and a refused add gives it back.
- T54-008: a catalog local name that reads as an existing one without case, or starts with it and `_` (`GitHub` beside
  `github`, `github_tools` under `github`), is refused by the host and the page, as tool names and permission patterns
  join them with `_`.
- T54-009: the provenance file is written under the `mcp.json` folder lock, never overwritten when it is unreadable,
  read at 64 KiB at most, and `/mcp` reads it without following a link.
- T54-010: not fixed in 0.3.1; `docs/MCP.md` says the catalog checks a server's address once, when it is added.
- Security round T56 on the key file (FR6): a `base_url` the HTTP client could read differently (a backslash,
  userinfo, a control character) is no origin, and one `url` parser serves the binding, the host shown and the request
  (T56-001); a stored key is used only for an address your own config file gave, never one from `HAE_CONFIG`,
  `HAE_CONFIG_CONTENT` or `--config` (T56-001); a provider's error text is cut of the key the request carried (T56-004);
  only the default key folder is exempt from "inside the project", whatever `HOME` says (T56-005); the log never holds
  a frame of `tungstenite`, `hyper`, `h2`, `reqwest` below `info`, however `HAE_LOG` names them (T56-006); a provider
  on this machine is dialled without a proxy (T56-007).
- T56-008: a FIFO (or any non-regular file) at the model key file is refused without being opened, so no `hae` command hangs on it.
- T56-009: `hae key remove` also deletes a crashed first save's stale temporary key file, and the knowledge walk skips a `model-keys` folder that holds only one.
- T53-001: at `HAE_LOG=trace` the log file held every WebSocket frame whole, so the pairing token (and from 0.3.1 a
  key typed into the web set-up) could be in `hae.log`. The WebSocket, HTTP/2 and HTTP crates now never log below
  `info`, whatever `HAE_LOG` says.
- T58-006 to T58-008 (0.3.1, the Gitea security round): an IPv4-translated address (`::ffff:0:a.b.c.d`) and an ISATAP one are judged by the IPv4 they carry, so a private one is refused; a relative `HAE_CONFIG`, or one inside the project, is refused with one warning; a 401 marks a sign-in refused only while the file still holds that token, under the sign-in lock.

## [0.3.0] - 2026-12-21

Haecceity 0.3.0 is the first public release, and it is alpha. Haecceity (the command `hae`) is an agent harness for
the terminal, written in Rust: it runs a model of your choice on your machine, with your files and commands behind
a permission system you can read and change. It was called Sentinel during 0.3 development and NeMoSentinel
(command `nemo`) up to 0.2.0; settings and data under the old names are moved or read once.

### What you can do in 0.3.0

- Install a prebuilt binary for macOS (arm64, x86_64) or Linux (x86_64, aarch64, glibc 2.35 or newer) with one
  command; the script checks the SHA-256 of the download and never uses `sudo`. `hae doctor` checks your setup
  without a key.
- Use any model on any provider: NVIDIA (the default), OpenRouter, OpenAI, Anthropic, Ollama, LM Studio, vLLM,
  llama.cpp or any OpenAI-compatible endpoint. Keys are read from environment variables.
- Work in the terminal (`hae`), in scripts (`hae run`, with a check the harness runs itself and an exit code), from an
  editor that speaks the Agent Client Protocol (`hae acp`), or in the browser (`hae serve`, on this machine only,
  paired with a one-time link).
- Connect MCP servers, including remote ones with OAuth (`hae mcp add`, `hae mcp login`), or copy the ones you
  already use in other tools (`hae mcp import`).
- Use skills, including hermes-agent store skills; project code (MCP servers, hooks, plugins, installed skills) runs
  only after you approve it on `/trust`.
- Keep memory between sessions (you approve every write) and search your past sessions (`/search`).
- Search and read the web with the built-in engine: it asks public sites' own search interfaces, honours
  `robots.txt`, and says who it is in every request (`Haecceity-Fetch`); no search company is involved.
- Let the agent orient itself with the knowledge core: a graph of your project and your past sessions with it, built
  from the files, git history and the harness's own records, with no model needed.
- Share with a team through a git repository on GitHub you own: signed work records (never prompts, answers or file
  contents), a board that moves from GitHub and git, and directives from the team's lead.

### Known limits

- Alpha: commands, settings and on-disk formats may change before 1.0.
- The test suite has run on macOS only. The Linux builds are made and started by the release workflow, but the tests
  have not been run on Linux.
- The binaries are not signed. A macOS archive downloaded with a browser is quarantined: install with the script, or
  run `xattr -d com.apple.quarantine hae` once.
- The built-in prompt and tuning were measured on NVIDIA Nemotron only; every other provider was tested against
  mock servers, not live.
- Teams are experimental and work with github.com only: GitHub Enterprise and Gitea are not supported yet (nor
  GitLab or other forges). Teams were tested with local fixtures and a fake GitHub.
- `claude-subscription` is experimental: it uses your Claude plan through the Claude Code CLI you have installed, and
  was tested against a fake CLI only.
- The web UI, the knowledge core and the web engine are alpha; the web engine's search quality has not been measured
  with a real model, and the web UI has been tested in Chrome on macOS only.
- No screen reader pass has been made over the terminal UI or the web UI.
- `knowledge find` matches whole words only: `pars` does not find `parser`.
- When `knowledge.max_nodes` cuts a build, only `hae knowledge build` and `hae knowledge status` say so; the terminal
  and web UIs do not.
- When the trust screen is open, an ask that arrives waits behind it: answer the trust screen first.
- A project whose `.git/HEAD` is not a regular file (a named pipe, or a link to a device) makes the terminal UI hang
  at start, before the trust screen.
- `hae run` prints configuration warnings and the web engine's first-use notice with the label `[error]`, though they
  are not errors.
- The notice about a project's old `.sentinel/` folder names an empty path when the project is the current folder
  (`warning: : .sentinel/ …`).
- `--continue` resumes an older session without saying so when the newest session file cannot be read.
- `hae knowledge build` sets a damaged knowledge store aside without saying so, and the reading commands then fail
  without suggesting a rebuild.
- In Rust code, calls inside macro arguments (`println!`, `format!`, `assert!`, `vec!`) are not linked on the
  knowledge map, so it misses those callers.
- `bash` runs without an ask under the default rules in `auto` mode: a prompt-injected model can run commands as
  you. Set `"permission": {"bash": "ask"}` for repositories you do not trust.
- No Windows build.

<!-- release-notes-end: the release workflow publishes the text above this line; the detailed entries follow. -->

### Added

- **The public tree (dev-PUBLIC).** `scripts/public-tree.sh <out-dir>` exports the committed tree of `HEAD`
  (`git archive`), removes the internal paths named in one list at its top, drops the parts of Markdown files marked private (an
  HTML comment `private` … `/private`), and fails with `file:line` on a machine path, a key or token shape, a private key, an e-mail address
  that is not a noreply or fixture one, a link or a read of a removed path, a link to a missing heading, or a 10-digit
  number in a team fixture that is not a fake time near 1 700 000 000. `scripts/public-commit.sh <dir> <noreply>
  <message>` commits an export as the GitHub noreply identity and checks that the history carries no other address;
  neither script pushes. `scripts/test-public-tree.sh` tests both (also in `ci.yml`). `docs/RELEASING.md` gives the
  steps of the first publication and of later releases.

- **The harness consults the knowledge map itself (dev-RETR).** In three real
  sessions with the map, no model called `knowledge`; now the harness brings the map's answer to the model. When you
  send a message, the names in it (identifiers, capitalised words, paths, two words written as one name) are looked up
  on the project's map, with no model call and a 200 ms limit, and the best hits (at most 5, `knowledge.retrieve_tokens`,
  400 tokens, 0 turns it off) are attached to the end of the message as a `<project_knowledge>` block: kind, label,
  `path:line`, one line of relations with counts (defined in, used by N files and the first three, calls, contains) and
  the exact `knowledge` call that goes deeper. A greeting, a quoted string or a message with no project name attaches
  nothing. The note on a `grep`, `glob` or `list` result (`knowledge.hint`) now carries that same answer instead of a
  sentence asking the model to call the tool, and an alternation or simple regex is split into its names
  (`agent\.launch|agentLaunch|func launchAgent` looks up `agentLaunch` and `launchAgent`); once per name per turn.
  Project scope only; every stored string is quoted as in a tool answer; the system prompt is unchanged, so the prompt
  cache holds. The TUI and the web UI show one quiet line; `hae trace show` prints the outcome of every turn's lookup.
  `eval/knowledge_first_check.py` gets arm E and two metrics (searches and reads per task, first read named by the
  block). **Untested on any model until the check is run.** Event `KnowledgeAttached`, additive under protocol 5.

- **Haecceity's own tools in the prompt (dev-SOUL).** The one knowledge sentence is replaced by a section `# Haecceity's own tools`
  right after the base prompt, with a part for `knowledge` (when to start with the map, when to go straight to `grep`,
  `glob` or `read`, the session's symbol languages), `session_search`, the web tools and the team, each only when its
  tool is offered. The `knowledge` tool has one definition for the project and the team copy, with a description of
  when to use it and when not, every parameter described and `scope` in both. With the map, `grep`, `glob` and `list`
  end with a pointer to `knowledge`. A `grep`/`glob` of one name or a `list` of a folder the map holds, before any
  `knowledge` call in the turn, gets one `<system-reminder>` naming the node and its `open` call (reminder
  `knowledge_hint`, at most once per turn, never in a subagent); an empty `knowledge` answer ends with the way out to
  `grep`. Both behind `knowledge.hint` (default on). `eval/knowledge_first_check.py` measures it (arms A to D, seven
  task classes, `--dry-run` without a key); **the new prompt is untested on any model until it is run.**

- **Swift in the knowledge core (dev-SWIFT).** `.swift` files give symbols
  (classes, structs, enums, protocols, actors; an extension's members under the type it extends; functions, `init`,
  top-level and `static` `let`/`var`), calls, type references and `import` edges, through the `tree-sitter-swift`
  0.7.4 grammar (MIT); `Package.swift` is read as a manifest without running it (literal strings only): the package,
  each target as a package at its directory, target dependencies, and `.package(url:…)` dependencies with their
  version text. `"swift"` joins the default `knowledge.languages`. A store built before picks the Swift files up on
  its next build (a file whose language changed is extracted again even when unchanged). The `hae` release binary
  grows by about 4 MiB.

- **The new TUI's base: the system and the chrome (TD0, TD1).** Colour is six roles (ink, quiet, attention, ok, fail, model; add/del in diffs),
  each a dark/light pair in truecolour, 256 and 16 colours, with weights only under `NO_COLOR`; the depth comes from
  `COLORTERM`/`TERM`, light or dark from `tui.theme` (`"dark"`, `"light"`, `"auto"`) then `COLORFGBG`, else dark;
  every glyph has an ASCII fallback (`tui.ascii`, automatic when the locale is not UTF-8); `tui.motion: "reduced"`
  (or `HAE_REDUCED_MOTION=1`) updates the seconds every 5 s. The banner, the centred title and the key rows are
  gone: the empty session names the project, its branch and last session, what the knowledge store holds and what
  waits for you; the composer has no box and carries the lit cell `▌` while it has the keys; a gap row above it says
  how far the live end is and holds the card question; the status line puts the mode first and drops segments by
  priority (what waits and `hae` stay), with the turn's seconds, the context only above 60 %, a retry or a failed
  MCP server as a note, and the verdict as a mark and a word. The transcript sits on the composer. The terminal's
  title is `<project> · hae`. With no key, `hae` on a terminal opens a first-run screen to choose a provider.

- **The new TUI's places (TD4).** `/model`,
  `/resume`, `/trust` (and `/mcp`, `/skills`), a new keys place and a new web log place take the whole window as
  places: a title, the body, the key row and the status line, with no box; the lit cell marks the row Enter acts on.
  The command palette sits on the composer with each command's group at the right (`project` for a project's own,
  which still never runs on one key). `?` on an empty message (and `/help` alone) lists every key that works here,
  as configured in `tui.keybinds`, and typing finds keys and commands; `/help <name>` still asks the engine. Typing
  filters `/model` and `/resume`. `/web log` opens its requests as a place (time, role, host and path, result;
  Enter shows one whole). `/trust` keeps every rule of TR3 (read to the end, the choice starts on "don't run it",
  only arrows move it, nothing typed or pasted decides) as a form: the item behind the gutter, a `read` row that
  says whether all of it has been on screen, then the choices. The composer's placeholder ends `· ? keys`. On the
  empty screen the trust notice is no longer repeated in the gap row: the "Waiting for you" list names each item.

- **The TUI's open ends for 0.3.0: accessibility and the joins between its places (TD7 §5).** With `tui.ascii`, no colour (`NO_COLOR`) and
  reduced motion, every surface (the empty screen, a turn, an ask, the keys, `/model`, `/trust`, the map, `/team`,
  `/kanban`, the first run) now draws only ASCII and no hue, with one lit cell: the composer's placeholder, the
  terminal's title, the first run's filter row, the todo list, the compaction note, a held table and `wait…` no longer
  carried `·`, `•` or `…` past the ASCII switch. With reduced motion a streaming answer is drawn a line at a time
  (§3.5). At narrow widths a place's key row breaks between its keys instead of cutting the last ones (`esc chat` on
  `/team` at 60 columns, `enter runs · esc closes` in the palette), the map's key row takes its short form where the
  long one would be cut, and the first run's "how to say it" line wraps. An ask now stands in place of the row it
  waits on (a plan keeps its row: the plan is what it asks about). A permission ask that arrives while the map is open
  is drawn and answered first, as over `/team`, and the map is back after. Enter on a person or a card in `/team` or
  `/kanban` opens the map at that node (its first page, then the node, so ← goes back to the project). An open map
  reads its page again when the store changes (`KnowledgeUpdated` after a build or batch), and an open `/team` or
  `/kanban` asks for its view again on `TeamUpdated`, keeping the selection. The README's terminal images are retaken
  in colour, dark and light, from styled frames the tests draw (`readme_*` snapshots;
  `docs/assets/tools/snapshot_to_svg.py` reads them), with a new one of a turn waiting on an edit.

- **`/team` and `/kanban` as places, and the card question in the gap row (TD6).** In the TUI, `/team` takes the screen: the team and your role, its repository
  and last sync, the people (leads marked, who left said so), the lead's live directives (`@`, with author, date and
  `important`) and the work record that waits for you; ↑↓ a person, Enter opens their work in the map, `p` publishes
  the waiting record, Esc goes back to the chat. `/kanban` lists the lanes down the page (doing, review, next; backlog
  and done folded until Enter lists them), each card with its number, title, assignees, age in the lane and
  `! stalled N days`; Enter opens the card in the map, `n` pins it as next. The card question names what it asks, quotes
  the card's title behind the gutter, gives the proposer's reason as `because`, and the composer's placeholder says
  that Enter and `n` answer only on an empty line; a card linked from it shows in the status line (`#42`). Names, titles
  and directives come from other people and are cleaned before they are drawn. `hae run`, the text replies, the web UI
  and the event protocol are unchanged.

- **The new TUI's transcript (TD2).** A turn reads
  as a record: your request is its bold heading with the turn's number at the right; the work is a ledger on the
  grid, the verb in the label column (`read`, `edit`, `run`, `web`, `mcp`, `know`), the object whole and the result
  ranged right (`+12 −3 · once, by you`, `exit 101 · 6.0s`); three or more read-only steps in a row fold to one
  (`read  3 files, searched once, the map once`); success has no mark, a failure has `✗`, its exit and the first line
  of the error, a running step `…` and its seconds, and the status line names a running command in its own words
  (`cargo test 12s`). A finished diff folds to `N lines of diff · ctrl+o opens` on a short screen and shows its first
  lines on a tall one. The outcome is one line, the verdict's mark and word then the engine's sentence; ctrl+g opens
  the evidence in place under it (no panel). Code blocks have no box and no language label, keywords bold and
  comments quiet (no hues); inline code is ink between quiet backticks; headings are bold; a Markdown rule is a
  blank line, so the compaction rule (`── compacted · turns 1-84 are a summary now ──`) is the one rule drawn. In a
  long session, turns before the last two fold into ledger lines (number, verdict mark, request, what it did); `[`
  `]` on an empty composer walk the turns, ctrl+o opens or folds the one in focus, ctrl+end returns to the live end.

- **The new TUI's asks (TD3).** Permission
  (bash, edit, write, web search, fetch, MCP, skill, project code), question and plan asks are forms on the grid at
  the live end, with no box: the engine's labels at the margin (`run`, `runs`, `why`, `file`, `diff`, `args`,
  `query`, `contacts`, `always`), every value the model or a project chose behind the gutter `┃` on every drawn line.
  The whole command, diff or arguments is drawn and scrolls in place under `lines 1-5 of 10 · pgdn scrolls; the
  choice waits for the last line`; the approving choices appear only once the last line has been on screen. The key
  row is where the composer was, with the lit cell; the selected choice (reversed, ← → move it) starts on "don't",
  so a stray Enter refuses; the plan's choices are a list (↑↓) starting on `m`. An ask takes the keys only when the
  composer is empty: one that opens while you type waits unlit (`tab` at the right of its row), every key goes on to
  the composer, and Tab moves the keys between the two. The "always" rule is quoted under its own line, never on the
  choices row. A question is answered with its digits or `w` (was `o`).

- **The map: `/knowledge` as a place in the TUI (TD5 §4.17-4.19).** `/knowledge` with no argument opens the project's map over the whole screen: the
  project and its five concepts (Code, Documents, Conversations, History, Examples) and where they meet, then one
  page per thing with its relations as headed groups (`defines 11`, `touched in 4`, `is about 2`), each member with
  its origin (blank for a fact, `@` for what a person said, `~` and italic for what the model proposed) and `›`
  where Enter goes. ↑↓ choose, → or Enter open, ← or Backspace come back to exactly where you were; the trail says
  the way here; `/` or typing finds a thing by name; `p` asks the path to another thing and shows it as a ladder;
  `o` shows the lines a thing comes from; `x` rejects what the model proposed, sent after 5 seconds unless `u`
  takes it back; `c` puts a reference in the composer; `s` switches between project, me and team; at 110 columns
  and more a second column shows where Enter leads. Store text is cleaned before it is drawn. The engine's
  `/knowledge` JSON reply gains an additive `page` field (`open`, `more`: the groups with totals and each member's
  origin; `path`, `find`); its text reply, `hae run` and the web UI are unchanged.

- **`sentinel doctor` and a first-run message (LICENSE package, work item 15).** `sentinel doctor` checks the setup without needing a key: the config is found
  and valid, the data and state directories are writable, the main model's provider has a key (by variable name,
  never the value), its model list answers, git is on PATH, the web UI is embedded; one `ok`/`warn`/`fail` line each
  with a fix, exit 0 when nothing failed and 1 otherwise. With no key, `sentinel` (and `run`, `serve`, `acp`,
  `models`) now follows `no API key found: …` with what to do next: the variable to export, the other providers and
  their variables, `docs/PROVIDERS.md` and `sentinel doctor`.
- `SECURITY.md`: private reports through GitHub's private vulnerability reporting (no e-mail address), what is in
  scope, the expected response, supported versions (the latest 0.3.x).
- `.gitignore` covers dotenv files, keys and certificates (test fixtures excepted), `node_modules/`,
  `test-results/`, local database files, editor and OS files; `.gitattributes` marks the web bundle, snapshots,
  lockfiles, `THIRD-PARTY-LICENSES.md`, `data/models-dev.json` and the graph output folder, as generated.

- **Expired knowledge entries are deleted 90 days after they expired, or sooner on request (KRET, owner's decision
  2026-12-19).** A retention pass in the start build's worker (and in `sentinel
  knowledge build`) deletes them in one bounded transaction; live rows and younger expired rows are never touched.
  `/knowledge purge` and `sentinel knowledge purge [--yes]` delete every expired entry now and say how many; the
  Knowledge page shows "N expired entries, deleted on their own 90 days after they expired." with **Delete…** behind a
  confirm; the TUI says the count at start at most once a day per project, from 1 000 entries.
- **The bot page is published** at https://rpribau.github.io/sentinel-bot/ (text of `docs/BOT.md`, files in `docs/bot-page/`); `BOT_URL` names it and the release gate passes.
- **The team knowledge core, end to end (TK0 to TK6).** A person's projects form one ontology on their machine; a team
  shares what its members' sessions worked on (never what was said) through signed records in a git repository on the
  team's own forge (GitHub in 0.3.0); a kanban moves by itself from what people do on the forge and in git; a lead
  controls the vocabulary and writes directives that reach every member's agent as one line each at the start of a
  turn. The guide is docs/TEAM.md; the design of the knowledge core (its second round) and its notes TK0 to
  TK6. The parts, by package:
  - TK0, the team knowledge core's base: knowledge store format 3 (`trust`, `author`, `packet` on nodes and edges,
    `extra` on edges; a format-2 or format-1 store migrates on open in one transaction, a failed migration leaves the
    file as it was, a format-3 file is refused by older builds); the trust precedence on upsert (a live link is never
    lowered: confirmed > structural > proposed); the team node kinds and relations; the crates `sentinel-team`,
    `sentinel-forge` and `sentinel-fixture-forge` with their contracts; `TeamUpdated`, `CardProposed`, `Op::TeamSync`,
    `Op::CardLink` (additive under protocol 5); the `team_file` forced ask; the `team_key` trust item, remembered per
    team; `team.*` and `forge.*` settings, never from a project; the dependency `ssh-key` 0.6.7.
  - TK1, the personal graph: a project's store now knows its repository: `Repository` (`repo:<host>/<owner>/<name>` from
    the git remote, `repo:local/<hash>` without one), `Forge`, the current `Branch`, every commit `in_repository`, and
    each session `works_on` its repository and branch from its start. Every project the engine opens is listed in
    `<data_dir>/knowledge/me/registry.json` (0600); a project whose folder is gone leaves the list after 90 days
    and its store is kept (see TK6). `/knowledge find --all <words>` (and `sentinel knowledge
    find --all`) searches every registered project, each hit prefixed with its project's name; `/knowledge me` lists the
    person's projects, repositories and the links between projects (shared repository, dependencies, symbols).
  - TK2, the team repository: `sentinel team init|join|sync|status|publish|withdraw|rebuild|ontology|directive|roster|
    remove|rotate-key` (all with `--json`; never a model, never a forge). Members publish signed work records (`sshsig`,
    Ed25519, one key per machine, 0600) into a git repository on the team's forge; every reader verifies each file
    against a key vouched by the forge's signing-key list or the lead-signed roster, valid at the file's own time, and
    applies it to a local team store (identity files, roster, vocabulary, directives, packets in id order, withdrawals,
    card lines). The roster is a version chain anchored by a forge-vouched lead key or a fingerprint the member compared
    (`join --lead-key`); a rollback, a forged lead, an unsigned or changed file, a retired or unknown key, a member who
    left, a distrusted account and more than `team.max_packets_per_day` from one author are withheld and listed. A
    packet is built from the project's knowledge store only, scrubbed, redacted (`team.redact`, `team.redact_labels`)
    and refused on a credential name or network endpoint. Sync is `fetch` + `merge --ff-only` (a rewritten history is
    refused); writes never leave an unpushed commit: a packet that cannot be pushed waits in the outbox.
  - TK3, the GitHub adapter: `sentinel forge login <host>` signs in with GitHub's OAuth device flow when
    `forge.<host>.client_id` names an OAuth app (none is shipped; the owner registers one before release), or checks a
    personal access token kept in an environment variable (`--pat-env VAR`; never stored, used through
    `forge.<host>.token_env`); `sentinel forge logout <host>` and `sentinel forge status [--json]` (no token is ever
    printed). Device-flow tokens live in `<data_dir>/forge-auth/<host>/<login>.json` (0600) and are refreshed before
    they expire. The adapter reads identity, signing keys, repository roles (`role_name`), team membership, issues and
    pull requests (head branch, merged, closing references), and writes the two typed actions (close, comment); every
    read is conditional (`ETag`, a 304 costs no rate limit) and cached under `<data_dir>/forge-cache/<host>/` (0600),
    `whoami` for an hour and roles and keys for a day; 403/429 block the host until `Retry-After` or the reset time and
    answer from the cache meanwhile; offline answers come from the cache; no redirect is followed; only HTTPS to a
    public host is ever asked. A loopback fake GitHub (`sentinel-fixture-forge`) serves every endpoint for the tests.
  - TK4, the team in the engine: with a team joined, every turn of a session the team's directives apply to starts with
    a `<team_directives>` block after your memory and before the project map (titles only, important first, 400 tokens
    by default, never in `yolo` or `auto` unless `team.directives_unattended`, a suspicious title held until `/team
    allow`); the `knowledge` tool answers `directive:`, `concept:`, `card:`, `person:`, `repo:` and `team:` keys and
    `find` with `scope: "team"` from the team store, even in a project without a map. After the first turn of a session
    that has no card, a proposer (no model: a weighted vote of the sessions that touched the same files, folders,
    symbols and words) asks once `On card #42 …?`; `/card 42` links by hand. When a session ends (new chat, switch,
    quit, 30 idle minutes) its work record is kept as a pending publish (`/team` shows it, `/team publish [--view]`
    sends it) or published at once with `team.publish: auto`; `sentinel run` never builds one. `/kanban` draws the board
    (forge state, pins by lead and member, open pull requests, active branches; proposals never move a card), `/team
    triage` lists the proposals with their reasons and `confirm`/`none` verbs, `/ontology` and `/directive new` are the
    lead's. A write into `<data_dir>/team/` asks `team_file` in every mode.
  - TK5, the Team place: the web UI's sidebar shows **Team** when a team is configured (bare `/team` and `/kanban` open
    it). Its head says the team, your role, the last sync (**Sync now**), work records waiting for your answer and the
    files withheld with their reason; five views: **Map** (the knowledge explorer with the team's five concepts, People,
    Repositories, Cards, Concepts and Directives; a person opens to repositories and cards, a card to its sessions,
    branches and pull requests), **Board** (five lanes with counts, the `maybe N`, `stalled`, `pinned by`, `PR #` chips,
    the Unplanned rail; drag a card or use **Move to** to pin it), **Triage** (proposals with reasons; Confirm, Another
    card, No card; the accuracy line), **Directives** (open as text, mute, allow; a lead's New directive form) and
    **Ontology** (a lead's rename, merge, retire, lock, approve; anyone's propose). A person's page shows only their
    published work. The Knowledge place gains a sixth concept, **Me**, when this machine holds more than one project.
    `docs/TEAM.md` says exactly what leaves a machine and what never does.
  - TK6, the integration: the real path wired and proven with the binary (a member, a lead and an unvouched third person
    against a fake GitHub): the forge's signing keys fill the key cache and are re-read once after a failed signature;
    the scope's issues and pull requests are mirrored as cards each sync, so a card moves on a pull request and on its
    merge; a branch named for a card (`feat/42-…`) links the session with no question; records carry the symbols the
    session's edits touched; packets waiting offline go out at the next sync; `sentinel team roster scope add|remove`;
    `sentinel` answers git's credential prompt for an `https` team repository from your forge sign-in (the token in no
    argument, environment variable or config); a team repository above `team.max_clone_mib` is not cloned; a sync stops
    applying at 30 s and continues at the next one, and reads the repository in one git process (10 000 records in under
    10 s, from over 5 minutes); leaving a web chat ends its session for the team (`Op::SessionLeft`, additive under protocol 5); the TUI and the web UI show the card
    question (one key since TKL) and the waiting record; `sentinel forge` is shown; `sentinel knowledge me` and `forget`. **A project whose
    folder is gone no longer loses its knowledge store** after 90 days: the store is kept and listed by `/knowledge
    status` with its size until you run `sentinel knowledge forget <key>`, and a moved or renamed folder of the same
    repository takes its store back. Fixed on the way: a record built in the hour its author joined was withheld; a
    re-applied record counted twice toward the daily cap; the CLI's `team status` named a reader a member; `team init`
    did not print the lead's public key.
  - TKL, Phase 1's leftovers: **the card question is one key**, as designed. In the TUI it is the line above the editor,
    `On card #42 "…"?  [Enter] yes · [n] no card · [Esc] later`, answered on an empty editor with no turn running; in
    the web UI a card at the end of the chat with **Yes, link this chat**, **No card** and **Later** (Tab from the
    composer or F6 reaches it, then Enter, `n`, Esc; a script's click or key answers nothing). Yes links the session
    (confirmed, by you); **No card** (`Op::CardLink` with `confirmed` and no card, the existing op) stops the proposer
    for that session and keeps its proposed cards out of its work record; sending another message instead leaves the
    `/card <n>` notice. **An organization in the team's scope is listed from the forge** at each sync (GitHub
    `GET /orgs/{org}/repos`, a user's `GET /users/{user}/repos`; archived repositories left out), so a new repository's
    issues and pull requests reach the board with no manual step; the mirror polls the least recently polled
    repositories first and stops at the sync's 30 s budget. The web UI refuses a message over the 4 MiB limit of
    `sentinel serve` in the page (the draft stays, the limit is named) instead of losing the connection, and F6 reaches
    an open ask again (its region list still named the 0.2 card host).
- **The model picker after Hermes's (UIB1).** One model list for the composer's picker, ⌘K and Settings: search first,
  **Favourites** (a star per row, saved as `ui.favorite_models` in your config through `/config set`; the TUI lists them
  first too), **Recent** (the models of the latest chats), then a group per provider. Models are named as people read
  them (`Sonnet 5.5`, not `claude-subscription/sonnet`; wire v1 `ModelChoice.name` and `aliases`, additive); the id stays
  what is sent, saved and typed. One thinking control for the model in use, applied when pressed. Claude Code's models
  offer `xhigh` and `max` where its model table has them (`/effort`, the pickers, `--effort` to the CLI).
- **The web UI, design 2 (UID, W1-W7).** The page the owner rejected as built is replaced by the approved design
  (the web UI's design 2, its mock and plan): a sidebar with the project's chats and their state and three places
  beside the chat, **Knowledge**, **Review** (only while something waits) and **Settings**; no rail, no status bar.
  A turn reads Request → Work → Outcome: the request is its heading, the work a quiet log that folds runs of reads,
  the outcome line ends it with the verdict word in its colour and the evidence in place (no drawer). An ask
  (permission, plan, question) opens in place at its waiting work line, with verbs that say the consequence ("Run
  once", "Don't run…"), and its line then says who decided. **Go to anything** (⌘K) finds a chat by its words, a thing
  in the map, a setting by name or key, and every action. The knowledge explorer opens on five concepts and unfolds in
  place down to a file's symbols and their lines, with an outline, search, paths and Reject with Undo; it stays inside
  its draw budget on this repository's 20,000-node store. Settings covers every key in fifteen sections with where
  each value comes from and how to change it, and saves the eleven keys of S2 on a person's click. Colours have one
  meaning each and the interface has no brand colour (docs/WEB-UI.md).
- **S1 and S2, Settings as data and saving to your config.** `/config` data now lists every setting with its value,
  default and origin (the layer and file that set it), `/permissions` and `/mcp` name the file of each rule and server
  and each server's sign-in state, `/knowledge status` the provider that receives the turn text.
  `/config set <key> <json>` saves one of eleven keys (model, fallback models, the agent and permission mode new chats
  start in, never yolo, the knowledge tier, compaction, the ledger, LSP, the verify reminder) to your own
  `sentinel.jsonc`, keeping its comments; only a person can send it, from the terminal or a paired browser, and new
  chats of `sentinel serve` use it (docs/WEB-UI.md "In the terminal only").
- **Knowledge core (alpha), KC6 integration.** Sentinel now keeps a graph of each project and of its conversations
  (docs/KNOWLEDGE.md): `sentinel knowledge build|status|open|find`, `/knowledge` in every surface, the Knowledge tab
  of the web UI, the `knowledge` tool and a `<knowledge_map>` block in sessions whose store has a map, all without a
  model; an optional model tier adds model-named facts, decisions, problems and topics with a person present. The
  integration proved it end to end on the real store and binary (`knowledge__first_request_with_store.snap`,
  `sentinel run` building with no new stderr line, two processes on one store, `ui/e2e/real-knowledge.spec.ts` on a
  real `sentinel serve` with the tier answered by the mock provider) and fixed what walking it showed: the first
  build of this repository (2 025 files, 18 652 nodes, 89 447 edges) took 115 s and now takes 4.8 s (name resolution
  read every same-named symbol as a full row per reference through the wrong index); `find` with a question whose
  words no single node holds now ranks by any word instead of answering nothing; a path (`src/net`, `docs/guide.md`)
  opens its node; a package, its root module and the dependency on it no longer make the map's own labels ambiguous;
  the web graph draws a node once; a session keeps its saved title. Store size on this repository: 46 MB.
- **KC1, the knowledge store of record.** `SqliteStore` (`crates/sentinel-knowledge/src/sqlite/`) keeps each
  project's knowledge graph in `<data_dir>/knowledge/<project hash>/core.sqlite` (folder 0700, file 0600, WAL, one
  transaction per batch, `quick_check` on open with a damaged file renamed `core.sqlite.corrupt-<unix>` and rebuilt,
  a newer format refused). It applies batches exactly as the reference `MemStore` (same nodes, edges, expiries, name
  resolution and derived `about` edges, checked scenario by scenario), ranks `find` with FTS5 BM25 and personalised
  PageRank over the hits' neighbourhood, and answers `open`, `path` and `recent`. Tool answers for the model are
  framed lines with every stored string JSON-quoted and whole groups dropped from the end to fit; answers for a
  person are an escaped tree. New command `sentinel knowledge build|status|open <name>|find <text> [--json]` (no API
  key, no model). Fixed with the base's `MemStore`: two references on one source line no longer expire each other's
  edges.
- **KC2, knowledge core: deterministic project extractors.** `sentinel-knowledge`'s `extract` module walks a project
  (honouring `.gitignore` and `.ignore` even without a `.git`, skipping hidden paths, `target/`, `node_modules/`,
  `knowledge.exclude` globs, symlinks and files over 1 MiB, at most 20 000 files) and turns it into a sorted batch:
  packages from `Cargo.toml`, `package.json`, `pyproject.toml` and `go.mod` with their dependencies, a module per
  directory, a file node per file, symbols, calls, type references and imports from tree-sitter for Rust,
  TypeScript/TSX, JavaScript, Python, Go and Bash, documents, nested headings, links and code mentions from Markdown,
  config keys from `sentinel.json[c]` (values of secret-looking keys never stored), the last 500 git commits with the
  files they touched (authors kept only as a hash prefix), and approved memory entries. Re-walks hash only files
  whose size or mtime moved and report unchanged, changed and vanished files apart; every file is bounded to 5 000
  nodes and a 250 ms parse; every stored text is scrubbed of known secrets.
- KC3, conversation ingest and the model tier of the knowledge core: `observe()` turns what the engine sees (session
  start, each prompt, each tool call from the trace, the verdict, the final answer, a new title) into graph nodes and
  edges (`Session`, `Turn`, `Call`, `Verdict`, the files a call touched and the programs it ran), scrubbed of known
  secrets and capped, with paths the walk refused kept off the graph; the optional model tier asks a model, once per
  qualifying turn, for the turn's facts, decisions, problems and topics as one JSON object, and keeps only items that
  cite evidence from the turn, fit the label caps and pass the injection check (`model::{SYSTEM_PROMPT, user_prompt,
  parse_output, should_run}`, within the per-turn and per-session token budgets); `ProviderTier` runs that call on
  any configured provider with no tools and no reasoning fields.
- **KC4, knowledge core in the engine.** The engine opens the project's knowledge store at start and decides once,
  from the store as it is then, whether the session gets the `<knowledge_map>` block (after the memory block), the
  `knowledge` tool (`open`, `find`, `path`, `recent`; framed as not instructions, capped at
  `knowledge.tool_max_chars`, a read in every mode including plan) and one base-prompt sentence that sends the model
  to it before `glob`, `grep` or `list`; without a map none of the three appear, so requests in a project without a
  store are unchanged. After start a background build walks the project, reads the memory files and backfills this
  project's last 500 sessions (50 per write); every write runs in order on a worker thread and a turn never waits for
  it. Each turn is recorded as it happens: the user's own text (before `@file` expansion), every tool call with its
  paths (paths the walk would refuse never become nodes), the verdict and the answer; files a call changed are
  re-read. `/knowledge` prints the map as a tree and answers `open`, `find`, `path a -> b`, `recent`, `status`
  (counts, size, the model tier's state and last outcome), `reject <id>` and `rebuild [--all]`. `KnowledgeUpdated`
  reports changes. A write into the knowledge store folder asks `knowledge_file` in every mode, like the memory
  folder. The optional model tier runs only with a person present, after a completed turn outside plan mode, on a
  task the next input cancels; it stops for the session after three failures in a row and at its token budget.
- KC5, the Knowledge page and the user guide: a fifth Capabilities tab **Knowledge** in the web UI (bare `/knowledge`
  opens it): the project's knowledge map drawn as a radial graph in hand-written inline SVG (no npm dependency; level
  0 inside, an opened node in the centre with its parents, groups and model-named notes around it, each group's arc
  following its degree), a search box (`/knowledge find`), a side panel with the groups, the evidence as text
  (`file:line`, session and turn, commit), **Open session**, "What past sessions did about it" (`recent`), **Reject**
  on model-named nodes, **Rebuild** after a confirm, and a status line with the model tier's state, budget and
  rejected items; it refreshes on `knowledge_updated`. Keyboard: Tab through the nodes, Enter opens, Esc goes back.
  Every label through `visible`. The user guide `docs/KNOWLEDGE.md`; the Knowledge sections of `docs/WEB-UI.md`,
  the UI manual test (rows 59-64) and the README (the `/knowledge` row and "Knowledge core (alpha)").
- KC0b, the knowledge core's base (the knowledge core design, amended after its audit, every finding F1 to F15
  resolved): the crate `sentinel-knowledge` with the compiling contract (types, the
  `Store` trait, the tested in-memory `MemStore`, the `<knowledge_map>` renderer, the `ModelTier` trait and
  `FakeTier`, query and answer types with their JSON pinned) and marked stubs for KC1 to KC3; the dependency lines the
  five packages need (`petgraph` 0.8.3 and the Rust, TypeScript, JavaScript, Python and Go tree-sitter grammars, all
  MIT or MIT OR Apache-2.0; SQLite is now linked into the binary); the additive `knowledge_updated` event and
  `knowledge_rebuild` op (protocol 5; schema, `ui/src/gen` and bundle regenerated); `knowledge.*` config keys with
  defaults (a project layer may only add `exclude`, trim `languages`, turn `git` off); the `knowledge` permission key
  in the mode rules and the `knowledge_file` forced ask, rejected by every unattended responder; `scrub` and
  `suspicious` moved to `sentinel_protocol::text` (old paths re-exported; `suspicious` also refuses `<knowledge_map`).
  Nothing user-visible in KC0b itself; the packages above built on it.
- CS1, `claude-subscription`: Claude models on your Claude Pro/Max subscription through the official Claude Code
  CLI, built in (no install step, no key): `sentinel --model claude-subscription/sonnet`, `/model`, the picker (when
  Claude Code is installed), `fallback_models`, `sentinel run`, `sentinel serve` and ACP. A port, in behaviour, of the
  hermes-agent plugin `claude-subscription-directsdk` (MIT; notice in `THIRD-PARTY-LICENSES.md`): one `claude -p`
  per call in stream-json mode with native tools off and `--max-turns 1`, Sentinel's tools listed by an inert
  inventory, and a loopback relay that admits exactly one upstream Messages request per call with Claude Code's own
  login (never read or copied by Sentinel). Pinned routes and aliases, thinking levels, `/doctor` sign-in check,
  `/usage` plan limits, `sentinel models --provider claude-subscription` (the account's picker), settings
  `claude_config_dir`, `max_concurrent`, `claude_code_telemetry`, `extra_usage` (+ `_allowed_until`,
  `_reserve_percent`), `upstream_url`, `upstream_proxy`, `upstream_ca_file`. `CLAUDE_CODE_OAUTH_TOKEN`,
  `ANTHROPIC_CUSTOM_HEADERS` and `CLAUDE_SUBSCRIPTION_DIRECTSDK_PROXY_AUTH` are key variables. Guide
  `docs/PROVIDERS.md` §15, notes and every deviation, manual checks in the TUI manual test §32. Tested against a fake
  CLI and a local fake upstream only: the live path is not verified.

- UI13, the web UI's documentation: `docs/WEB-UI.md` (start, pairing, the screen, commands, modes, cards, the
  Capabilities pages, Evidence, themes, tabs, reconnecting, what stays in the terminal, the security model, limits,
  troubleshooting by the exact messages, `sentinel serve --stdio` and `sentinel acp` with the Zed setup marked not run)
  and the UI manual test (the UI design's §11 as 59 scenarios, each marked with the real-binary spec that covers it or as
  a person's check); ARCHITECTURE (host, slots, serve, the wire, the web app; "not implemented" made true) and the
  map updated; the UI design's §11 row 9 corrected to the code's mode cycle.
- UI11, end to end on the real binary (`ui/e2e/real-*.spec.ts`):
  `ui/tools/e2e.sh real` starts `sentinel serve` from this repository in a fresh project against a scripted
  provider and an MCP fixture and drives the page in Chrome: pairing, chat, cards, plan and question, sessions,
  restarts, a second tab, a dropped connection, the Capabilities pages, themes, the CLI exits, the browser security
  rows (CSP with hostile text, no remote request, another origin refused, planted secrets absent) and axe in both
  themes (0 serious or critical); 42 tests, about 19 s, five runs in a row green. The container path (three
  browsers) is written, not run. It found and fixed three page bugs: the Memory page showing no pending writes, a
  new chat missing from the list until the next switch, and a list markup error in the model picker.
- `sentinel serve` serves the web UI's licence notices at `/licenses.txt` (plain text, same origin, the guard and
  headers of every route; the UI design's §8), linked from the Help dialog.
- UI10, packaging and licences: `scripts/third-party-licenses.py --npm
  <THIRD-PARTY.json>` checks every package, font and icon set the web UI bundles against an allow-list (MIT, ISC,
  BSD-2/3-Clause, 0BSD, Unlicense, CC0-1.0, Apache-2.0 apart, OFL-1.1 for the Inter font only) and exits 1 on any
  other; `THIRD-PARTY-LICENSES.md` gains the web section (its statement that the binary is GPL-3.0-or-later went
  when the project became MIT, under "Changed"); `docs/RELEASING.md` has
  the web bundle steps; the README's "Web UI (alpha)" section was rewritten against the binary; `sentinel --version`
  adds `web UI <hash> (alpha), wire 1`.
- UI7d: the web UI answers asks and reviews capabilities without the terminal:
  permission, plan and question cards above the composer (allow once, allow for the session, reject with a reason;
  approve a plan into a mode or keep planning; pick an option or write an answer); Capabilities pages for Trust (list,
  every field as text, env values never shown, decisions only after the details were read and by a person's own
  click or key, every host refusal in words), MCP (status, cause, stderr, reconnect, enable, disable, the sign-in
  command), Skills (readiness, installed skills and scanner findings) and Memory (pending writes with approve and
  reject); the Evidence drawer; the no-key first-run card; diff line numbers and Copy; model search by provider; the
  transcript now follows a turn that lands in one frame.
- UI6, `sentinel acp` (`crates/sentinel-acp`): the Agent Client Protocol v1 on
  stdio (`agent-client-protocol` =5.9.0, Apache-2.0) on the host's slots, so an ACP editor (Zed and others) is a
  front end: initialize, `session/new` and `session/load` (the transcript replayed), prompts with streamed message
  and thought chunks, slash commands, tool calls with diffs, permission asks answered by the editor (only an offered
  allowing option approves), plan approval and `ask_user` questions as options, todos as the plan, cancel, modes
  (no yolo) and config options for model and thinking level. A pending trust item is never approved from an editor:
  it is named, with where to approve it; remembered approvals count. Planted secrets never reach the editor.
- UI7v: the web UI's visual system: the approved tokens,
  the Inter font and Lucide icons embedded in the bundle (no remote asset), and every component restyled (rail,
  grouped sessions, band, transcript, tool rows, diffs, code, tables, verdict pill, composer with round Send/Stop,
  slash popup, pickers, toasts, banner, Help, empty state with starter chips) in dark and light at three widths. The
  theme follows the system; Help › Appearance and the rail switch pick Dark or Light (remembered) or System. Visual
  regression tests with committed baselines; contrast pairs checked by a unit test.
- UI4b, `sentinel serve` wiring (`crates/sentinel-serve/src/{methods,run,web_commands}.rs`): `sentinel serve [--open] [--port N] [--stdio] [--yolo] [--max-sessions N]` runs the
  web UI's server on the host's slots: every WIRE method (sessions, ops, catalogs, trust list) with the host's gates,
  ids from the client checked, 64 requests in flight and 200 a second per connection; the banner, `--open`, `p`+Enter
  for a new pairing link, Ctrl+C saves every session. WIRE §11.1 is reproduced through the binary; planted secrets
  never reach the wire.
- UI7c: the web UI's chat controls: sessions (search, new, rename, open in a new tab), the composer with the slash
  popup (a project command needs a second Enter, as in the TUI), model and thinking, agent and mode pickers,
  Shift+Tab mode cycle (yolo only when allowed), queue and Stop, toasts, help, F6 regions, and reconnecting with
  backoff, replay and resync.
- UI7b: the web UI's transcript: a slot reducer over snapshots and events, renderers for every event kind (streaming
  markdown with tables and highlighted code with Copy, reasoning, tool rows with output and diffs, subagents,
  reminders, hooks, command replies, the verdict, errors, compaction), the status stack, and long sessions drawn 200
  blocks at a time. Untrusted text never becomes HTML; links only http/https/mailto, images never fetched.
- WE14, the web engine's integration and release hygiene: the `remote-index`
  request to a server on this machine is now in the request log and the result's request count
  (`RequestLog::record_outside`); `sentinel-search`'s crawler queues no `.pdf` link (it has no PDF reader:
  `Crawler::without_pdfs`); the benchmark runner writes the run's `web` section (the runner's own web config,
  the web engine design §4.3: the documentation hosts of the task's ecosystems as the allow list, Stack Exchange, GitHub, HN
  and the feeds off, the web off without an ecosystem or with `web=false`, a per-trial data and state directory; no
  benchmark was run); the §5.5 smoke check runs on the fixture web (`sentinel-web/tests/smoke.rs`); ARCHITECTURE.md
  and CODEBASE-MAP.md describe the web engine and the team core as built.
- WE12, the web engine's commands and docs: `/web` (status: on or off for this
  session, sources usable and skipped, the index, requests, the server, the bot page), `/web log [n]` (every field
  escaped), `/web sources`, `/web on|off` (at once, for this session), `/web search <query>` (alias `/search-web`),
  `/web fetch <url> [query]`, `/web index [clear]` and `/web crawl <minutes>`; user commands do not ask, every other
  rule applies. `sentinel web search|fetch|sources [--check]|log [--last N] [--clear]|index stats|clear|export
  <file>|crawl --for <d>` from a terminal, with no model or key. The `web_search` ask names the hosts it will contact
  (`contacts: …`) in the TUI and in the web UI ("Search the web?", **Search once**); the web UI's Web settings rows
  lose their "arrives with the web engine" tag. `docs/WEB.md` (the user guide, with the expected-quality table) and
  `docs/BOT.md` (the text of the bot page the owner publishes before 0.3.0). A change to `web` in a config file
  applies at the next start.
- WE11, `sentinel-search`, the self-hosted server: `sentinel-search serve` answers
  `GET /v1/search` from its own index with passages only (at most 2 of 700 characters per page, never a page body;
  `nosnippet` pages give title and URL, arXiv e-prints never), `GET /v1/stats`, and `POST /v1/seed` (an operator key;
  each seed passes the SSRF rules, the domain lists and the trap rules before it is queued, 100 a key a day); no
  endpoint fetches a URL a client names. It runs the crawler continuously as `SentinelBot`. Keys are stored as SHA-256
  hashes and compared in constant time; each key has a per-minute limit (`429` with `Retry-After`, `X-RateLimit-*`);
  missing or wrong keys are answered `401`, 10 a minute per address, then `429`. It refuses to listen on anything but
  loopback without a key, warns that it serves plain HTTP, and without keys answers only requests addressed to
  loopback. `sentinel-search remove <url|host>` deletes stored pages and keeps them out of answers and of the crawl.
  The client's `remote-index` source (`web.server.url`, user config only) now uses the server's passages as the
  result text, framed and marked like live text, and reaches a server on loopback directly.
- WE9, the web engine wired in: the model gets `web_search` (plans, asks once
  with the hosts it will contact, asks up to 6 sources and the local index, reads up to 8 pages, returns cited,
  framed passages in at most 12,000 bytes) and a new `webfetch` (one page through the shared fetcher: declared user
  agent, `robots.txt`, SSRF and redirect rules, framing; `query`, `offset`, `max_chars`); both are offered while
  `web.enabled` (or `/web on|off` for a session, WE12) says so, in the TUI, the web UI and `sentinel run`. New
  permission key `web_search` (manual, accept-edits and plan ask; auto and yolo allow) and the ask marker for a URL
  the engine has not shown that could carry data out (query string, `=` fragment, long path, odd host): it asks in
  every mode but yolo and `sentinel run --auto` refuses it with a reason, the turn going on. Queries and URLs holding
  a secret are refused before any ask or request. The `web` config section (§1.4 of the design); a project layer
  can only restrict it. One fetcher and one engine per process, built by the host; the local index at
  `<data_dir>/web/index` (pages of a host on the deny list are removed at start and never returned); a first-use
  notice. Hidden agents (`learn`, review, init) deny `web_search` as `webfetch`.
- WE6, discovery and the query planner (`sentinel-web/src/{discover,planner,secrets}.rs`): the rules-only planner (secret filter, 300-character cap, signals, one of 11 classes,
  at most 6 network sources plus the index, per-source query text, plan-time coverage, the hosts for the permission
  ask; 132 labelled queries pinned by a snapshot), discovery on a named host (client-side search indexes, `llms.txt`,
  sitemaps with `lastmod`, OpenSearch with the HTML template only where robots allows; 12 requests per call, cached
  24 h) and bounded link-following (depth 1, 6 pages, same registrable domain, anchor text must share a query term).
  The fetcher now accepts the OpenSearch description type, and JavaScript only as JSON data.
- WE7, ranking and the result (`crates/sentinel-web/src/{rank,result,injection}.rs`): reciprocal rank fusion of the sources' lists with canonical-URL merging, BM25 over
  passages (heading and title weights, exact phrases and identifiers boosted, light stemming), the final score with
  the primary-source prior and `recent` freshness, at most 2 passages per page and 2 pages per host, near-duplicates
  collapsed; the framed `web_search` block (the \[A9\] header, titles cut and checked, unsafe URLs withheld, a
  12,000-byte budget that never splits a passage, honest zero-result and offline blocks) and the framed `webfetch`
  answer; S2 escaping of fence and chat-template look-alikes and of role-like line starts; the S5 instruction
  heuristic (a passage that trips it never ranks and the result says so). Nothing calls it before WE9.
- WE10, the crawler (`sentinel-index/src/crawl/`): opt-in and off by default;
  seeds only from pages the user's sessions fetched (the local index), their outlinks to depth 2 and the sitemaps of
  their hosts, never a shipped or downloaded list. Every request goes through the shared fetcher as `SentinelBot`
  (robots, the per-host bucket shared with sessions, `Crawl-delay` in full, a host asking over 60 s skipped);
  a SQLite frontier at `<data_dir>/web/crawl.sqlite` (`0600`) with trap rules, 2,000 requests a day and 200 per host,
  a persisted penalty after a 429, block or three failures, conditional recrawl (interval doubles on no change,
  halves on change), kill-safe resume. `Crawler::new` takes the process's `Net` (design amendment). PDFs are read
  through the PDF child (arXiv e-prints never queued); docs and Q&A hosts go first at the same depth.
  `web.crawl.background: true` (user config only, needs `web.index.record`) runs it as a task of the process over
  `WebStack`'s one `Net` (`WebStack::start_crawl`/`stop_crawl`; dropping the stack cancels it); tests
  `sentinel-core/tests/web_crawl.rs` (3). The "past queries" priority boost moves to 0.3.1 (no query history is
  stored).
- WE8, the local web index (`sentinel-index`): a tantivy store under
  `<data_dir>/web/index` (`0700`/`0600`) holding only pages the user's sessions fetched, with the record policy
  (`noindex`, `search=no`, `ai-input=no`/`noai`, under 200 characters skipped; `nosnippet` keeps title and URL), a
  code tokenizer (`Semaphore::acquire_many`, camelCase, snake_case), our own query builder (no query syntax), URL and
  SimHash dedup, eviction by last use in 1 % batches, export with a rights header, clear, a corrupt index moved aside,
  read-only when another process writes. 100,000 pages answer a query in about 0.5 ms (release).
- WE2, robots, limits and cache in the web fetcher (`sentinel-net`): `robots.txt`
  by RFC 9309 (`texting_robots` matching, our two tokens then `*`, a group naming us obeyed even by an API source;
  4xx allow, 5xx and unreachable disallow with a 30-day cached copy), Content Signals (`ai-input=no`, `search=no`),
  one politeness bucket per host shared by every role with `Crawl-delay` honoured in full, a single retry only after
  `Retry-After`, a 15-minute penalty box, and the on-disk HTTP cache (hashed names, 15-minute floor, conditional
  revalidation, never a response to a keyed request, LRU size cap, `0700`/`0600`). Page fetches now pass the robots
  gate instead of being refused.
- WE1, the web fetcher (`sentinel-net`): URL checks (schemes, userinfo, ports,
  reserved names, IP literals in every spelling), the IANA address table with IPv4 embedded in IPv6, resolution
  pinned for a minute per host, manual redirects re-checked per hop with the same-site rule, the declared user agent
  and exact header set, a source key only to its own host, content types and size caps, one decoded
  `Content-Encoding` layer with a 100:1 ratio, block and challenge detection that stops for an hour, and the request
  log with redaction and `0700`/`0600` files. Page requests stay refused until WE2 brings `robots.txt`.
  `sentinel skills` now uses the same address rule, ignores proxy variables, and sends `Sentinel-Fetch/<version>
  (+<bot page>)` instead of `sentinel-skills/<version>`.
- UI5, the auto-responder: the policy that answers asks when nobody is at the keyboard (`sentinel run` with or
  without `--auto`, every `--permission-mode`, `--questions`) moved unchanged into `sentinel_core::Responder`, shared
  with the server's stdio `auto_respond` slots (which never approve). `sentinel run` output and exit codes are
  byte-equal (golden runs of 13 ask kinds in 9 invocations); `tests/responder.rs` tabulates what an unattended run
  approves and flags the forced asks `--auto` approves today.
- UI3, slots (`crates/sentinel-host/src/{slots,ring,snapshot,gate}.rs`): the host
  runs several engines as slots, numbers their events, keeps a replay ring and a snapshot whose fold equals the full
  stream's at every `seq`, fans events out without ever waiting for a client (a stalled one is dropped and told to
  resync), closes idle slots, and gates the ops: an ask is answered once and only by an entitled subscriber, a trust
  decision only from a paired trust-screen connection that listed the item at least 300 ms earlier with the hash it
  shows (each refusal with its code), and a submitted prompt is echoed to every subscriber (`session/prompt`, new in
  the wire).
- WE5, the source registry and adapters (`crates/sentinel-web/src/registry.rs`, `src/adapters/`, `sources/*.toml`): the 35 sources of the design (33 live APIs, `local-index`, `remote-index`), 53
  curated feeds and 135 documentation hosts compiled in; user additions only from `<config_dir>/web-sources/` (a
  project's registry file is never read, a project config can only disable: S18); load-time validation that disables a
  bad entry with a startup warning; one request gate per host (rate, burst, in-series slots, daily budget; arXiv one
  request per 3 s); keys only from environment variables the user names, sent only to their source's host; 3 failures
  in a row skip a source for 15 minutes, a broken mapping (HTML instead of data, a missing item list) twice disables it;
  Stack Exchange question and top-answer bodies as passages with its `backoff` and daily quota obeyed; `API_DOCS_BASIS`
  (Q15, default yes) drops the six `api_docs` sources when off. Fixture mocks for every registry host.
- WE3, extraction (`crates/sentinel-web/src/extract/`, `passages.rs`): charset
  detection, hidden and off-screen text and Unicode controls removed and counted (S3), main content by
  `dom_smoothie` with fallbacks, our own markdown (pipe tables capped 50 × 12, fenced code with its language, the first
  40 links with their real destinations), page signals and dates, JavaScript shells detected and recovered from
  embedded data or `<noscript>` (instruction-looking strings never promoted) or reported with their text twins, feeds,
  text/JSON/XML with caps, and PDF text in a child process (`sentinel __pdf-extract`, hidden; 10 s wall clock, CPU
  and memory limits where the platform allows) so a parser crash cannot end the session; passages of 400-900
  characters that never cut a code fence or a table row; every walk depth-capped (S26). 42 goldens, light fuzzing.
- UI4a, the `sentinel serve` server shell (`crates/sentinel-serve`, not yet a command: UI4b wires it): HTTP bound to
  127.0.0.1 only with one canonical origin (`Host` exactly `127.0.0.1:PORT`, else 421; exact `Origin` on `/pair` and
  `/ws`; `Sec-Fetch-Site`; no CORS, `OPTIONS` 405), pairing by a one-time secret in the link's fragment for a bearer
  token sent in `initialize` (no cookie; 5 minutes, single use, 20 failures void the link, at most 8 browsers), the
  embedded web app with a CSP that allows no inline script and no remote origin and the security headers on every
  response, the wire over WebSocket and stdio with size and rate limits, and `initialize`. The wire's `Response.id`
  is `null` when a request could not be read.
- UI1b, the host library (`crates/sentinel-host`): the wiring between the
  parsed command line and a running engine (config with overrides, providers, the main model's key check, agents,
  the model and command catalogs, the session store, resume, `spawn`) moved out of `main.rs`, so the TUI, the
  headless run and later `sentinel serve` share it. Nothing changes for the user (help, `commands --json`, `run
  /version`, the TUI and the first request are byte-equal). `ModelChoice` gains `provider` (WIRE-V1 §5).
- UI9, session display data and `ModeChanged`: a tool message in the session file keeps
  the call's error flag and `{title, diff}`, so a resumed transcript shows the diff of a `write` and the error marks;
  older session files load unchanged. The new event `ModeChanged{mode}` (additive under protocol 5) is sent on every
  mode change; the TUI's mode line follows it instead of the `/mode` and `/plan` reply data.
- UI2, wire types and generated contract (`sentinel-protocol/src/wire.rs`, WIRE-V1): the JSON-RPC envelope,
  methods, errors, `seq` and snapshot types; `JsonSchema` on every protocol type and `ts_rs::TS` under the new `ts`
  feature (ts-rs 12.0.1, schemars pinned to 1.2.3); the generated `schema/wire-v1.schema.json` and `ui/src/gen/*.ts`,
  checked by `tests/wire_contract.rs` with 7 golden transcripts and the `visible()` vectors. The generated schema
  replaces `event_schema.json`. The event protocol stays 5.
- WE4, the fixture web (`crates/sentinel-fixture-web`, dev-only): 70 virtual
  hosts and 300+ generated pages on one loopback port (TLS or plain), the test resolver `FixtureResolver` in
  `sentinel-net` (feature `test-support`), a request recorder on the tokio clock; robots variants, sitemaps, feeds,
  OpenSearch, client-side indexes, search mocks per adapter family, redirects, bombs, slow and endless bodies,
  429/503/418 and challenge pages, hostile pages, PDFs, JavaScript shells, duplicates, a link trap and an infinite
  calendar, non-UTF-8 charsets. `make-tls.sh` gains the fixture leaf (the test root and `localhost` leaf were
  regenerated with it).
- WE0, web engine skeleton (the web engine design, §2): new crates
  `sentinel-net`, `sentinel-web`, `sentinel-index` and the `sentinel-search` binary with the public interfaces of
  §2.3 (bodies return errors until their packages land; nothing is wired into the binary yet); the declared identity
  `Sentinel-Fetch`/`SentinelBot` with the placeholder `BOT_URL` and its release gate in `docs/RELEASING.md`; the web
  dependencies in the workspace (MSRV 1.88 → 1.89 for `rusqlite`); `THIRD-PARTY-LICENSES.md` regenerated (new
  Apache-2.0-only: `datasketches`, `sketches-ddsketch`, `flagset`; new MPL-2.0: `cssparser`, `cssparser-macros`,
  `selectors`, `dtoa-short`).
- UI7a: the web UI's toolchain and empty shell in `ui/` (Vite 8, React 19, TypeScript 6; exact pins, no package
  scripts): theme tokens, store, wire client with pairing (token in `localStorage`), mock wire, `ui/tools/*.sh`
  (container path, or the host's Node with `SENTINEL_UI_HOST_NODE=1`), and the first built bundle in
  `crates/sentinel-serve/web/` with `BUILD.json`, checked by `cargo test -p sentinel --test web_assets`.
- MC6, OAuth for remote MCP servers (`crates/sentinel-mcp/src/auth.rs`,
  `docs/MCP.md` "Signing in"): `sentinel mcp login <name> [--no-browser] [--callback-port N]` and `logout`; discovery
  through protected-resource and authorization-server metadata, registration CIMD → pre-registered → dynamic, PKCE,
  `state` and `iss` checks, a one-request loopback listener on 127.0.0.1, paste-back; tokens in
  `<data_dir>/mcp-auth/` (0600, keyed by issuer, owner and server URL), refreshed per request, sent only to their URL
  with no redirect; a 401 or `insufficient_scope` makes the server `needs sign-in` (step-up asks for the scope next
  time). `/mcp login <name>` and the trust screen's Authenticate choice sign in from a session. The model's tools
  cannot reach the token folder. `mcp.<name>.oauth` takes `client_id`, `client_metadata_url`, `callback_port`, `scope`.
- UI1a, catalog types (`sentinel-protocol/src/catalog.rs`, WIRE-V1 §5): `ModelChoice` moves from the TUI to
  `sentinel-protocol` (re-exported, the TUI unchanged); new wire `CommandInfo`, `AgentInfo` and `SessionSummary` for
  the UI; `Group`, `Run` and `Busy` also deserialize.
- AG2+AG3, `SOUL.md` and memory between sessions: `<data_dir>/memory/` holds an optional
  `SOUL.md` (4 KiB) and `MEMORY.md`/`USER.md` (2,200/1,375 characters); each session reads them once into a delimited
  block of its system prompt. The new `memory` tool (TUI only, blocked in plan mode) stages `add`/`patch`/`remove` into
  `pending.md`; `/memory pending | approve <n> | reject <n>` reviews and applies them. Entries are checked for known
  secrets and instruction-like text on write and again on read. Writing the memory folder any other way (`edit`,
  `write`, `bash`) asks `memory_file` in every mode, yolo included, and `sentinel run --auto` refuses it; staging is
  locked, so concurrent sessions lose nothing. The default request without these files is unchanged.
- MC5: `sentinel mcp import [--from claude-code|claude-desktop|cursor|vscode|opencode|codex|<path>] [--dry-run]`
  copies other tools' MCP servers into `<config_dir>/mcp.json` after showing them and asking (Hermes' `config.yaml`
  only by its path); `${VAR}` forms become `{env:}`, secrets in clear are refused (`--literal`), model providers' key
  variables removed. A project's `.mcp.json`, `.cursor/mcp.json` and `.vscode/mcp.json` are now read as project
  servers, pending on `/trust` (docs/MCP.md).
- Session search (AG4): the `session_search` tool and `/search [--all] <text>` find words in your saved sessions
  (BM25 in memory over the newest 500, this project's unless `--all`/`all_projects`; no model call) and return the
  matching messages with session id, date and title, secrets scrubbed and each cut to one line; open one with
  `/resume <id>`. The tool is a read (allowed in plan mode), offered once another saved session exists, and its
  results reach the model marked as past conversation, not instructions.
- SK6, skills scanner and approvals (`crates/sentinel-skills/src/scan.rs`): a skill
  is scanned at `sentinel skills install`, `update` and `inspect` and again whenever the trust screen shows it
  (scripts and languages, executable bits, binaries, network endpoints, package installs, writes outside its folder,
  secret files and credential names, prompt-injection phrases, hidden characters), each finding `info`, `warn` or
  `dangerous`; `dangerous` refuses the install or update unless `--allow-dangerous`; the verdict is in `lock.json`
  and `sentinel skills list`. `/trust` shows the findings before the decision row. The scan is a help, not a proof:
  it approves nothing. Loading an approved installed skill asks (`permission.skill: ask` for skills not your own,
  naming source, trust and hash; your own `skill` rule decides) and its text comes inside a provenance banner.
- EV3, partial: the 7 profiled non-Nemotron NVIDIA chat models are still
  listed; MiniMax, Mistral, Laguna and Inkling complete a tool round trip, a 20-tool schema and a 100k-token prompt
  (profile notes now say measured 2026-12-08); the gateway's real overflow body (vLLM wording, 400) is read by the
  learned-window rule; Kimi answers 503 `queue max_wait_ms` often. Step, GLM and the eval subset are left to run (the
  host slept). New `eval/provider_check.py`.
- EV4, Nemotron measured after the scope change (`docs/eval/hae-prompt.md`): no regression on Ultra or Lightning
  (23-task suite, plan mode, `ask_user`, reasoning budget; 802 API calls); the new reminder rules never fired, one
  old-phrase false positive (`now i` in "Now it") with a proposed fix. `eval/run.py` isolates `XDG_DATA_HOME`, adds
  `--provider` and `--max-calls`, and counts `trust_pending`; a protocol-5 fixture tests the eval and bench readers.
- Provider guide `docs/PROVIDERS.md` (PV9): built-in providers and key variables, `provider/model` references, custom
  and local endpoints, the Anthropic dialect, model profiles, thinking levels, timeouts, the no-redirect rule, what a
  project cannot do, errors by message, upgrading from 0.2.0; README first runs on other providers; the models.dev
  MIT notice in `NOTICE.md`.
- `sentinel mcp add|list|get --probe|test|remove|enable|disable` (MC4): servers go to the tool-owned user layer
  `<config_dir>/mcp.json` (0600; yours, so no approval is needed; `--scope project` writes the project's plain
  `sentinel.json`, a project item pending until approved on `/trust`), your `sentinel.jsonc` is never rewritten; a secret must be an `{env:NAME}` reference (`--literal` to store it in
  clear, user scope only); `--probe`/`test` show escaped, redacted output and never start a project server; no verb
  approves. `docs/MCP.md` with the web-search and browser presets.
- TR4 and TR5 of the trust design. **Installed skills are trust items**: a skill from sentinel's store or a Hermes
  hub is pending until approved for its content on `/trust` (or `/skills`); a changed file re-asks; `bash` on a file of
  a pending skill is refused, and on an approved one its ask shows the skill, the file's hash and first lines with no
  "always". Fixes T43-005 (hub skills loaded through a subfolder root, a link or a `builtin` lock entry): every
  decision is on real paths and a lock is untrusted data. **A project plugin is one trust item**: one approval covers
  its servers, hooks, commands and LSP servers; a changed item or manifest re-asks the plugin.
- TR3 of the trust design: the `/trust` screen (and `/mcp`, the same screen with MCP servers only): a list of every
  project item with its state, a detail view with everything the old dialog showed, and a choice row that starts on
  Reject (`→` session, `→` `→` remember; Keep, Forget, Reject for an approved item), under the eight input rules of the
  design (300 ms after the first frame, bursts and pastes dropped and tainting, the drawn choice, 250 ms of silence,
  too small, unread end). A notice line above the prompt and a `trust N` segment say what waits. The engine sends
  `AgentEvent::TrustState`. **The typed code is gone**: no dialog for project code, no code anywhere.
- TR2 of the trust design: project code is pending, not asked. MCP servers, hooks, LSP servers, a project
  `verify.command` and project commands with `` !`cmd` `` start or run only while approved for their current definition
  hash (a non-project rule, `Op::TrustDecide`, or a remembered approval read once at start); a pending item opens no
  dialog, holds no request (`McpStatus::Pending`, no process), is announced with `AgentEvent::TrustPending` and in the
  system prompt (servers, id only), and is re-checked before every run. `sentinel run` prints `[trust] pending …` and
  approves nothing in any mode. The edit of an approved item's file is an ordinary one-key `bound_file` ask that
  un-approves it. Until TR3 the TUI's typed-code dialog sends `Op::TrustDecide` (its second code now remembers the
  approval). Protocol 5 (shared with CMD-P0).
- `/mcp` (MC3): lists MCP servers with status, failure reason, tools and stderr (`sentinel run "/mcp"` too);
  `/mcp reconnect|enable|disable <server>` and `Op::McpRestart` act on a server the engine already runs (a project server
  only after its approval); on/off is remembered per project in `<data_dir>/mcp-state.json`, never in your config. A
  crashed server reconnects: remote by itself (1 s doubling, 5 tries), local lazily at the next step (once).
- TR1 of the trust design: `TrustItem` types (`sentinel-protocol/src/trust.rs`), the definition hash of every kind
  and the store of remembered approvals (`sentinel-core/src/trust_store.rs`: read once at start, one 0600 file per
  approval, tmp+rename, anything malformed approves nothing), `edit <state_dir>/trust/*` asks in every mode, and
  `sentinel trust list [--json]` (read-only). Nothing uses the store yet: the typed-code dialog is unchanged until
  TR2/TR3.
- MCP status and limits (MC1+MC2): a failed server reports its cause (command not found, exited, timeout, rejected
  `Authorization` header, network, bad config) in one escaped line naming the server, keeps the last 20 lines of its
  stderr escaped (never logged or sent to the model), and a 401/403 without a configured `Authorization` header is the
  new status `needs_auth`; tool annotations `readOnlyHint`/`destructiveHint` are kept (`McpManager::tool_hints`, ask
  and result metadata); new per-server keys `startup_timeout_ms` (15 s), `tool_timeout_ms` (120 s), `max_output_chars`
  (only lowers the global limit), `required`, `include`, `exclude`; `timeout_ms` still sets both timeouts.
- Spike MC0: `rmcp` 3.9.0 can speak MCP 2026-07-28 (`Auto` lifecycle) but our
  client uses the `initialize` lifecycle and speaks 2025-11-25 (2025-06-18 with older servers); a 2026-07-28-only server
  fails. Recommendation: MC1-MC5 keep the `=3.9.0` pin and `serve`; rmcp 3.12.x with MC6; `Auto` later. No code changed.
- The trust design and its audit: project-supplied
  code starts pending, is approved from a `/trust` screen the user opens (selection row, Reject first), and the approval
  is remembered per definition hash; the typed 4-letter code goes. Design only, packages TR1–TR7; no code changed.
- Anthropic Messages dialect (PV5a), not selectable yet: `sentinel_provider::anthropic::AnthropicProvider` sends
  `POST /messages` (`x-api-key`, `anthropic-version: 2026-10-21`) with `system`, content blocks, tools, `tool_choice`,
  `max_tokens` and `thinking`, decodes the Messages SSE stream (text, tool input JSON, thinking, signatures, usage,
  stop reasons, `error` events) into `ProviderEvent`s, keeps thinking blocks with their signatures for the tool loop,
  and maps 401/429/529/400 to `ProviderError`. PV1 wires it in.
- Slash-command registry (CMD-P0): one catalog of built-in commands read by the
  TUI popup and `submit`, by `sentinel run "/x"` and by `sentinel commands [--json]`; a command is one file plus one
  line (`sentinel-core/src/commands/`, `sentinel-tui/src/commands/`). Event protocol **5**: `Op::Command{name, args}`
  answered by exactly one `AgentEvent::CommandReply{name, format, text, is_error, data}`. New `/help [name|group]`,
  `/version`, `/pwd`, alias `/refine` for `/learn`; names ignore case and `_` equals `-`; `/help`, `/version` and
  `/pwd` also run during a turn. An unknown command answers `unknown command /x; did you mean /y?`; **`sentinel run
  "/x"` with an unknown or TUI-only command now exits 2** instead of sending the text to the model. A project command
  file named like any built-in is ignored with a warning. The existing commands behave as before (popup snapshots
  unchanged).
- Session and mode commands (CM1+CM2): `/status`, `/usage` (`/cost`, tokens only,
  "cost not available"), `/context`, `/export [file|json]` (never overwrites, stays in the working directory unless
  given an absolute path), `/stop`, `/queue`, `/mode [m]`, `/plan [task]`, `/effort [level]`, `/permissions` (show).
  An engine command's reply can carry follow-up ops (`/mode plan` → `Op::SetMode`, `/effort low` → `Op::SetModel`)
  that keep those ops' checks; the TUI's mode line follows a `/mode` or `/plan` reply. No protocol change.
- Extension lists (CM3): `/agents`, `/hooks`, `/plugins`, `/tools`, answered by the
  engine (also during a turn, and headless) with text and structured `data`; items from a project layer or project
  plugin are marked `[project]`; `/hooks` never prints a hook's command.
- Prompt and git commands (CM5): `/init [focus]` (a turn of the hidden
  `sentinel-init` agent, which may write only `AGENTS.md`, after an ask; refused in plan mode), `/review [base]` and
  `/security-review [base]` (the harness runs `git diff` read-only and hands it to the hidden `sentinel-review` agent,
  which has no edit, shell, network or task tools), `/diff [staged|all|session] [--stat]` (engine command, cut at 500
  lines, shown as a coloured diff in the TUI). Your own command file named `init`, `review` or `security-review`
  replaces the built-in; a project one never does.
- Diagnostics commands (CM4): `/config` (effective settings, layers, warnings),
  `/memory` (instruction files and sizes), `/doctor` (alias `/debug`; offline `ok`/`warn`/`fail` checks with a fix) and
  `/trace` (the last verdict, also during a turn). `/config` and `/doctor` never print a key, a
  header or env value or an `{env:}` value: fields are whitelisted and every reply is scrubbed of known secret values,
  URL credentials and queries, and `Bearer` tokens (secret-leak tests with planted values through the binary).
- Provider lines (PV1 item 21, added at the CM integration): `/status` shows the session model's provider; `/config`
  lists every provider (base URL origin, key `set (VARIABLE)`/`not set (names)`/`not needed`) and the provider and
  model of each agent; `/doctor` checks the key of every provider in use (session model, fallbacks, agents) and no
  longer fails a model outside the catalog (any id runs since PV0; it warns that default limits apply). Never a key
  value: the secret-leak test plants one key per built-in provider and a configured provider's key and header.
- Session control (CM6): `/new` (`/clear`, `/reset`), `/resume` (`/continue`, a
  picker in the TUI), `/rename`, `/branch` (`/fork`) and `/compact [focus]` switch or change the session in a running
  engine. Additive under protocol 5: `Op::NewSession`, `Op::LoadSession{id}`, `Op::SetTitle{title}`,
  `Op::CompactFocus{focus}` and `AgentEvent::SessionLoaded{session_id, title, messages}`. A switched session gets
  what a start sets up (its id in the permission and hook managers, its own trace file and spill directory, the
  agent's rules, plan reminders, `session_start` hooks); MCP and LSP servers keep running.
- Verdict for general turns (VD1): a `no_change` summary reads `answered, nothing
  changed; looked at <paths and programs>`; an MCP tool call (unless its server marks it `readOnlyHint`) or a `task` call
  adds the flag `outside_effect` and `called <tool>: effect outside Sentinel`. Neither changes the class. Protocol-4
  traces and verdicts read unchanged (additive `serde(default)` fields).
- **Sign in to github.com with no config** (dev-OAUTH): Sentinel ships its own GitHub OAuth app (client id
  `Ov23liHO9E8RhUSHtl8X`, device flow, expiring user tokens, no client secret), the default for the host `github.com`
  only (`sentinel_forge::github::GITHUB_COM_CLIENT_ID`); `forge.github.com.client_id` in the user config replaces it,
  a GitHub Enterprise host still names its own, and a project layer never sets any `forge.*` key. `sentinel forge
  login github.com` runs the device flow (scopes `repo` and `read:org`); the 8-hour token is refreshed with the client
  id and refresh token only, the new pair replacing the old in the 0600 token file; git's credential prompt for the
  team clone refreshes an expired one too. A refused or expired refresh token marks the sign-in `needs sign-in (run
  sentinel forge login <host> again)` and is not tried again. docs/TEAM.md now leads with the sign-in, the personal
  access token second.

### Changed

- The built-in identity at the top of the base prompt is a short behaviour spec (voice, reply length, "not checked",
  depth is earned, values) instead of "Help the user accomplish their goals using the tools you have available";
  no `SOUL.md` is written for you (an example to copy is in `docs/EXTENSIONS.md` §16). `list` no longer tells the model
  to prefer Glob and Grep, and `glob` asks to batch only searches that do not depend on each other; `web_search`,
  `webfetch` and `session_search` say when to use them and when not.
- `tui.theme` is read (it warned "not supported yet"); an unknown value warns and counts as `"auto"`. The TUI's
  retry banner is a status-line note (`retry 2 in 5s`), the trust notice an engine line in the gap row, and the
  status line says `N waits` for asks and project code instead of `trust N`; MCP shows only when a server failed.

- **Sentinel is now Haecceity, command `hae`** (owner's decision 2026-12-19; the only name, no alias). Crates `hae`
  and `hae-*`; `~/.config/hae/hae.jsonc`, `~/.local/share/hae`, `~/.local/state/hae`; `hae.jsonc` and `.hae/` in a
  project; `HAE_*` variables; web identity `Haecceity-Fetch` / `HaecceityBot` (robots and meta tokens
  `haecceity-fetch`, `haecceitybot`) with `https://rpribau.github.io/haecceity-bot/`; MCP, ACP, wire, web UI and team
  names (signature namespace `hae-team`). The TUI's S shield mark is removed. For one release the old names still
  work: on first run `hae` moves the `sentinel` config, data and state directories (and `sentinel.jsonc`) to the new
  ones and says so once, never over an existing `hae` directory; a project's `.sentinel/` and `sentinel.jsonc` are
  read where the new ones are missing, with a notice, and protected like the new ones; `SENTINEL_*` variables are read
  as `HAE_*` (the `HAE_*` one wins), with a notice. Stores keep opening (formats unchanged). Map, residue and the
  commands to move to the new binary:.
- **The licence is MIT** (owner's decision 2026-12-19), `Copyright (c) 2026 rpribau`, was GPL-2.0-or-later: `LICENSE`,
  the workspace `Cargo.toml` (every crate inherits it), `ui/package.json`, the `--version` licence line, the README,
  `NOTICE.md`, the web UI's Settings → Licences text. Every file copied or ported from another project comes from an
  MIT source (OpenCode, the hermes-agent plugin and schema sanitizer, models.dev; Lucide is ISC and MIT, the Inter
  font OFL-1.1): the evidence is in the licence note. The statement that the binary is distributed
  under GPL-3.0-or-later is gone.
- `scripts/third-party-licenses.py` appends the licence and NOTICE files of every linked crate (read from the local
  cargo registry) to `THIRD-PARTY-LICENSES.md`, fails when a linked crate's licence is outside an allow-list
  (permissive licences and MPL-2.0), and gains `--check` (exit 1 when the file is stale). The committed file was stale:
  `datasketches`, `sketches-ddsketch` and other crates `tantivy` 0.27 brought in were listed as build/dev only
  although they are linked; regenerated.
- `webfetch` (WE9) no longer sends a browser user agent or follows redirects to any host: it goes through the web
  engine's fetcher (`Sentinel-Fetch/<version>`, `robots.txt`, private addresses refused, a redirect to another host
  returned to the model), extracts the main content, and frames it as untrusted data. `html.rs` is gone; the tool is
  no longer in `sentinel_tools::builtin::all()` (core registers it with `web_search`).
- **`sentinel run --auto` refuses forced asks (T47-001).** A headless `--auto` run now ends a turn with a one-line
  refusal, `[permission] rejected <key> <patterns> (--auto never approves this; answer it in the TUI)`, where it used
  to proceed: an edit of the trust store (`<state_dir>/trust/`, where a written file approved project code at the next
  start) or of a config file (`sentinel.json`, `.sentinel/*`, the global config), a `.env` read, `bound_file`, an
  all-projects `session_search`. A `bash` command, plain or marked, that names the trust store or a config file (and is
  not provably read-only) or a `.env` file now asks that file's `edit` or `read` first, in every mode (yolo keeps the
  edit), so `--auto` refuses it too; this closes T30's documented gap of `bash` writing the global config unasked.
  Ordinary edits, `bash`, `external_directory` and reads stay approved. A marked `bash` command (code fed to an
  interpreter on stdin, a command the check cannot parse) stays approved: under `--auto` any command runs, so the
  marker adds nothing, and refusing it would end every `python3 - <<EOF` turn. The rule is one table
  (`permission.rs::UNATTENDED`) with a test that fails when a permission key or ask marker has no row.
  Without `--auto`, the same asks now say `(--auto never approves this …)` instead of `(use --auto to allow)`.

- TR6 of the trust design (docs only): `docs/EXTENSIONS.md` §11 rewritten for the pending model (the typed-code
  paragraphs gone; the trust screen, the store, headless output, bound-file edits and installed skills described;
  "Known limits of the trust rules" amended, limits 13–15 removed, limits 16–24 added from the TR1–TR5 notes and the
  design's one trade, `content not bound`); `ARCHITECTURE.md` trust section, README trust and MCP paragraphs, `MCP.md`
  cross-links, `CODEBASE-MAP.md` rows and the TUI manual test (scenarios 1, 7, 16, 23, 26: the scratch `log`
  command is a pending item too, and Enter on Reject acts at once) brought to the code; the agent instructions no longer say
  the model check accepts only Nemotron.
- Thinking levels for every model (PV3). The picker, `/model` and `/effort` offer
  off/low/medium/high per model from its profile and send them in the model's own form: Nemotron as before,
  `enable_thinking` (MiniMax), `reasoning_effort` (OpenAI models), `reasoning.effort` (OpenRouter), Anthropic
  adaptive/disabled thinking. Reasoning in a `reasoning` field and, with `models.<id>.think_tags`, inside
  `<think>…</think>` is shown as reasoning. New `models.<id>.reasoning` (`none|nemotron|toggle|effort|openrouter|
  anthropic`) and `models.<id>.think_tags`.

- Model profiles (PV2). What Sentinel sends to a model now comes from its profile:
  the models.dev snapshot `data/models-dev.json` (MIT, refreshed by `scripts/refresh-models.py`, never fetched at
  runtime), then the measured built-in profiles (Nemotron as before; MiniMax M3.1 Flash, Mistral Large 4, Kimi K3.1
  Pro, Laguna XS 2.1, Step 5 Preview, Inkling 2 Small and GLM 5.3 Flash on NVIDIA: parallel calls as measured, no
  `reasoning_budget` where it gave 400, a 6-minute first-byte wait for GLM), then what Ollama, LM Studio or OpenRouter
  report about the model, then `models.<id>`. A context-overflow error now teaches the model's real window (kept in
  `<data_dir>/learned-limits.json`). The picker also lists the seven measured NVIDIA models. Nemotron requests are
  unchanged.

- Every provider (PV1 §4-5). Models are named
  `provider/model`; a name whose first part is not a provider is an NVIDIA id, so every existing config works
  unchanged (`nvidia/meta/llama-x` names NVIDIA's `meta/llama-x`). Built-in providers `nvidia` (default), `openrouter`,
  `openai`, `ollama`, `lmstudio`, `vllm`, `llamacpp`, `custom` (OpenAI chat) and `anthropic` (Messages dialect, PV5a,
  now selectable); new key `providers.<id>` (`dialect`, `base_url`, `api_key`, `api_key_env`, `headers`, timeouts,
  `requests_per_minute`) changes a built-in or adds one, and is ignored in a project config. The main model, each agent,
  each subagent, each command, `fallback_models` and `/model` can use different providers; each key is sent only to its
  own provider, and every provider's key variables are removed from bash, hooks, skill scripts, MCP and LSP servers and
  unreadable by a project `{env:}`. `sentinel models --provider ID`. Session files are format 2 (new `provider`);
  format-1 files load on `nvidia`. Requests to Nemotron on `nvidia` are unchanged byte for byte.

- Any model id runs (PV0 §5). The Nemotron-only
  check (`check_model_id`, `ProviderError::UnsupportedModel`) is gone from startup, `/model`, agents, commands and
  requests; `sentinel models` hides only non-chat names (`embed`, `rerank`, `guard`, ...). A model outside the
  built-in table gets a 128 000-token window (was 262 144), at most a quarter of it as output, and no thinking,
  sampling or `parallel_tool_calls` field unless `models.<id>` sets one. A `400 Unsupported parameter(s): \`x\``
  (also sent as an `error` event inside a 200 stream, which now becomes a `ProviderError` with the server's message
  instead of "the stream ended before it finished") is retried once without `x`, with one `retrying` notice, and `x`
  is not sent to that model again this session. New key `provider.first_byte_timeout_ms` (default 300 000): the wait
  for response headers, which used `stream_idle_timeout_ms` (120 s) before. Requests for Nemotron models are
  unchanged byte for byte.
- PV4 prompt, reminders, branding: the base system prompt names Sentinel a general-purpose agent that also writes code
  (one sentence; the F2 `extensions_off` pinned request changes in that sentence only); new `models.<id>.prompt_addendum`
  adds per-model text after the base or agent prompt (none built in); the announced-next-step reminder also catches
  Spanish and Chinese intent phrases and a dangling colon, and the degenerate-text check needs two letters of a script
  to count it; the TUI shows a plain Sentinel shield mark with a neutral slate accent instead of the NVIDIA eye and
  green, "a general-purpose agent" under the title, and every model id without its vendor segment (not only
  `nvidia/`); the missing-key error names the variable to set. Details:.

- Renamed to Sentinel (owner decision 2026-12-07). Names only; no behaviour changes and no fallback to the old names.
  Every renamed path, variable and script name, and how to move existing files:.

  | Old | New |
  |---|---|
  | NeMoSentinel, binary `nemo` | Sentinel, binary `sentinel` |
  | crates `nemo`, `nemo-config`, `nemo-core`, `nemo-lsp`, `nemo-mcp`, `nemo-protocol`, `nemo-provider`, `nemo-tools`, `nemo-tui` | `sentinel`, `sentinel-config`, `sentinel-core`, `sentinel-lsp`, `sentinel-mcp`, `sentinel-protocol`, `sentinel-provider`, `sentinel-tools`, `sentinel-tui` |
  | project config `nemosentinel.jsonc` / `nemosentinel.json` | `sentinel.jsonc` / `sentinel.json` |
  | project directory `.nemosentinel/` | `.sentinel/` |
  | `~/.config/nemosentinel`, `~/.local/share/nemosentinel`, `~/.local/state/nemosentinel` (and the `XDG_*_HOME` forms) | `~/.config/sentinel`, `~/.local/share/sentinel`, `~/.local/state/sentinel` |
  | log `<state_dir>/log/nemo.log` | `<state_dir>/log/sentinel.log` |
  | `NEMO_CONFIG`, `NEMO_CONFIG_CONTENT`, `NEMO_LOG` | `SENTINEL_CONFIG`, `SENTINEL_CONFIG_CONTENT`, `SENTINEL_LOG` |
  | hook and plugin variables `NEMO_PROJECT_DIR`, `NEMO_SESSION_ID`, `NEMO_HOOK_EVENT`, `NEMO_PLUGIN_DIR` | `SENTINEL_PROJECT_DIR`, `SENTINEL_SESSION_ID`, `SENTINEL_HOOK_EVENT`, `SENTINEL_PLUGIN_DIR` |
  | MCP client name `nemosentinel` | `sentinel` |
  | system prompt `You are NeMoSentinel, …` | `You are Sentinel, …` (the only change to the F2 request) |
  | Harbor adapter in the benchmark runner (`agent:NemoSentinel`) | the benchmark runner's adapter (`agent:Sentinel`) |

  The `--help` line and the TUI welcome now say "Sentinel, an agent harness". File format versions are unchanged.

- hermes-agent skills load (SK1, SK3). Frontmatter: nesting 3 → 5 levels
  and lists of flat mappings (≤ 32 items, scalar values; every other refusal kept). Skills: `version`, `author(s)`,
  `platforms`, `tags`, `prerequisites`, `required_environment_variables`, `required_credential_files` and `metadata`
  accepted without warnings and kept in `SkillInfo`; description cut 250 → 1024; cap 50 → 200 skills. The `skill`
  tool lists 12 skills (descriptions cut to 160) and searches the rest with a `query` parameter; a loaded skill gets
  `${HERMES_SKILL_DIR}`/`${HERMES_SESSION_ID}` replaced, `~/.hermes/skills/<cat>/<name>/` rewritten to the known
  skill's folder, and an `In this harness: terminal = bash; …` line for the hermes tool names it uses.
  `scripts/skills_compat.py <dir>` re-runs the load survey (owner's `~/.hermes/skills`: 73 of 73 folders load).
- Skill readiness (SK2): only ready skills reach the model. `platforms`, `prerequisites.commands` (on `PATH`, never
  run), required environment variables (by name; values never shown) and hermes `requires_toolsets`/`requires_tools`/
  `fallback_for_*` (against the request's tools, through a small hermes→ours table) decide it; `sentinel extensions`
  shows `needs: memo, $KEY, web_search` for the others. The SK3 `In this harness:` line names only offered tools.
  `triggers`, `dependencies`, `environments` and `argument-hint` no longer warn. Owner's store: 60 of 73 ready.
- Skills as slash commands (SK4): `/<skill> [text]` and `/skill <name> [text]` send the activation note, body, folder,
  files and text as one user message; up to 5 stack; `$ARGUMENTS`/`$ARGUMENTS[N]` substituted, else the text appended;
  `argument-hint`, `user-invocable` and `disable-model-invocation` honoured; only ready, allowed skills (yours, or
  installed and approved); never a built-in's name. `/skills [list|info <name>]` from the engine (the TUI's `/skills`
  also opens the trust screen). Popup rows for skills. `commands/<ns>/x.md` is `/ns:x`. `scripts/skills_compat.py`
  prints the 8 measures of the research (`docs/eval/skills-compat.md`).
- `sentinel skills install|list|inspect|check|update|uninstall|search` (SK5, new crate `sentinel-skills`): skills from
  `official/`, `skills-sh/`, GitHub, an HTTPS `SKILL.md` URL or a local folder, fetched only by these commands (HTTPS,
  host named, private addresses and cross-host redirects refused, no credentials sent, 50 files / 256 KiB / 5 MiB,
  no links, binaries or unsafe paths), checked in quarantine by the real loader, stored in `<data_dir>/skills-hub/`
  with `lock.json` and `audit.log`. Fail closed until the trust screen: an installed skill is never offered to the
  model, nor are Hermes hub-installed skills in a `skills.paths` folder.

### Fixed

- T52-001 (critical): `hae` and `hae knowledge build` no longer panic at start when a file name or text holds a
  multi-byte char (a full-width colon, an emoji, an accented or CJK letter) right before `scheme://`
  (`scrub_urls` stepped one byte over it). Three more fixed-byte slices of web text (AWS-key check, query
  denoising, entity decoding) take such text too. See.
- CI: the Linux runner frees its unused preinstalled toolchains and builds the tests without debug info and without
  incremental caches (workflow only; local profiles unchanged), and prints the disk before and after the build.
- Four timing-sensitive tests no longer depend on the runner's speed: the trust tests of T31 and T32 wait for the
  ask on the screen (and for hae's 750 ms approve wait) and end when the turn is over; the LSP fake publishes its
  two diagnostics in one burst and the crash test waits for the status. No product change.
- `hae run`: when the engine fails to start (an unknown agent, say) and stops before the first op is sent, the error
  it queued is now printed (exit 1) instead of `engine stopped: channel closed`.
- CI on Linux: the responder golden files and the 60-column keys snapshot no longer depend on the platform (a path
  that macOS resolves through /private, the first-key labels), and the runner installs zsh for the shell-rule tests.
- `hae serve --stdio` answers every request before it exits at end of input (it dropped `session/open`).
- A mistyped setting in a project's config is ignored with a warning naming file and key, also with no user config.
- `hae knowledge build` registers the project (`find --all`, `me`); `show` keeps indentation; the
  `knowledge.max_nodes` cut is printed by `build` and `status`.
- Fixed (T50-001): an edit ask and the transcript drew and counted no removed line starting with `--` or added line starting with `++`; only the lines before the first `@@` are headers.
- Fixed (T51-008): `hae doctor`, the no-key message and the web UI point to the guides on https://github.com/rpribau/Haecceity, not to `docs/…` paths a release archive does not hold.
- Fixed (T50-005): the web settings say that `knowledge.retrieve_tokens: 0` turns off only the block on your message; the answer on a search is `knowledge.hint`.
- Fixed (T50-003): `hide_credentials` hid the word `Bearer` instead of the token, missed a bare `Bearer` token and a password in a URL.

- **The public tree builds and tests on its own (dev-PUBLIC).** The public guides no longer link the
  internal documents; the two tests that compare against design files (`design_mock`, the web UI's icon set) skip when
  those files are absent; the eval checks print their table unless `--doc` names a report. Two tests that could only pass
  on macOS no longer depend on it (not yet run on Linux): the keys place's snapshots set the keys they show (the default first key differs per
  system), and the responder golden files normalise macOS's `/private/etc`. The team test fixtures use fake times
  near 1 700 000 000. `release.yml` no longer requires a signature: the x86_64 macOS binary has none and its job
  failed at `codesign -v`, so no release got `SHA256SUMS` (T51-001); the step now only reports it, `checksums` names a
  missing target, and `hae doctor` runs in a home the job creates. `README.md` has the "Building from source" section that `CONTRIBUTING.md` and `install.sh` link to.

- **The trace header names the model the session ran on (dev-RETR).** The first line of a trace file named the
  configured default model the engine started with, so a session whose model was picked afterwards (the TUI's picker,
  `Op::SetModel`) showed `nvidia/nemotron-3-ultra-550b-a55b` in `hae trace` while its saved session said another model,
  even a Claude one. The header is now written with the model of the first turn.

- **A project without a manifest is on the map (dev-SWIFT addition).** Level 0 holds packages, and a package existed
  only where a manifest was, so a project with none (a Python project with only `requirements.txt`, an Xcode project)
  showed only its document areas on the map, in the TUI and in the model's `<knowledge_map>` block. When code lies
  outside every package, the project root is now a package of its own, named after the folder, containing the
  folders no manifest covers (a Cargo workspace root manifest becomes that package). A project fully covered by
  manifests is unchanged. The next build or session start adds it to an existing store.

- **A pause while typing no longer answers a TUI ask that opened meanwhile (T36-004, by TD3's focus rule).** An
  ask that opens while the composer holds text leaves the keys in the composer; a pause of any length followed by
  `a` types `a`. The TUI ask now also draws the whole command, arguments and diff (T44-001's rule, which the web UI
  had and the TUI's dialog did not: it showed the patterns and the first 8 diff lines).
- **The knowledge map's labels no longer overlap or leave a narrow pane (T46-007, KRET).** A label pass in
  `ui/src/pages/knowledge/layout.ts` moves each label to the first free spot near its place inside the pane, cuts a
  text wider than the pane with "…", and leaves a line's count that has no room for a hover or selection on its ends.
  Checked at pane widths 260 to 1600 px.
- **The web UI security round's fixes (T44-001 … T44-008).** Every ask
  draws what runs, whole: a bash command fed to an interpreter (heredoc, `| sh`, `-c`) instead of
  `<code fed to an interpreter>`, an MCP call's arguments, the command behind a forced memory, knowledge or team-folder
  ask, and an edit's whole diff, in boxes that scroll (T44-001). The plan card draws the whole plan unless its step
  list holds every word (T44-002). A WebSocket that does not initialize within 10 s is closed (T44-005). The ninth
  pairing says on the terminal and in the page that the paired-browser limit was reached (T44-007). A concept
  proposal's row names the topic its Approve makes a concept, and Approve accepts that proposal (T44-008). By the
  owner's decision (2026-12-19), the Trust page shows literal environment values as the TUI does (T44-003), "Run in
  this session" and "Don't run it" apply only in the chat where they were chosen while Remember and Forget still reach
  every open chat (T44-004), and the right pairing secret always pairs: failures no longer void the link and only
  failures are rate-limited (T44-006).
- **The team layer's trust rules (T48-001 … T48-007, T48-009, T48-010).** A file of
  the team repository now counts from the commit that introduced it, never from a date it states: a retired, rotated
  or forge-dropped key and a member a lead removed sign nothing that arrives later, back-dated or not (T48-003, 004,
  005), a record dated in the future is withheld and the daily cap counts a record on the day it arrived (T48-010). The
  first lead comes from the forge role on the team repository (admin or maintain, with the key on that account) or a
  compared fingerprint, never from the roster file alone, and the roster chain is walked over its history (T48-002).
  Only a record's author or a lead withdraws it, with a signed line (a lead's `/team withdraw <directive id>` retracts
  a directive); a file deleted by hand changes nothing, rebuild included, and a withdrawn record never returns
  (T48-001, 009). A session row and a record id belong to the first publisher (T48-007, 001); a link on another
  person's session or on a branch counts only from a lead (T48-006). A team repository not on a forge anchors its
  lead by `--lead-key` only.
- **A team record is its signature (T48-013, T48-014, T48-015 "Retest round").** A
  file of the team repository counts from the first commit that held its signature, at any path: deleting and
  re-adding, re-committing, renaming or merging the same bytes moves nothing, so no member can take another's session
  row or record id, or push an honest record out of its key's window, without a key. An unsigned overwrite or
  truncation of any file changes nothing: the last signed version stands, and withdrawals and card links are the union
  of every signed version, so a withdrawn directive never returns. A team card belongs to its creator and the leads.
  `init` now also recommends a linear history.
- **The team clone never uses your git credential helpers (T48-020).** Every git the team clone starts resets
  `credential.helper`, so the forge token Sentinel answers with is never stored in `~/.git-credentials`, a credential
  cache or the keychain; an `https` team repository needs `sentinel forge login` (an SSH remote is unchanged).
- **A merge in the team history is reported (T48-019).** `/team status`, `sentinel team status` and the web Team place
  say when the team history holds a merge commit (record order across merged branches is not guaranteed); `init`
  prints GitHub's exact setting (*Require linear history*). The web UI's real-binary team suite joins with
  `--lead-key` (its `file://` team repository has no forge role); a new end-to-end test covers the forge-role anchor.
  `sentinel-team` builds on its own (`getrandom`'s `std` feature declared).
- **The retest's findings of the web UI round (T44-009 … T44-015).** A value a
  project config reads from a file or the environment (`{file:.env}`, `{env:NAME}`) is never sent, shown or stored
  resolved: trust items leave the engine only as written (T44-014). An ask's Run once, Allow and Approve and start stay
  closed until every line of what runs was on screen, and a taller box says how many lines are below; the keyboard
  scrolls it (T44-012). A plan the step list cannot hold is drawn as its own text, so nothing in it is hidden
  (T44-011). Sockets that never initialize wait in their own pool for 3 s at most and cannot take a paired browser's
  place (T44-009); connections below the upgrade are capped at 64 and must send their headers within 5 s (T44-010).
  A proposal's Approve sends its row's id and hash, and an id names one proposal file (T44-013). Forget reaches
  unattended slots too (T44-015).

- **The second retest's findings of the web UI round (T44-016 … T44-020).** A
  trust item shows each value by its role: a secret (an env value, a header, a credential argument, a URL's password)
  as written, never resolved; what runs (a command, its arguments, a hook body, the check, a command's template) as
  it runs, a project file it reads shown in full and named, so a repository cannot hide its code behind `{file:}`
  (T44-016). A request body must arrive within 5 s (T44-017). An ask counts a box as read only while the person can
  see it: a card that arrives behind another page, in a hidden tab or under a dialog starts unread (T44-018).
  `/ontology` reads `--json` only as the whole argument, so a row's id is taken exactly (T44-019). An ask's diff
  wraps, and a box with a line wider than it holds Allow until scrolled to its right edge too (T44-020). A config
  string with a `{` and no `}` after it no longer repeats its text before that `{`.

- **The web engine's security round (T45-010 … T45-019, WE14a).** A page's
  `rel=canonical` on another host no longer files it under that host's URL in the local index (an index written before
  is swept once at open), and a stored or redirected copy is cited only under the host that served it (T45-011); a URL
  or `site:` in a `web_search` query gets the same unseen-URL ask as a `webfetch` of it, under `--auto` too, and is not
  followed off its host (T45-010); a burst of first requests to new origins no longer turns every `robots.txt` into a
  30-minute refusal (T45-012); the TUI shows every ask's command, `always` line and diff escaped, and a query holding
  invisible characters is refused (T45-013); the secret filter reads URLs percent-decoded and text with invisible
  characters (T45-014); `robots.txt` rules and paths are percent-normalised alike (T45-015); a name resolving to a
  private address is refused as such, not as robots (T45-016); page text loses every invisible character, and Llama 3,
  Gemma and fullwidth control look-alikes are escaped (T45-017); the instruction marker sees homoglyphs and tag
  characters and no longer flags OAuth sign-in links or login advice (T45-018); a host on the deny list never comes
  back in results, whatever source named it (T45-019).
- **The web engine's retest holes, fixed by structure (T45-020 … T45-025, T45F).**
  A `robots.txt` fetch refused by our own host interval, penalty box, slots or queue deadline is no longer cached as
  "disallow all": one function (`Net::robots_answer`) keeps only the host's answer or RFC 9309's unreachable, and the
  page fails with our refusal instead (T45-020); a host the model names in `web_search` (`site`, `site:`, a bare host,
  a URL's origin) asks like an unseen `webfetch` URL unless it is a registry host or came from a result this session,
  through one rule (`Web::contacts_unseen`), and OpenSearch sends the query only to the root's own host (T45-024); S2
  neutralises every `<|…|>` token and every `<…>`/`[…]` tag whose name is a role, reasoning or tool word, after
  compatibility normalisation and folding of the delimiters' confusables (T45-021); S5 flags again the hostile shapes
  the T45-018 exemptions let through and folds case, marks and the dotless `ı` by Unicode's rules (T45-022); every
  ask in the TUI draws model and project text in a region whose every line, wrapped ones included, starts with `┃ `,
  the engine's own lines outside it; ACP sends the query in a fence it cannot close beside a `contacts:` block, and the
  web UI quotes the agent's reason (T45-023); a query in Persian, Sinhala, Hindi, Arabic or with emoji sequences is
  planned, only invisible characters nothing needs are refused, and S19 matches the NFKC-normalised text and a URL as
  typed (T45-025, T45-014's limit).
- **The second retest's web-engine holes (T45-026 … T45-031, T45G).** A page
  can no longer pre-approve a host: S13 has a reading rule (`Web::reads_unseen`) and a sending rule
  (`Web::sends_unseen`), and a query goes with no unseen ask only to a registry host or a host the person typed in
  their own message or approved in a marked ask; links, redirects, meta refreshes, canonicals, feeds, OpenSearch
  descriptions and results never count (T45-026). Every ACP block quoting model or file text, an edit's diff
  included, is fenced longer than any backtick run in it (T45-027, T45-013's ACP limit). S2 leaves `Vec<User>`,
  `List[Tool]`, `<model-viewer>` and `[user]` config sections as written (T45-029) and catches look-alike role
  lines, `<<SYS>>`, `<extra_id_1>User` and `### Response:` (T45-028); S5's exemptions need a sign-in outcome and see
  hyphenated placeholders and more image shapes (T45-030); the planner keeps a joiner after a virama or a joining
  letter and the RGI subdivision flags (T45-031). `docs/WEB.md` states S2 and S5 as heuristics and the asks as the
  boundary.
- **The third retest's reading holes (T45-032, T45-033, T45G).** A search result's host no longer makes other URLs on
  it readable with no ask: only the exact URL a ranked result showed does, so a package's `homepage` or a page from the
  local index cannot pick a host that receives a query string under `--auto` (T45-032). A redirect never widens what
  was allowed: its target is never "seen", a hop to another host is judged like any URL the model types, and a page
  read from a URL the model composed with a query string (an open redirect, a "you are leaving" page) lends neither
  its links nor its target (T45-033). Same-site redirects of a result (`http` to `https`, `www.`, a trailing slash)
  still need no ask.
- **Startup warnings are no longer drawn as a failed turn in the web UI (WE14).** Every `config: …` line (a config
  warning, the web engine's first-use notice) appeared as "Something went wrong in this turn" with an error toast. The
  page now draws a config warning as a warning line and the first-use notice as a notice, in their own words, once,
  without a toast, and the empty chat stays beside them.
- **A publish and a sync on one team clone no longer collide (WE14).** Clicking **Publish it** while the session's own
  sync was merging failed with git's "Unable to create … index.lock: File exists" (`ui/e2e/real-team` failed 3 times in
  20 on a loaded machine). Every git write on a team clone and every sync now take one lock in the process
  (`sentinel-team` `repo::clone_lock`); 20 of 20 runs passed beside a cargo build afterwards.
- **`adversarial_edit::large_file_miss_is_bounded` measures growth, not seconds (WE14).** It asserted 5 s of wall
  clock and took 7-8 s at load average 108. It now times the miss on a file and on one 4× larger (best of three each)
  and fails when the time grows 8× or more (linear work grows about 4×, quadratic about 16×), so a loaded machine
  slows both alike.

- **A repository identity cut short by the git deadline is nothing, not a different repository (T47-003).** `git` runs past the 2 s identity deadline (a loaded machine): a timed-out `origin` lookup fell through to another remote and named a different `Repository`; it now yields no identity, as the module documents. A slow `git` still gives no identity (no `Repository` node), by design.

- **A first write into the memory, knowledge or team folder skipped its forced ask (T47-002).** A `write` into
  `<data_dir>/sentinel/memory/MEMORY.md` while the folder did not exist yet asked only `external_directory`; `--auto`
  approved that and the file was written. The engine dropped a path whose folders did not exist from the guard's view
  (`trust_state::real_paths`); it now resolves the longest existing ancestor, so `memory_file`, `knowledge_file` and
  `team_file` ask in every mode and front end.
- **The web UI seen in a browser (T46, UIB1).** The model picker marked no model when the config named an alias, and its
  per-row thinking buttons did nothing until the row was pressed (T46-001); a chat opened and left without a message
  moved to "Today" (T46-002: a save no longer stamps the time unless messages changed); the picker ran off the top of
  the window on a new chat (T46-003); models were shown by provider and route id (T46-004); a picker stayed open when
  the focus left it (T46-005); Settings said "Changed in this chat" of an unchanged chat (T46-006). Open: the knowledge
  map's overlapping labels (T46-007), Fast mode and Ultracode for Claude models (T46-008, the owner's decision).
- **Settings and new chats (UID-W7).** A setting saved in Settings now reaches the next **New chat** of the same tab
  (it opens a new engine with the config as it is now, as a new tab did) instead of only a new tab; `/config` on
  `sentinel serve` reads the files again, so Settings shows the saved value after a reload and, where the open chat
  started with another one, "This chat still uses …" beside it.
- **Knowledge questions waited behind a build (UID-W7).** Every read shared the store's single connection with the
  writer, so `open examples:.` waited for the whole start build: 1.2 s on the owner's store with history, 11 ms now
  (a read-only WAL connection answers from the last commit).
- **Three flaky tests were product races (UID-W7).** The palette's highlighted row could change under Enter while
  chats and map hits arrived; an Esc right after a picker's click was lost while the picker had not drawn; an ACP
  editor was told "N project items wait" without their names when they waited before the session's snapshot.
- **`claude-subscription` billed as a third-party app (CS2).** A run answered `400 "Third-party apps now draw from
  your extra usage"` where the hermes-agent plugin it was ported from works on the same account. A line-by-line
  comparison with the plugin's source (the subscription diff, the owner's install is the exact
  tree CS1 ported) found what the port did differently, now fixed: the `claude` child inherited a parent Claude Code
  or Agent SDK session's variables (from an Orca or Claude Code terminal: `CLAUDE_AGENT_SDK_VERSION` put
  `agent-sdk/…` in the User-Agent, `CLAUDECODE`/`CLAUDE_CODE_CHILD_SESSION` made it a nested session), which a
  Hermes gateway never has; the relay spoke HTTP/2 to Anthropic (the original: HTTP/1.1); request gzip to
  api.anthropic.com was not ported (now it is, with the original's rejection latch); the inert tool server's protocol
  version was approximated. A test pins the request to the original's for the same input (whole argv in order, every
  child variable and value, forwarded headers, body). Not verified live (no real call was allowed): the owner's check
  is the TUI manual test §32f. The caller name stays `sentinel`, never Hermes'.
- **`SENTINEL_CLAUDE_SHAPE=<file>`** appends, per `claude-subscription` turn, the secret-free shape of what was sent
  and what came back (argv, the child's variable names, header names with protocol values such as the User-Agent,
  the body's structure with every text, token and id replaced by its length, the status and plan-window headers;
  `docs/PROVIDERS.md` §15.9).
- **`scripts/claude-shape-shim.py`** (CS2, live run 2026-12-17): stands in for `claude` through
  `CLAUDE_SUBSCRIPTION_DIRECTSDK_COMMAND` in Sentinel and in the Hermes plugin alike, starts the real one unchanged
  and records the secret-free shape of the request Claude Code built, so the owner can diff a working Hermes request
  against Sentinel's (the TUI manual test §32g). The field-by-field check of the owner's failing run
  (the subscription diff, "Live run 2026-12-17") found no other port difference: the request
  differs from the original's only in the caller name (`cc_entrypoint`), which Sentinel keeps as `sentinel`. Every Hermes chat (`hermes -z` included) is answered by Hermes' long-running gateway, whose environment is fixed
  at its start, so for Hermes the shim needs that gateway stopped for one run (§32g gives the steps); the gateway
  runs the same plugin code that was compared, and the one other thing that can differ is which Claude login it
  hands Claude Code (a pooled or `.env` token vs Claude Code's stored login).
- **`claude-subscription` answers on the plan by default (CS2).** The cause of the "Third-party apps now draw from
  your extra usage" 400 was the caller name: on 2026-12-17, with Claude Code 2.1.332, Anthropic counted Claude Code's
  own `-p` name (`sdk-cli`) against the plan and billed `sentinel` as a third-party app (the owner's run: status 200,
  `5h-status: allowed`, extra usage off). New setting `providers.claude-subscription.settings.caller`:
  `claude-code-default`, the default (Sentinel sets no `CLAUDE_CODE_ENTRYPOINT` and removes an inherited one), or
  `sentinel`; any other value, another product's name included, refuses every request naming the two;
  `SENTINEL_CLAUDE_CALLER` overrides it for one run. With `sentinel`, the 400 message names the setting and the
  command that tries the default. Per the original plugin's README, `sdk-cli` draws the 5-hour window about 1.7x faster
  than a client's own name; this is Anthropic's behaviour and can change. `SENTINEL_CLAUDE_SHAPE` records the caller.
- **`/usage` shows the plan window being spent**: after the plan limits Claude Code reports, the status of the last
  answer in this Sentinel from Anthropic's `anthropic-ratelimit-unified-*` headers (`5-hour window: allowed, 12% used,
  resets …`, `7-day window: …`, `Extra usage: rejected, (out_of_credits)`).
- No test can start the host's real Claude Code: `SENTINEL_NO_REAL_CLAUDE=1` (set by every harness) starts only an
  absolute `CLAUDE_SUBSCRIPTION_DIRECTSDK_COMMAND`, with no `PATH` or install-folder lookup and no fallback from a
  broken pin; `ui/e2e/real-chat.spec.ts` "model and thinking picker" picks an `nvidia/…` model by name instead of the
  last row (now a `claude-subscription` route, which started the real `claude`).
- T45 (security round on SK6, AG4, MC5): `session_search` over every project is a forced ask in
  every mode (refused in plan mode) and hides credential shapes (T45-001); every file of an installed skill counts for
  its hash, file list and scan, `*.pyc` and `__pycache__` included (T45-002); a skill's text cannot close its banner
  (T45-003); the scanner names download-and-run by any shell path, across lines, through `exec`/`eval` and decoders,
  and scans `node_modules` (T45-004); session ids are checked against their file name and quoted (T45-005); deep YAML
  is refused before parsing and TOML errors show no source line in `sentinel mcp import` (T45-006, T45-007); a
  project-only name no longer blocks the user's import (T45-008); a skill changed while its ask is open is not loaded
  (T45-009).
- T42 trust-line findings (security round on trust without a typed code): a project MCP server is re-checked
  right before every start, the manager's own restart after a crash and a remote reconnect included (T42-001), and
  runs in the working directory its trust item hashes and shows, not sentinel's (T42-008); Reject and Forget apply at
  once, also during a turn, stopping the item's server (T42-002); `content not bound` reads every word through
  wrappers and also marks fetching sub-commands, URLs and code-loading variables (T42-003); a link inside an
  installed skill binds its target's content (a folder link marks it not bound, T42-004); `bash` is refused for a
  pending skill reached through `cd`/`pushd` (T42-005); only a front end that shows the trust screen (the TUI) may
  send `Op::TrustDecide` (`EngineDeps::trust_screen`, T42-007).
- T42-006: `@path` in a command is read only from its template and arguments, never from a `` !`…` `` output, and a
  `@path` (typed or in your command) outside the project asks `external_directory` as the read tool does.
- T42-009: a project command named like a built-in once case, `-`, `_` and invisible characters are ignored, or
  starting like `/trust`, `/mcp` or `/skills` (`trust_`), is ignored with a warning; typing a built-in's name and Enter
  always runs the built-in.
- T42-010: MCP tool names, descriptions and schema text are capped (64, 4 096, 1 024 characters, schema 32 KiB) and
  escaped before the model sees them; a cut is marked `[cut by sentinel: N more characters]`.
- T43-006: `/diff`, `/review` and `/security-review` run no program a repository's own `.git/config` names: git is
  refused when that config sets a key that can start one (filters, includes, aliases, credential and ssh helpers, …),
  every other program kind is switched off on the command line, and each git call stops after 20 s.
- T43-008: `sentinel run "/x"` prints command replies with control characters escaped (stdout and stderr), so a
  project file's description cannot write the clipboard or clear the screen.
- T43-002: provider requests (both dialects, model lists, discovery) no longer follow redirects; a 3xx is an error
  naming the target host, so a key header, configured headers and the conversation never reach another address.
- T43-003: `{env:}` variables in `provider.headers` / `providers.<id>.headers` are key variables: hidden from every
  child process, unreadable by a project `{env:}`, redacted in traces.
- T43-007: the verdict keeps `outside_effect` for an MCP call that failed or timed out (it may have acted), and for a
  tool whose server claims `readOnlyHint: true` together with `destructiveHint: true` or with non-bool hints; the rule
  and "annotations are hints, not proof" are in `docs/VERIFY.md`. The class rules do not change.
- T43-004: a provider's error body is read for at most the idle timeout and 64 KiB, and the error text is cut to
  2 000 characters (also in-stream errors), so a stalled or huge error body no longer hangs or floods a turn.
- T43-001: config loader warnings and errors no longer print a value inserted by `{env:}` or `{file:}` or a key
  variable's value; they show the reference (`tui.permission_mode: unknown mode {env:NAME}; ignored`).

- **The team layer's frame, board writes and forge token (T48-008, T48-011, T48-012; T48B).** A directive title holding `</team_directives>` (any case, spacing or full-width
  form) is held until `/team allow`, and every field of the directives block and every team answer passes the web
  engine's S2, so no text closes the block. `/card close` and `/card comment` go only to the forge of the card's own
  host: a project on `gitlab.com` is never written through the GitHub sign-in (unsupported, not queued), and the
  GitHub adapter refuses any repository of another host. The variable `forge.<host>.token_env` names (and every
  config key ending in `_env`, and every `{env:}` in `api_key` or `headers`) is a key variable: no project `{env:}`
  reads it and bash, hooks, MCP and LSP servers no longer inherit it.
- **The forge sign-in token and MCP secrets out of the model's reach (T48-016, T48-018; T48B retest).** `sentinel`
  answers git's credential prompt only for the git process it started, which holds that run's one-time ticket; the
  agent's `bash` running `sentinel` by hand gets nothing. The forge token folder (`forge-auth/`), the MCP sign-ins
  (`mcp-auth/`) and each team's `publish.key` are denied to `read`, `edit`, `grep`, `glob` and `list` and refused to
  `bash` in every mode, even when your own config allows those tools. A variable your config sends to an MCP or LSP
  server under a secret-shaped name (`environment.GITHUB_PERSONAL_ACCESS_TOKEN`) or in a URL's user info or query
  (`?key={env:…}`) is a key variable: a project cannot read it and other children do not inherit it.
  `SENTINEL_GIT_ASKPASS` and `SENTINEL_GIT_ASKPASS_TICKET` are hidden from every child. Known limit, not fixed
  (T48-017): a configured forge host's name is not resolved and checked before the token is sent (0.3.1).

- **The one-word `<TOOLCALL>` tag is neutralised in project and web text (T50-004).** A symbol, heading, path or page
  carrying the Llama-Nemotron tool-call markup reached the model as the template's own call; it is now escaped like
  `<tool_call>`.
- **The guide says what `knowledge.retrieve_tokens: 0` leaves on (T50-005).** A search still gets the map's answer
  (`knowledge.hint`), and the guide's old one-sentence description of it was stale; only `knowledge.hint: false`
  turns that off.

## [0.2.0] - 2026-12-07

### Added

- Verdict user guide and live measurement (v0.2 V10): `docs/VERIFY.md` (classes, flags, gaps, every `verify.*` key,
  exit codes, `nemo trace`, what is not detected, gaming limits), a README section, the `turn_end` stdin `verdict`
  field and ledger v2 fields in `docs/EXTENSIONS.md`, TUI manual scenario 23. `eval/run.py --check-visible` puts each
  task's visible check in `verify.command` (`task.json` `visible_check`, else `check`); the runner also records the
  session and reminders by kind and copies the trace file. M2 report `docs/eval/verdict.md` (120 paired runs, 3
  models): `verify.remind` stays off ("measured, no effect"), the compaction digest is kept, the report stays on,
  0 of 742 tree scans capped; two findings proposed, not applied (a build that writes into the project reads as
  `unchecked`; T38-002 flags the sources a C/C++ check compiles).
- Markdown that looks good (v0.2.1 W1 §A): the TUI renders GFM tables with box borders,
  aligned columns and wrapped cells (a stacked `name: value` layout when a grid does not fit), held back as one
  `⋯ table (N rows)` line while they stream so they appear whole; headings without `#` (H1 bold with a `━` line, H2
  underlined, H3 bold, H4–H6 bold italic); `•`/`◦`/`▪` bullets with later paragraphs indented under the item; link
  URLs after the text, `[image: alt]`, `<br>` as a line break; code inside a `┌ lang` … `└` frame. The renderer now
  strips control characters, bidi controls and line separators itself.
- Permission modes, engine side (v0.2.1 W2 §B): `manual`, `accept-edits`, `plan`, `auto`,
  `yolo` in `PermissionManager` (a base layer under the rules that a project rule cannot lift, plan mode's hard edit
  deny with session "always" approvals ignored, a yolo step that keeps the doom-loop, `exit_plan`, trust and
  config-file asks). `Op::SetMode{mode, approve}` changes the mode at once; with `approve` it answers only a pending
  `exit_plan` request. Plan mode: the `exit_plan` tool (always asks), the plan reminders, `/learn` refused. The `plan`
  agent is now plan mode (`agent.plan` ignored, `--agent plan`/`default_agent: plan` start build in plan mode).
  `tui.permission_mode` (non-project layers only, never `yolo`), `nemo_core::spawn_with_mode`. `nemo run` and
  `spawn` stay in `auto`; the F2 request is unchanged.
- Permission modes on the command line (v0.2.1 W3 §B4, §B7): `--permission-mode
  manual|accept-edits|plan|auto` for the TUI and `nemo run`, and `nemo --yolo` for the TUI, refused (exit 2) as root
  without `IS_SANDBOX=1`, outside a git repository, with a subcommand or with `--permission-mode`. The TUI now starts
  in `manual` (or `tui.permission_mode`); `nemo run` stays `auto`, so `nemo run --auto` is unchanged. A headless plan
  run (`--permission-mode plan` or `--agent plan`, exit 2 with `--auto`) rejects asks with feedback and prints the
  plan on stdout.
- Permission modes in the TUI (v0.2.1 W4 §B4–§B6): Shift+Tab (`tui.keybinds.mode_cycle`)
  cycles `manual → accept edits → auto → plan → manual` (yolo between auto and plan with `nemo --yolo`), never while a
  dialog, the feedback editor or the picker is open; the mode is the first word of the status line (` YOLO ` in
  reverse video, with a transcript notice on entering it); the model's plan is drawn as markdown in its `exit_plan`
  row with a **Plan ready** dialog that approves it in manual (`m`/Enter), accept edits (`e`), auto (`a`) or yolo
  (`y`), or keeps planning (`r`, `f` with feedback). Tab no longer offers `plan` and does nothing with only `build`.

- Plan mode plans first and changes nothing (T39-001 P1): in plan mode `bash` runs
  only commands nemo can prove read-only (a fixed list: `ls`, `cat`, `rg`, `git status`/`log`/`diff`…, no `>`, no
  substitution, no writing flag such as `find -delete` or `git diff --output`), without a dialog; any other command is
  denied unasked with `Permission denied: plan mode … describe this step in the plan instead`, whatever your rules or
  earlier approvals say. `todowrite` is hidden and denied. A new `ask_user` tool (plan mode, top level only) asks you a
  question with up to four options and waits; at most three per turn. The plan reminder is rewritten and sent with
  every message and after every 5th step. `exit_plan` refuses a plan without numbered steps, and refuses every plan
  after a tool call changed a file while planning until you leave plan mode.
- The TUI's **Question** dialog for `ask_user` (the V0.2.1 plan-fix design, P2): the question and up to four
  options, escaped and capped; `1`–`4` pick an option, `o` types an answer, `r` cancels and ends the turn. Every key
  sends a reject with the answer as feedback, so none approves a permission, a trust ask or a plan. The **Plan ready**
  dialog's first line now says `No file changed while planning`.
- The TUI names the agent (editor title, status line) and offers `tab agent` on the welcome screen only when there is
  more than one primary agent: with `build` alone, where Tab does nothing, none of them shows (owner request item 14).
- `ask_user` in every mode (the V0.2.1 ask-user design, A1): the TUI's model may ask you one question with up to
  four options in manual, accept edits, auto, yolo and plan (`EngineDeps::questions`, set by the TUI), with one
  system-prompt line saying when; at most three per turn. `nemo run` never offers it outside plan mode, so its request
  (the eval suite, the benchmark runner) is unchanged; subagents and `/learn` never get it; `"ask_user": "deny"` turns
  it off. Plan mode now also asks before a read-only command that reads a `.env` file or a path outside the project,
  and `exit_plan` sees deletions while planning.
- Advisory reminder (v0.2 V8 §B5): with `verify.remind: true` (default off), a
  top-level turn about to end `unchecked` or `failing` with no declared check gets one `<system-reminder>` (the
  path of the last change, or the program and exit of the failed run) and one more step, emitting
  `Reminder{kind: verdict}`; never twice in a turn, never in a subagent, never for `no_change`. A project config
  cannot turn it on. The default request is unchanged (F2 pin).
- Verdict surfaces (v0.2 V5): the TUI status line shows the last turn's verdict (`✔ verified`, `· checked`,
  `! unchecked`, `✘ failing`, `∅ no change`, `⚑` flags, `?` gaps), a dim summary line follows the answer, and Ctrl+G
  (`tui.keybinds.evidence`) toggles an evidence panel with the last change, the last run, the check, flags and gaps.
  With `verify.strict: true`, `nemo run` also exits 4 (as for a failed declared check, V6) when the verdict is `failing`, `unchecked` or `no_change`. the benchmark's summarize script (`verdict=` in
  `result.txt`, a column in `summary.md`) and `eval/run.py` (`results.json`, a column in `results.md`) record the
  verdict.
- Truthful context (0.2 package V7 §B6): a compaction summary now ends with a
  `<trace-digest>` block written by the harness from the evidence trace (the session's last 8 changed paths and last
  8 runs with exit codes, the last declared check, the turn's flags; ≤ 600 tokens, snapshot-tested), and the `task`
  result carries the child's verdict as `evidence="verified|checked|unchecked|failing|no_change"`. The verdict's
  `compacted`, `truncated` and `subagent_unknown` gaps are covered end to end. The default request is unchanged (F2
  pin).

- Model and thinking picker (v0.2 U4): `/model` or `/models` alone opens a picker in the TUI with the table's models
  (context size, `no thinking`, the table's note, `(current)` on the model in use) and a thinking row; ↑/↓ choose the
  model, ←/→ the level (`off`, the `low`/`medium` budgets that model was measured to honour, `high`), Enter applies
  both in one `SetModel`, Esc or Ctrl+C cancels without quitting. A line says when the current agent pins its own
  model. The status line shows `thinking n/a` on Bolt. `models` is a reserved command name.
- Declared check (0.2 package V6 §B4): `verify.command` (and `nemo run --check CMD`)
  runs with `sh -c` in the project root once per completed turn, after the `turn_end` hooks, with the hook environment
  (no API-key variables) and `verify.timeout_ms` (default 300 s); exit 0 makes the verdict `verified`, anything else
  `failing`, and `nemo run` exits 4 when it fails. A `turn_end` hook that exits 0 counts as a check (`hook:<id>`);
  `turn_end` stdin gains the provisional `verdict`. A `verify.command` from a project config is project code: asked
  once (`project_code`), rejected under `--auto`, never in place of yours, dropped with `extensions.project: false`.
  A turn that changes a file the check's command names (`sh check.sh`) is flagged `protected_written` (T38-002);
  `--check` turns `verify.report` on for its run, so it always runs and decides exit 4 (T38-003); a project's
  `verify.protected` and `deliverables` add to the user's lists instead of replacing them (T38-001), and its
  `verify.ignore` is dropped with a warning (it would hide directories from the tree scan, T38-004).

- Thinking levels, engine side (v0.2 U3): `Op::SetModel` can set thinking and a session `reasoning_budget` in one
  step; the budget is kept in the session file (optional key, format stays 1), survives Ctrl+T and resume, and is sent
  only to models whose `ModelInfo::verified_budgets` list it (U0's measurement: 1024 on Ultra and Super-VL, 4096 on
  Ultra, Omni and Lightning); a `SetModel` with a budget its model does not list is refused. `SessionStarted` now carries `thinking`
  and `reasoning_budget` (fixes the TUI showing `thinking on` for a session that starts with thinking off), rides
  protocol 4; the status line reads `thinking off|low|medium|high`.
- Trace replay and the M1 measurement (0.2 package V4 §B1 "Replay", §C M1):
  `nemo trace show SESSION` prints a trace as a table; `nemo trace replay FILE… [--json] [--root DIR] [--protected
  GLOB]` recomputes each turn's verdict from a trace file or from a `--format json` event stream of any protocol (no
  working-tree delta there: shell writes are read from the command and the verdict carries `tree_unobserved`). Both
  need no config or API key. `nemo --version` prints `trace format 1`. `eval/verdict_replay.py` replays the stored
  benchmark and eval streams offline; the report `docs/eval/verdict-replay.md` finds every M1 threshold met (go).

- Turn verdict (0.2 package V3 §B3): every turn that ends `completed` or `max_steps`
  gets a verdict computed from the evidence trace, not from the model's text: `verified`, `checked`, `unchecked`,
  `failing` or `no_change`, with flags (`protected_written`, `deliverable_missing`, `vcs_restore`,
  `lsp_errors_unresolved`) and gaps. It is emitted as `turn_verdict` right before `turn_finished`, printed by
  `nemo run --format text` as one `[verdict] …` stderr line, written to the trace, and kept in the ledger, now `v` 2
  (`verdict`, `verdict_flags`, `check`, `changed_files`, `tool_timeout_ms`). `nemo learn` prints an evidence line per
  model and still reads `v` 1 lines. New keys `verify.report` (default on), `verify.protected`,
  `verify.deliverables`; a project config cannot set `verify.trace`, `report`, `remind` or `strict`. Exit codes and
  the model's requests are unchanged.
- Thinking-budget check (v0.2 U0): `eval/thinking_budget_check.py` measures whether `reasoning_budget` 1024 and 4096
  cap reasoning on each hosted reasoning model (28 calls; `--dry-run` calls nothing); the result table is in the Nemotron research note, §4.
- Pacing after 429 bursts (V9): after 3 rate limits in a row the RPM limiter halves its rate for 60 s, and the
  `Retrying` message says so. Needs `provider.requests_per_minute` (default 30).
- Event protocol 4 (v0.2 V2): `AgentEvent::TurnVerdict { verdict }` and `ReminderKind::Verdict`, with the verdict types
  (`Verdict`, `Evidence`, `Flag`, `Gap`, `CallRef`, `CheckRef`, `CallClass`, `ExitStatus`) in the new module
  `nemo-protocol/src/verdict.rs`. `nemo --version` prints `event protocol 4`. Nothing emits the new event yet; consumers
  that ignore unknown event types are unaffected.
- Evidence trace (0.2 package V1 §B1–§B2): every session writes
  `<data_dir>/traces/<session>.jsonl`, one typed record per turn, tool call, hook, reminder, compaction and subagent.
  A tool call's record holds its class (`change`, `run`, `look`, `read`, `other`), project-relative paths, the
  programs and redacted command of a `bash` call, its exit status, and the files whose modification time moved during
  a `bash` call (a bounded scan of the project). No tool output, model text or prompt is stored; key variables,
  `Bearer` and `nvapi-` tokens and heredoc bodies are redacted. New keys `verify.trace` (default on) and
  `verify.ignore`. Nothing model-facing changes.
- TUI scrolling (v0.2 U1): the mouse wheel scrolls 3 lines (mouse capture, new key `tui.mouse`, default true; select
  text with the terminal's bypass modifier, e.g. Shift+drag), PageUp/PageDown move a page (screen height − 2), new
  keybinds `messages_first` (`ctrl+home,alt+pageup`) and `messages_last` (`ctrl+end,alt+pagedown`; Alt first on
  macOS), a scrolled view stays put while output streams, and the editor's top border shows how far the live end
  is.
- Slash-command popup in the TUI (v0.2 U2): typing `/` while idle lists the matching built-in, user and project
  commands with their descriptions (prefix match, at most 8 rows, project rows marked `project` and shown escaped);
  ↑/↓, Tab completes, Enter runs a no-argument command at once, a project command on the second Enter, Esc closes.
  New TUI API `AppState::set_commands(Vec<CommandInfo>)`.
- `ask_user` system-prompt line reworded from the A4 API check (`docs/eval/ask-user.md`): the model checks whether the
  request says what to build, where it goes and what it must contain, and asks first if not. Lightning now asks in 1
  of 3 vague runs through the tool and in text in the other 2 (0 of 2 before); no model asks on a precise request.

### Fixed

- T40-009: `nemo run --format text` no longer passes terminal escape sequences from model, tool or project text to
  stderr: `[question]` and its options, `[permission] rejected`, `[tool]`, `[tool error]`, `[error]`, `[failed]`,
  `[retry]`, `[verdict]` and the doom-stop line show controls and bidi marks escaped (`nemo_tui::visible`). Stdout and
  `--format json` are unchanged.
- Plan mode and `ask_user` (T40-001..006): a bare `cd`, `jq`, `rg -L`/`find -L`, `git grep`/`git show` and patch
  output of `git diff`/`git log` ask; `git` is denied in a repository whose config names a program or has submodules;
  parallel `ask_user` calls share the 3-per-turn limit; `exit_plan` runs after its step's other calls and also sees
  a write with its time set back, entries created under skipped directories, and `.git/config`/`.git/hooks`.
- A passing build-and-test that writes into the project (`cc -o run_tests … && ./run_tests`, a `cargo test` that
  rewrites `Cargo.lock`) no longer leaves the turn `unchecked` (T41-001): a `bash` call that changed files and
  exited 0 is also the run after its change when its command ends in one simple command whose program it ran, not
  look-only and not a file tool, with no `||`, background `&`, pipeline or output redirection (`docs/VERIFY.md` §1
  rule 6). A write after the run (`./run_tests && sed -i … src.c`), a failing or masked exit, `cp`/`mv`/`cat >`/an
  editor stay `unchecked`; protected and deliverable flags are unchanged. Replayed over the M2 traces: 19 of 50
  passing turns `unchecked` before, 0 after; 12 of 16 verdict reminders no longer fire. The M1 replay is unchanged.
- The declared check's named files that count as protected (T38-002) are narrowed to the files the check executes
  and test-like files, never its `-o` output (T41-002): a C/C++ check no longer flags the sources it compiles (18 of
  18 false `protected_written` in M2). A model that rewrites the check script or its tests is still flagged.
- A long streaming answer no longer re-highlights every code line on each frame (T40-010): the markdown renderer keeps
  the highlighted, wrapped rows of finished code lines (per thread, by language, width and gutter) and resumes
  syntect from the saved state for a fence still growing. 200 KB with a 2,000-line open fence: 221 ms → 2.2 ms per
  frame in release; 2 MB: 2.2 s → 18 ms. What is drawn is unchanged.
- A write followed by a no-op (`… && :`, `&& exit 0`, `&& command true`, `&& nice true`) is no longer its own run
  (T40-007: wrappers are read through, shell builtins never count), and a check's `*_tests`/`*-tests`/`*_specs`/
  `*-spec`/`*Spec` test files are protected (T40-008); the M1 and M2 replays are unchanged.
- `eval/run.py --check-visible` also passes the task's `protected` list as `verify.protected` (measurement only).
  Replayed with it, both M2 `check` runs that were `verified` but failed the hidden check carry `protected_written`.

## [0.1.0] - 2026-11-21

The first release. It describes what 0.1.0 is, not a diff against anything earlier.

### What nemo is

NeMoSentinel is a terminal coding agent written in Rust; the binary is `nemo`. It has an interactive TUI, a headless
mode for scripts, an MCP client and layered JSONC configuration. Its tools, permission rules and config shape follow
OpenCode 1.x.

It talks **only** to NVIDIA Nemotron models of generation 3 or newer, through the NVIDIA OpenAI-compatible API
(`https://integrate.api.nvidia.com/v1`). The built-in model table holds `nvidia/nemotron-3-ultra-550b-a55b` (the
default), `nvidia/nemotron-3.5-super-vl-120b-a12b`, `nvidia/nemotron-3-nano-omni-30b-a3b-reasoning`,
`nvidia/nemotron-3.5-lightning-30b-a3b` and `nvidia/nemotron-3.5-bolt-e4b`. Any other `nvidia/nemotron-3*` id is
accepted (except embedding, safety and parse models); every other model is refused at startup. macOS and Linux only.

Install: `cargo build --release` (binary `target/release/nemo`); there is no installer or package.

### Commands

- `nemo`: the TUI in the current directory. `--continue` resumes the newest session of this project, `--session <id>`
  a given one; `--model` and `--agent` choose the model and the primary agent.
- `nemo run <prompt>`: one turn headless. `--format text` (answer on stdout, tool and error notes on stderr) or
  `--format json` (one event per line). `--auto` answers permission asks with "once"; without it every ask is
  rejected. `nemo run "/name args"` runs a custom command.
- `nemo models`: the supported Nemotron models the API offers (needs the key).
- `nemo extensions`: every agent, command, skill, hook, plugin and LSP server found, where it comes from and its
  status, then `learned.md` and the config warnings (no key needed).
- `nemo learn [--days N] [--mode tui|run|all] [--json]`: a report of the local failure ledger (no key or config
  needed).
- `nemo --version`: the crate version, the contract versions and the licence (see "Contract versions").

Exit codes of `nemo run`: `0` the turn finished (completed, rejected, interrupted or max steps); `1` the turn failed
(including no answer and no tool call after the reminders), the engine stopped without finishing it, or a startup
error (config, API key, model id, session); `2` invalid command line; `3` `--auto` stopped a doom loop (one failing
call rejected 5 times). `nemo extensions` exits 1 when the config cannot be loaded.

TUI: streaming markdown with syntax highlighting, collapsible reasoning, tool rows with diffs, a prompt editor
(`@path` attaches a file, prompts typed during a turn are queued), the permission dialog, a status line and retry
banner, Tab to cycle primary agents, Esc to interrupt, configurable keys (`tui.keybinds`). Built-in slash commands:
`/compact`, `/thinking`, `/model <id>`, `/agent <name>`, `/exit`, `/quit`, `/learn`, and `/<name>` for custom
commands.

### Built-in tools

`read`, `write`, `edit`, `bash`, `grep`, `glob`, `list`, `todowrite`, `webfetch`; `skill` is offered only when a skill
exists and `task` only when a subagent is defined. Long output is truncated with a spill file. `edit` has OpenCode's
fallback matching, batch `edits`, the closest block on a miss, a listing of multiple matches and a warning when a
declared name disappears. Missing paths get "Did you mean …"; string arguments of number and boolean fields are
coerced. `bash` appends the exit code to its output, kills the process group on timeout (default 120 s), and stops the
background jobs it started when `nemo` exits normally.

### Permissions

Every tool call is checked against an ordered list of `allow`/`ask`/`deny` rules (tool key, then a pattern such as a
bash command or a path); the **last** matching rule wins. The default rules start with "allow everything", so `edit`,
`write` and ordinary `bash` commands run **without asking**. What asks by default: paths outside the project
(`external_directory`), reading `.env` files (not `.env.example`), the doom-loop guard, project code and project MCP
servers, and `edit`/`write` of nemo's own config files. Dialog answers are once, always (for the session) and reject
(with optional feedback). Path rules match both the written and the symlink-resolved path.

The bash permission check parses the command with tree-sitter-bash and checks one pattern per simple command wherever
it sits (pipelines, lists, subshells, `$(…)`, backticks, process substitution, control flow, heredoc bodies). It fails
closed: anything it cannot read safely, and code fed to an interpreter on stdin, is marked and **always asks**, whatever
the rules say (a `deny` still denies). "Always" for `bash` is offered only for a list of common programs, as
`program [subcommand] *`.

### Configuration

JSONC files named `nemosentinel.jsonc` or `nemosentinel.json`, in layers from lowest to highest precedence: global
(`~/.config/nemosentinel/` or `$XDG_CONFIG_HOME/nemosentinel/`), the file named by `NEMO_CONFIG`, the project (every
directory from the git root down to the current directory), inline JSON in `NEMO_CONFIG_CONTENT`, then the `--model`
and `--agent` flags. Objects merge by key; arrays and scalars replace. `{env:NAME}` and `{file:path}` are substituted.
Unknown top-level keys are warnings, never errors. The API key comes from `provider.api_key`, then the variables in
`provider.api_key_env` (default `NVIDIA_API_KEY`), then `provider.env_file`; it is never written to logs or sessions.
Agents (`build`, `plan` and your own), custom commands, per-model overrides and `fallback_models` are configured here.
Logs go to `~/.local/state/nemosentinel/log/nemo.log`, sessions to `~/.local/share/nemosentinel/sessions/`.

### MCP

Local (stdio) and remote (streamable HTTP) servers, static headers, tools named `<server>_<tool>`, `list_changed`
refresh, a per-call timeout, server instructions in the system prompt, and detection of a dead server (reported
`Failed`, its tools removed). A project's MCP servers start only after you approve them (see "Trust").

### Agent loop tuned for Nemotron

- The loop continues while the model calls tools; `finish_reason: stop` alone is not trusted. Tool calls of one step
  run in parallel; invalid calls get the error as their result.
- Reminders: a tool-less answer that is empty, writes tool-call markup as text, announces a next step without doing it,
  follows a failed command, or is degenerate text gets one `<system-reminder>` and another step instead of ending the
  turn. Notes are appended to tool results after five edits with no `bash` run, and after three identical errors of one
  tool. An empty final answer fails the turn; it never counts as completed.
- Retries: 5xx, timeouts and transport errors are retried with backoff (2 s doubling, cap 30 s, `provider.max_retries`
  default 5), also when the stream breaks mid-answer before any tool call (the partial output is dropped).
- Rate limits: a 429 (or 503 with `Retry-After`) is waited out, honouring `Retry-After` up to 120 s, for up to 15
  minutes per request; it does not count toward `max_retries`. A client-side limit of 30 requests per minute is on by
  default (`provider.requests_per_minute`).
- A reply cut off at the output limit is kept and the model is asked to continue; three cut-offs in a row fail the turn.
  An empty cut-off reply is retried once with thinking off.
- Doom-loop guard: the third identical call in a row, or an identical call that already failed twice, asks permission.
  Under `--auto` such a call is rejected with advice, and the fifth rejection ends the run with exit 3.
- On the last allowed step the tools stay offered but are refused, and the final answer is shown with tool markup
  stripped. Auto-compaction when the context nears the window; `/compact` by hand; optional pruning of old tool output.
  Unavailable models fall back to `fallback_models`. Esc keeps the partial answer.

### Extensions

All are off until you add a file or a key; guide in `docs/EXTENSIONS.md`.

- **Markdown agents and commands** in `.nemosentinel/`, with frontmatter (a bounded YAML subset).
- **Skills**: `SKILL.md` folders, offered to the model through the `skill` tool (at most 50).
- **Subagents**: a `task` tool runs a child session of a subagent with the caller's asks and denies, one at a time.
- **Hooks**: shell commands on `session_start`, `pre_tool`, `post_tool` and `turn_end`; Claude Code's stdin field
  names; exit 2 blocks a call, appends a note or continues the turn (at most 3 times).
- **Plugins**: directories bundling agents, commands, skills, hooks, MCP and LSP servers (`plugin.jsonc`), with a
  whitelist of config keys a plugin may set.
- **Failure ledger and `/learn`**: one line of counts per finished turn in `<state_dir>/learn/ledger.jsonl` (no
  prompts, answers, arguments or paths), reported by `nemo learn`; `/learn` asks the model to propose lines for
  `.nemosentinel/learned.md`, written only after an ask and loaded with a 4 KiB cap.
- **LSP diagnostics** (off by default, `lsp.enabled`): errors from a language server appended to the result of an
  `edit` or `write`. Built-in entries for rust-analyzer, clangd, pyright, the TypeScript server and gopls, used when on
  `PATH`.

Read as they are from other tools: OpenCode's `.opencode/` agents, commands and skills (V1 and V2 fields), Claude
Code's `.claude/agents/`, `.claude/commands/`, `.claude/skills/` and `.agents/skills/`, and Claude Code plugin
directories (`.claude-plugin/plugin.json`: agents, commands and skills only). Unsupported fields are ignored with a
warning; a field that could restrict tools makes nemo skip the file. Not read: `opencode.json`, `CLAUDE.md` (unless
listed in `instructions`), `.claude/settings.json`, OpenCode JavaScript plugins, Claude Code plugin hooks and
`.mcp.json`, and the user-level `~/.claude/`, `~/.agents/`, `~/.config/opencode/`.

### Trust rules for project-supplied files

A project's files (its config, `.nemosentinel/`, `.opencode/`, `.claude/`, `.agents/`, project plugins) come with the
repository, not from you.

- Project code asks before it runs: a project MCP server before it starts, a project hook once per session, a project
  command's `` !`cmd` `` each time, a project LSP server's command before its first start. The ask shows the whole
  entry, the environment variables it read and the SHA-256 of each file the command names inside the project.
- **Typed-code approval**: such an ask is approved only by typing one of two fresh 4-letter codes shown in the dialog
  and pressing Enter. Pasted text, a held key, a code that arrives faster than a person types, or a stray `o`/Enter
  approves nothing. Ordinary asks keep a single key, which acts only once the dialog's end is on screen and waits
  750 ms when you were typing as it opened.
- Only you, or rules in a non-project layer, can approve project code; `--auto` always rejects it. "Always" covers
  that entry with exactly that content for the session; a changed bound file, or the model's `edit` of one, asks again.
- A project config cannot set `provider` (it could redirect the key), `extensions` or `default_agent`, cannot read the
  key through `{env:}`, and cannot reach files outside the project (`{file:}`, `instructions`, paths, symlinks).
- A project's permission rules only add restrictions: nemo's default asks and your own rules are a floor it cannot
  loosen.
- No process nemo starts inherits the key's variables. `extensions.project: false` in your own config skips project
  extension files, hooks and LSP commands.

### Contract versions

`nemo --version` prints:

```
nemo 0.1.0
event protocol 3, config schema 1, session format 1
Copyright (C) 2026 rpribau. GPL-2.0-or-later; there is NO WARRANTY (see LICENSE).
```

Event protocol 3 is the JSON-lines stream of `nemo run --format json` (`protocol_version` in its first event). Config
schema 1 is the optional top-level `version` key (a newer one is a warning). Session format 1 is `format_version` in
session files (a newer file is refused whole). The failure ledger carries its own format in each line (`"v": 1`). The
permission model and the built-in tool definitions are frozen without a number, by pinning tests.

### Licence

GPL-2.0-or-later, copyright (C) 2026 rpribau (`LICENSE`). Some prompts and tool descriptions are copied or adapted
from OpenCode under the MIT licence; `NOTICE.md` names them and reproduces OpenCode's notice. The licences of the
linked Rust crates are in `THIRD-PARTY-LICENSES.md`.

### Known limits

Stated plainly; the evidence for each is in `docs/EXTENSIONS.md` §11 and §15, the 0.1 checklist (LIMIT rows)
and `docs/ARCHITECTURE.md` §7.

**Trust rules** (`docs/EXTENSIONS.md` §11, "Known limits of the trust rules in 0.1"):

1. **Under the default rules `bash` is allowed, so a prompt-injected model can run any command as you.** Any file the
   model reads (a README, `AGENTS.md`, a skill, a web page, tool output) can carry instructions. If the model follows
   them it can read anything you can, send it anywhere, and write nemo's global config, whose hooks then run unasked
   in every project, `--auto` runs included. Nothing in the trust layer stops this, and `extensions.project: false`
   does not help. Set `"permission": {"bash": "ask"}` in your global config and use the sandbox (`sandbox/`) for
   repositories you do not trust. A program running as you in the same tmux session can also read a trust code off
   the screen and type it slowly enough to pass.
2. With LSP turned on, built-in servers run project code by their nature (rust-analyzer build scripts and proc macros,
   `.cargo/config.toml` wrappers, TypeScript server plugins) without an ask.
3. A relative `PATH` entry, a relative `NEMO_CONFIG`, or relative `plugins.paths`, `skills.paths` or `{file:}` in
   `NEMO_CONFIG_CONTENT` resolve inside the project, whose files are then trusted as yours.
4. A project `{env:NAME}` of any variable except the key's is expanded: in an agent prompt or command template its
   value reaches the model without an ask.
5. `--auto` approves every ask except project code, `external_directory` included: the model can read and write files
   outside the project.
6. Trust approvals and "always" answers are not remembered across sessions; headless runs reject every trust ask
   unless a non-project rule allows it.
7. A non-project `project_code` allow rule matches by pattern: it approves a project entry whatever `env` or
   `initialization` the project gives it.
8. `nemo learn` prints tool names the model wrote as they are, terminal escape sequences included.
9. **An approval binds the config entry and the files its command names as words, not everything they run.** Scripts
   those scripts call, modules an interpreter loads, packages `npx` fetches, files a program reads by itself
   (`Makefile`, `package.json`), paths joined to options, relative paths after `cd`, files outside the project or over
   16 MiB, and every file of an unparsable command can change after approval. Programs that run a string as shell code
   by themselves (`watch`, `flock -c`, `awk 'BEGIN{system(…)}'`) are not recognised. `bash` and other processes can
   change a bound file without an ask.
10. **A process nemo starts can read the key from nemo's own environment** (`ps -wwE`, `/proc/$PPID/environ`), and
    the key under another variable name or on disk is passed on or readable. Only the `api_key_env` names are kept from
    children.
11. Look-alike characters (Latin `c` against Cyrillic `с`) are shown as they are; bidi text may be reordered by the
    terminal; a glyph the font lacks may draw as nothing.
12. **The single-key dialog of ordinary asks can still take a key you did not mean for it.** A lone ask that opens
    after 1 s of idle keyboard answers the next approve key, also the next letter you type (`a` = always); an ask that
    opens while you type takes the next approve key after a 750 ms pause. The wait is measured when nemo writes the
    dialog, not when the terminal shows it, and focus is tracked only on terminals that send focus reports.
13. **Between 28 and 34 columns the two trust-code lines look the same**, so you cannot tell "once" from "session";
    widen the terminal to 35 columns or more. Below 28 columns only reject and feedback work.
14. **While a trust dialog's input is paused, `r` and `f` still act**: a key typed then can reject the ask (the hook is
    disabled for the session) or turn the rest of your typing into feedback.
15. **A trust ask that follows an answer pauses its input for 1 s**; codes typed sooner are dropped. Five start-up
    hooks take about 11 to 17 s to approve.

**Other limits declared for 0.1** (the 0.1 checklist, LIMIT rows, and `docs/EXTENSIONS.md` §15):

- `bash` is not covered by path rules (only its working directory is checked), and it can write nemo's config files,
  `learned.md` and your global config without an ask; only `edit`/`write` ask.
- Windows is not supported: commands, hooks and substitutions use POSIX `sh`; no Windows run was made.
- A `nemo` killed by a signal leaves `bash` background jobs running; a normal exit stops them.
- MCP servers are not reconnected after they die; non-text MCP results are dropped. No OAuth, legacy SSE, resources or
  prompts.
- No reasoning cap by default for any model (set `models.<id>.reasoning_budget`).
- The rate-limit budget (15 min) and the `Retry-After` cap (120 s) are constants.
- Context-overflow errors are recognised by guessed phrasings (no overflow error was observed live); auto-compaction
  from usage runs first.
- The TUI keeps showing the text of a stalled attempt after a retry and shows nothing when a reminder fires; a
  resumed session shows an empty screen; no mouse scrolling; `tui.theme` is ignored (a warning says so).
- A permission dialog can go stale after an interrupt when 1024 events are queued.
- Session files are rewritten whole after every step.
- Models do not use batch edits; the "verify your edits" note has no measured effect; the destructive-edit warning
  also fires on legitimate renames; the "newString is already in the file" hint can fire on a lone `}`.
- A Bolt model id not in the built-in table does not get its thought-block routing.
- Extensions are read at startup only (restart after a change). Skills: at most 50, descriptions cut at 250
  characters and not escaped, no `/skill-name`. Subagents: one at a time, no nesting, not saved, no built-in ones, no
  TUI view of a child's transcript. Hooks: four events, no JSON output, cannot change arguments, `session_start` exit
  2 acts as exit 0, hooks of parallel calls run at the same time. Plugins: no install command, registry or signing.
  `/learn` counts start empty in a resumed session. `/learn` does not ask for a trailing newline and nothing adds
  one, so a later append can join the last line to the new one (seen once: the line written had none). `/learn` can
  write generic advice instead of a project-specific instruction (seen once on Lightning). LSP: the first edit of a file type gets no diagnostics, errors of
  the edited file only, changes by `bash` are not seen, one root per project, a broken program on `PATH` is reported
  as enabled. A project `learn.ledger: true` turns the ledger back on when you turned it off.
- No snapshots of the working tree and no `/undo`: only sessions are saved.
- No packaging (`cargo build --release` is the install path), no CI (the gate is run by hand), no git remote.
- The bug rounds T9, T11, T13, T15, T16 and T17 have no summary file recording each bug's final status.
- Benchmark runner residuals (shared verifier networks, two 8 GB trials cannot run together, CPU not guarded) are
  recorded in the benchmark's step-2 prep note.

**Not verified:**

- Real terminals: besides the automated TUI tests (insta snapshots of the rendered screen, and PTY tests that read the
  screen with vt100), one terminal on macOS only: on 2026-11-21 the owner ran the 17 scenarios of
  the TUI manual test by hand with a real model and the installed 0.1.0 binary and reported no differences (two
  steps in a variant adapted to that install). Other terminal emulators and Linux terminals were not tested.
- Linux was not run as a host: the gate runs on macOS; Linux was exercised only inside the benchmark containers (by the
  pre-extensions build below). Windows was never run.
- Real language servers: LSP is tested against a fake server; the one real rust-analyzer test is ignored because the
  component is not installed on the test host.
- A CA-less Linux image for the TLS-root fallback of `webfetch` and MCP HTTP.

**Measured results:**

- Terminal-Bench 2.1, a subset of 55 eligible tasks of 89, one trial per task, model
  `nvidia/nemotron-3.5-lightning-30b-a3b`, nemo commit `4d8896a` (before the extensions were merged): **11 PASS /
  44 FAIL, 20.0 %** (the tb21 baseline report). The pass audit found all 11 passes to be real solutions
  (the tb21 pass audit). OpenCode 2.2.7 with the same model and setup: 13 real passes of 15 reported,
  24.1 % of 54 scored trials; the difference (3 tasks against 1) is not significant (McNemar p = 0.625,
  the tb21 OpenCode report and its pass audit). Caveats stated by those reports: the numbers are **not comparable**
  with published Terminal-Bench scores (restricted agent network with a documentation allowlist and the Context7 MCP
  server, a two-phase verifier network, arm64 images built locally, a non-random subset, one trial per task so no
  meaningful confidence interval, `--auto` with a step cap of 200), and 25 % of agent time went to NVIDIA rate-limit
  backoff, which counted against each task's time limit.
- Extension measurement round (`docs/eval/extensions.md`, 340 paired runs; pass-rate verdicts mean "no large
  regression", the samples cannot show small effects): skills keep as designed (Ultra loaded the skill 10/10 and
  passed 10/10 vs 0/5; Lightning loaded 0 of 20, inconclusive for a text fix, so must-follow rules belong in
  `AGENTS.md`; experimental on Bolt, tool calls written as text 3/24 vs 0/24, p = 0.23). Subagents keep: 0 `task` calls
  in 18 runs, +296 prompt tokens per request. `turn_end` hook keep as opt-in, not recommended: 0 continuations, and 0
  false completions in 24 control runs to rescue. `learned.md` keeps loading by default (6/6 vs 6/6 on both models);
  the `/learn` template now names the absolute `learned.md` path, the line format and that no commands can run (not
  re-measured). LSP stays off by default and not recommended: 1 diagnostics block in 48 C/C++ runs, E8 wording
  inconclusive; clangd needs `compile_commands.json` or `compile_flags.txt` (documented). Not measured: the Rust LSP
  arms (rust-analyzer not installed), Python and TypeScript LSP, whether delegation lowers the caller's context, and
  whether the hook rescues false completions. The Rust LSP arms are accepted as not measured for 0.1 by the owner's
  decision of 2026-11-21 (LSP is off by default).
