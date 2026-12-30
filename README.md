<div align="center">

<img alt="The Haecceity mark: a woman printed in black ink whose face is a mosaic of square tiles, and close behind her a second woman printed in red in large pixels." src="docs/assets/splash.png" width="800">

# Haecceity

**An agent harness for your terminal and your browser that learns your project.**<br>
Any model on any provider. The command is `hae`.

Alpha · 0.3.2 (stable) · MIT · macOS and Linux

Documentation: [English](docs/site/en/what-is-haecceity.md) · [Español](docs/site/es/what-is-haecceity.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/web-chat-dark.png">
  <img alt="The web UI: a request to fix a slow invoice export, the agent's work grouped under it, the diff it made, and a line saying the change was checked by a test run." src="docs/assets/web-chat-light.png" width="860">
</picture>

<sub>The web UI (`hae serve`). Every screenshot here is the real interface on scripted sample data (invented
projects such as `acme/billing`), not a recording of a model.</sub>

</div>

## What it is

Haecceity (hek-SEE-i-tee) is the quality of being this one thing and no other. You give a model a task in your
project, and the harness works to know *this* project, not projects in general.

- **It does the work under rules you set.** The model reads, edits and runs commands; in the default mode edits and
  commands ask first. After each turn the harness states what changed and what ran from its own record, not from
  the model's account.
- **It learns the project.** A graph of your code, documents, git history and past sessions, built without a model or
  a key, kept on your machine. The agent reads it through a tool that answers with `file:line` evidence.
- **It uses any model.** NVIDIA (the default), OpenRouter, OpenAI, Anthropic, local servers such as Ollama, or any
  OpenAI-compatible endpoint.
- **It works where you do.** A terminal UI, a web UI, a desktop app on macOS, a headless command for scripts, and an editor
  protocol.

## Install

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://raw.githubusercontent.com/rpribau/Haecceity/main/install.sh | sh
```

The script picks the build for your machine (macOS arm64 or x86_64; Linux x86_64 or aarch64 with glibc 2.35 or
newer), checks its SHA-256 against the release's `SHA256SUMS`, and puts `hae` in `~/.local/bin`. It never uses `sudo`
and never edits your shell profile: if the folder is not on your `PATH` it prints the line to add. `HAE_VERSION=0.3.0`
picks a version, `HAE_INSTALL_DIR` another folder, `--uninstall` removes what it installed.

On macOS, from 0.3.2 on, it also installs the **desktop app**, `Haecceity` in the Applications folder of your home
(`~/Applications`); put `HAE_NO_APP=1` before `sh` to leave it out. The app is not signed by Apple, so this line is the only
way to get it: there is no app to download with a browser.

On Linux, from 0.3.2 on, the same line also installs the desktop app as a **preview**: it is built and smoke-tested on CI
under X11 only, Wayland is untested, and no person has tried it yet. It needs WebKitGTK 4.1
(`libwebkit2gtk-4.1-0` on Ubuntu and Debian); `hae` itself does not. `HAE_NO_APP=1` leaves it out.

**0.3.2 is the stable release**, and it is what the line above installs. To update from an earlier version (0.3.1, 0.3.0 or a
pre-release, none of which has `hae update`), run the same line again: it replaces `hae` and leaves your settings, keys and sessions as they are. Quit the
desktop app first. If `~/.local/bin/hae` is a link you made yourself, remove it before: the script does not write through a link.
What changed and the known limits are in the release notes ([`CHANGELOG.md`](CHANGELOG.md)).

From 0.3.2 on, `hae update` updates, and the desktop app has an **Update** button. Once a day Haecceity asks GitHub whether a new version is
out; it sends nothing about you, installs nothing by itself, and `HAE_NO_UPDATE_CHECK=1` switches it off
([Updating](docs/site/en/updating.md)).

### Building from source

It needs [rustup](https://rustup.rs) and a C compiler (Node is not needed):

```sh
git clone https://github.com/rpribau/Haecceity && cd Haecceity
cargo install --path crates/hae --locked      # installs `hae` to ~/.cargo/bin
```

## First five minutes

```sh
cd your-project && hae               # with no model yet, the set-up opens: follow it
```

The set-up asks which provider to use (what already works, such as a key you exported, is listed first), takes its
key without showing it and keeps it in `~/.local/share/hae/model-keys/keys.json` (readable by you only), checks it
with the provider's model list once you say yes (no prompt is sent), and lets you pick a model; then the session
opens. `hae setup` opens it again (to change the model, or replace or remove a saved key). An exported key works as
before and wins over a saved one:

```sh
export NVIDIA_API_KEY=<your key>     # the default provider; others are below
hae doctor                           # checks config, folders, the key (by name), git and the web UI
```

The web UI (`hae serve`) has the same set-up:

<p align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/web-setup-dark.png">
  <img alt="The set-up's first step in the web UI: Choose how to talk to a model, with a row for NVIDIA, OpenAI, Anthropic, OpenRouter, a local server and the Claude plan, each with its state." src="docs/assets/web-setup-light.png" width="420">
</picture>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/web-setup-key-dark.png">
  <img alt="The set-up's key step for OpenAI: where keys are made, an empty key field, a line saying the key is not shown and where it is kept, and a Next button." src="docs/assets/web-setup-key-light.png" width="420">
</picture>
</p>
<p align="center"><img alt="An animated capture of a first run in the web UI: choosing NVIDIA, giving a key, checking it, choosing a model, then a first question and its answer." src="docs/assets/web-first-run.png" width="760"></p>

<sub>A first run on scripted data, one step every 1.5 s; the key is not a real one.</sub>

`hae doctor` needs no key (home folders shortened to `~` here):

```text
$ hae doctor
ok    config      no settings file yet, the built-in values apply
fail  api key     nvidia: absent (tried NVIDIA_API_KEY)
                  fix: save a key: web page, Settings › Providers and keys, or hae key set nvidia; other ways and other providers: https://github.com/rpribau/Haecceity/blob/main/docs/PROVIDERS.md
warn  models      not checked: no key
ok    data dir    ~/.local/share/hae writable
ok    state dir   ~/.local/state/hae writable
ok    git         git version 2.56.1
ok    isolation   on: the commands the agent runs cannot read your stored keys or .env files, or change Haecceity's settings
ok    web bundle  web UI 3230175347f5 (alpha), wire 1
ok    update      not checked yet
7 ok, 1 warn, 1 fail
```

Then, in the project folder:

```sh
hae serve --open                                          # the web UI, on 127.0.0.1, paired with a one-time link
hae app                                                   # the same page in a window of its own (macOS)
hae run --check "cargo test" "fix the failing test"       # one headless turn; exit 4 if your check fails
hae --model openrouter/<model>                            # any provider/model
```

| Provider | Key variable | Model names |
|---|---|---|
| NVIDIA (default) | `NVIDIA_API_KEY` | `nvidia/<model>`, or just the model id |
| OpenRouter | `OPENROUTER_API_KEY` | `openrouter/<model>` |
| OpenAI | `OPENAI_API_KEY` | `openai/<model>` |
| Anthropic | `ANTHROPIC_API_KEY` | `anthropic/<model>` |
| Ollama, LM Studio, vLLM, llama.cpp | none | `ollama/<model>`, `lmstudio/…`, `vllm/…`, `llamacpp/…` |
| Any OpenAI-compatible endpoint | yours | a `providers` entry in `~/.config/hae/hae.jsonc` |

Keys are read from your settings file, the environment, then the key file the set-up and `hae key set` write; they are
never written to logs, sessions or the project, and no process `hae` starts inherits them. Everything about providers,
local servers, thinking levels and timeouts: [`docs/PROVIDERS.md`](docs/PROVIDERS.md).

**Change a setting** in the web page: `hae serve --open`, then **Settings**. Every change is listed there and can be
undone, and one that makes Haecceity less careful asks first. What the page writes is a file you can also edit
yourself, `~/.config/hae/hae.jsonc` (comments stay): [`docs/WEB-UI.md`](docs/WEB-UI.md#settings).

## See it work

**The knowledge core needs no key.** In any git repository:

```sh
hae knowledge build            # reads files, documents, git history; no model
hae knowledge find export_csv  # ranked hits, each with where it is
hae knowledge open export_csv  # the node, what it connects to, and its evidence
```

Run on a sample project of five small files and one commit:

```text
$ hae knowledge build
built: 40 inserted, 0 updated, 0 expired, 2 references resolved
store       ~/.local/share/hae/knowledge/a7923a630751c6ff/core.sqlite
files       5
nodes       18 (0 model-made)
edges       24
sessions    0
size        270 KiB
last build  2026-12-20

$ hae knowledge find export_csv
1 hits for "export_csv" (18 nodes searched)
  1.00  symbol export_csv (sym:src/export.rs::export_csv)  src/export.rs:4-6

$ hae knowledge open export_csv
symbol export_csv (sym:src/export.rs::export_csv)  src/export.rs:4-6  #16
  pub fn export_csv(invoices: &[Invoice]) -> String {
  <-defines- (1)
  · file export.rs (file:src/export.rs)  src/export.rs
  -references-> (1)
  · symbol Invoice (sym:src/invoice.rs::Invoice)  src/invoice.rs:1-4
  evidence
  · src/export.rs:4-6
  · src/export.rs
  · src/invoice.rs:1-4
```

(The `store` path is shortened; the numbers are those of the sample.) The agent gets the same answers through its
`knowledge` tool, and `/knowledge` shows them in the terminal and the browser.

**Past chats.** The Knowledge page shows what a chat produced:

<p align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/web-past-chat-dark.png">
  <img alt="The Knowledge page on a past chat: its two turns in the graph and the tree, and on the right what came out of it, a changed file, a commit and a note." src="docs/assets/web-past-chat-light.png" width="760">
</picture>
</p>

**A turn in the web UI.** The agent reads, searches, edits and runs the tests; the harness then reports what it
observed. This is the interface playing a scripted turn, one frame every 0.7 s:

<p align="center"><img alt="An animated capture of one turn in the web UI: the agent reads a file, searches, edits it, runs cargo test, and a Checked line appears." src="docs/assets/web-turn.png" width="760"></p>

## The pieces

<table>
<tr>
<td width="50%" valign="top">

**Knowledge map.** The web UI draws the graph; the terminal has a map you walk with the keys, and `hae knowledge` prints it as a tree. A sample map shaped like this
repository's.<br><br>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/web-knowledge-dark.png">
  <img alt="The Knowledge page: a package at the centre of a graph, the tree of the map on the left, details and evidence on the right." src="docs/assets/web-knowledge-light.png">
</picture>

</td>
<td width="50%" valign="top">

**Team board (experimental).** A board of cards that moves from GitHub and git.<br><br>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/web-team-dark.png">
  <img alt="The Team place: a board with Backlog, Next, Doing, Review and Done lanes and cards that name the people working on them." src="docs/assets/web-team-light.png">
</picture>

</td>
</tr>
<tr>
<td width="50%" valign="top">

**Asks in place.** A command waits at the line that wants it, with the choices next to it.<br><br>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/web-ask-dark.png">
  <img alt="A permission card: Run this command? with the command, and the buttons Don't run, Allow for this chat, and Run once." src="docs/assets/web-ask-light.png">
</picture>

</td>
<td width="50%" valign="top">

**Settings.** What is set, where it comes from, and whether each provider has a key.<br><br>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/web-settings-dark.png">
  <img alt="The Settings page on Providers and keys: a table of providers with their key variable and whether it is set." src="docs/assets/web-settings-light.png">
</picture>

</td>
</tr>
</table>

- **Terminal UI** (`hae`): streamed answers, tool calls and diffs, permission modes on Shift+Tab, `/help` for the
  slash commands, `hae --continue` to resume. `@path` and `/attach` send files and pictures with a message, Ctrl+S steers a
  running turn, `/rewind` goes back in the chat and puts the files back. `HAE_SCREEN_READER=1` makes it linear for a screen
  reader (not tried with one by a person yet). The first run, the empty screen of a project, and a turn waiting on
  an edit, as the tests draw them (test data):

<p align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/tui-first-run-dark.svg">
  <img alt="The terminal UI at first run: the name, a line on what hae does while it reads the project, and six ways to talk to a model, each with its state." src="docs/assets/tui-first-run-light.svg" width="420">
</picture>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/tui-empty-dark.svg">
  <img alt="The terminal UI in a project with nothing said yet: the project name, what hae knows about it, and one project item waiting for approval." src="docs/assets/tui-empty-light.svg" width="420">
</picture>
</p>
<p align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/tui-ask-dark.svg">
  <img alt="The terminal UI during a turn: the request, the reads grouped in one row, the answer so far, and the edit it waits on with its diff in place, the choice starting on don't apply." src="docs/assets/tui-ask-light.svg" width="760">
</picture>
</p>

- **Web UI** (`hae serve`): the same engine in your browser, with all your projects in the sidebar and chats that need no folder, on `127.0.0.1` only, paired with a one-time link, no
  cookies. Every ask goes through the same rules as the terminal. Files, pictures and pages go with a message, a message can
  steer a running turn, you can go back in a chat, and a terminal of your own opens under it. Alpha:
  [`docs/WEB-UI.md`](docs/WEB-UI.md).
- **Desktop app** (its icon, or `hae app`; macOS): that page in a window, with no port and no pairing. It opens on a chat and asks for no folder.
  [`docs/WEB-UI.md`](docs/WEB-UI.md#the-desktop-app-macos).
- **Headless** (`hae run`): one turn, the answer on stdout; `--format json` prints one event per line; `--check` runs
  your command after the turn and sets the exit code. It starts in auto mode, where only the harness's own guards
  ask (see Safety). Editors that speak the Agent Client Protocol use `hae acp`.
- **Knowledge core**: modules, files, symbols, documents, config keys, dependencies, commits and your past sessions,
  each fact with its evidence and where it came from. Symbols come from Rust, TypeScript, JavaScript, Python, Go,
  Bash, Swift, C, C++, C#, Java, Kotlin, Ruby and PHP; packages from Cargo, npm, Python, Go, SwiftPM, CMake, Meson, Make,
  .NET, Maven, Gradle, Bundler and Composer projects. Secrets the harness knows of are scrubbed before anything is stored. Your past chats are on the map too: which chat made a file or a commit, your notes, forget; a
  model reads of them only a short, framed quote.
  [`docs/KNOWLEDGE.md`](docs/KNOWLEDGE.md).
- **Web engine**: the model gets `web_search` and `webfetch`, answered by asking public sites' own search interfaces
  at query time; no search company and no hosted index. Requests say who they are (`Haecceity-Fetch`), honour
  `robots.txt` and are never disguised as a browser. [`docs/WEB.md`](docs/WEB.md), [`docs/BOT.md`](docs/BOT.md).
- **Teams (experimental)**: members share what their sessions worked on (repository, branch, files, the card), never
  prompts, answers or file contents, as signed records in a git repository the team owns, by default only when you say yes.
  A lead's directives reach every member's agent. GitHub, or your own Gitea (tested with two accounts on
  a real one). [`docs/TEAM.md`](docs/TEAM.md). Before there is a team, the web UI's Team place shows
  what starting one needs:

<p align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/web-team-start-dark.png">
  <img alt="The Team place with no team: Start a team for a repository, the signed-in account, a field for the team repository, a Look at this repository button, and the people in the clone's history." src="docs/assets/web-team-start-light.png" width="760">
</picture>
</p>

- **MCP**: `hae mcp add <name> -- <command>`, `hae mcp login <server>` for OAuth, `hae mcp import` to copy the servers
  other tools use. [`docs/MCP.md`](docs/MCP.md). The web UI adds remote servers from the MCP Registry under Settings,
  Connections:

<p align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/web-connections-dark.png">
  <img alt="Settings, Connections: a server from the MCP Registry, with where requests go, what the publisher says, its name, the exact entry that will be written, and an Add this server button." src="docs/assets/web-connections-light.png" width="760">
</picture>
</p>

- **Skills, agents, commands, hooks, plugins**: markdown files in your project or config folder, including the
  `.claude/` and `.opencode/` layouts and hermes-agent store skills. [`docs/EXTENSIONS.md`](docs/EXTENSIONS.md).
- **Memory and session search**: the agent proposes a note, nothing is saved until you approve it; `/search` finds
  past sessions. How it all fits together: [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).

## Safety model

- Reads run. Edits, shell commands, web and MCP tools ask in the default `manual` mode. Your `allow`, `ask` and `deny`
  rules per tool and pattern change that, and a `deny` holds in every mode.
- Code a project brings (its MCP servers, hooks, plugins, installed skills) never runs until you approve it on
  `/trust`. A project's config cannot loosen permissions or choose providers.
- Some things ask in every mode but yolo: the file tools outside the project, reading or changing a `.env` file, a shell
  command it cannot parse safely and, yolo included, changing the harness's own config and trust store. With nobody to
  answer, `hae run --auto` allows the first and the third and refuses the others; the agent is told and goes on
  without them.
- On macOS and Linux, in every mode but yolo, a command cannot read or change a file called `.env` that nobody allowed,
  whatever the command's text. Where the isolation below is off (Windows, root, a Linux kernel older than 5.14, or turned
  off), a command that does not name the file, such as `grep -r`, can show it to the model unasked. **A `.env` file committed or stashed in git is hidden from the
  agent's git commands, not locked away**: replace a key that was ever committed
  ([how it works](docs/PROVIDERS.md#env-files-and-the-agents-commands)).
- `bash` is not confined to the project: once a command is allowed it runs as you. For a repository you do not trust,
  keep `"bash": "ask"` and avoid auto mode (the default of `hae run`), `--auto` and `--yolo`.
- On macOS and Linux, every command the agent runs is under a policy that keeps it from Haecceity's own
  stored keys, sign-ins and settings, from `.env` files, and from your browsers' folders (it still reads and writes your other files). It is a layer beside the other
  checks, not a guarantee. On Linux it needs kernel 5.14 or later (Ubuntu 22.04, Debian 12, Fedora 35, RHEL 9) and a
  user that is not root; where it is off, Haecceity says so at start. Its tests run on Ubuntu 22.04 and 24.04 only.
  Windows has no such isolation yet.
- On Linux the isolation makes a command that opens thousands of files slower: a search of 20,000 files with `rg` took
  0.36 s in place of 0.06 s, `git status` there 0.07 s in place of 0.05 s, a `cargo build` the same time. You can turn it
  off (`HAE_ISOLATION=off`, or `"isolation": {"children": "off"}` in your own config); then the agent's commands can read
  your stored keys and any `.env` file they do not name, and change Haecceity's settings.
  [`docs/PROVIDERS.md`](docs/PROVIDERS.md#the-isolation-of-the-agents-commands).

## Status and limits

Haecceity is **alpha**: commands, settings and on-disk formats may change before 1.0.

| Area | State |
|---|---|
| Agent loop, prompt and tuning | Measured on NVIDIA Nemotron only |
| OpenRouter, OpenAI, Anthropic, local servers | Tested against mock servers, not measured live |
| Web UI | Alpha; tested in Chrome on macOS only |
| Desktop app | Alpha; macOS only, not signed by Apple |
| Knowledge core, web engine | Alpha; web search quality not measured with a real model |
| Teams | Experimental; GitHub (github.com) and your own Gitea; tested with two accounts on a real self-hosted Gitea, and with a fake GitHub |
| `claude-subscription` provider | Experimental; uses your Claude Code CLI |
| Windows | Not supported |

Known limits, release by release: [`CHANGELOG.md`](CHANGELOG.md).

## Contributing, security, licence

Issues are welcome; outside pull requests are not accepted during 0.3.x ([`CONTRIBUTING.md`](CONTRIBUTING.md)).
Report a security problem privately, never in a public issue: [`SECURITY.md`](SECURITY.md).

MIT, Copyright (c) 2026 rpribau: [`LICENSE`](LICENSE). Parts adapted from other projects are listed in
[`NOTICE.md`](NOTICE.md); the licences of what the binary includes are in
[`THIRD-PARTY-LICENSES.md`](THIRD-PARTY-LICENSES.md). Haecceity is not affiliated with NVIDIA, Anthropic or any other
provider named here.
