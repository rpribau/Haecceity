# Providers and models

How Haecceity reaches a model: the built-in providers and their key variables, model references, adding your own
endpoint, local servers, the Anthropic dialect, model profiles, thinking levels, timeouts, the trust rules, and what
each provider error means. Internals: [`ARCHITECTURE.md`](ARCHITECTURE.md) §1 item 5 and the keys table in §6.

> **What was tested where.** Requests to NVIDIA Nemotron models were measured on the live NVIDIA API. **Everything else in this guide was tested only
> against local mock servers and is not verified against a real server**: OpenRouter, OpenAI, Anthropic, Ollama,
> LM Studio, vLLM, llama.cpp, custom endpoints and discovery. The non-Nemotron NVIDIA models were measured live on
> 2026-12-07 and, partly, on 2026-12-08 (MiniMax, Mistral, Laguna and Inkling completed a tool round trip; Kimi,
> Step and GLM are still open).

## Change it in the page

`hae serve --open`, then **Settings**. The page covers what most people change; the rest of this guide gives the same
settings as they are written in your settings file, `~/.config/hae/hae.jsonc`, for those who prefer the file and for
what the page does not take yet.

| To change | In the page | In the settings file |
|---|---|---|
| The model for new chats | Models › Model for new chats | `model` |
| How much it thinks | Models › Thinking for new chats | `models.<id>.enable_thinking`, `reasoning_budget` |
| The models to try next | Models › If the model is not available | `fallback_models` |
| Favourites | Models › Favourite models, or the picker's star | `ui.favorite_models` |
| A provider's key | Providers and keys › Set up a model, **Replace**, **Remove** | the key file (`hae key set`), a variable, or `api_key` (§3) |
| Waits, tries, requests a minute | Providers and keys, and a provider's own sheet | `provider.*`, `providers.<id>.*` (§10) |
| The isolation back on | Isolation | `isolation.children` |
| Your own endpoint: name, address, the form, a key or none | Providers and keys › **Add a provider** | `providers.<id>` (§4) |
| Your own endpoint: headers, key variable | not in the page | `providers.<id>` (§4) |
| A model's window, sampling, profile | not in the page yet | `models.<id>` (§7) |

## 1. Built-in providers

`crates/hae-config/src/providers.rs::BUILTIN_PROVIDERS`:

| id | dialect | base URL | key variable(s) |
|---|---|---|---|
| `nvidia` (default) | `openai_chat` | `https://integrate.api.nvidia.com/v1` | `NVIDIA_API_KEY` |
| `openrouter` | `openai_chat` | `https://openrouter.ai/api/v1` | `OPENROUTER_API_KEY` |
| `openai` | `openai_chat` | `https://api.openai.com/v1` | `OPENAI_API_KEY` |
| `ollama` | `openai_chat` | `http://localhost:11434/v1` | none |
| `lmstudio` | `openai_chat` | `http://localhost:1234/v1` | none |
| `vllm` | `openai_chat` | `http://localhost:8000/v1` | none |
| `llamacpp` | `openai_chat` | `http://localhost:8080/v1` | none |
| `custom` | `openai_chat` | none: set `providers.custom.base_url` | none |
| `anthropic` | `anthropic_messages` | `https://api.anthropic.com/v1` | `ANTHROPIC_API_KEY` |
| `claude-subscription` | `claude_code` | none: the `claude` CLI on your Claude subscription (§15) | none (Claude Code's own login) |

- `nvidia`'s settings are the top-level `provider` block (the form before 0.3; `api_key_env` default
  `["NVIDIA_API_KEY"]`, `requests_per_minute` default 30, and `env_file`, which only `nvidia` reads).
  `providers.nvidia` overrides it key by key.
- Every other provider takes `connect_timeout_ms`, `first_byte_timeout_ms`, `stream_idle_timeout_ms` and
  `max_retries` from the `provider` block, and **not** its `headers`, `api_key`, `env_file` or rate limit.
- A provider with no key variables sends no `Authorization` (or `x-api-key`) header. LM Studio with auth turned on:
  `"providers": {"lmstudio": {"api_key_env": ["LM_API_KEY"]}}`.
- A provider is built the first time a model on it is used, with its own key, so an unused provider needs no key.
  The main model's provider is built at startup, so a missing key stops Haecceity before the UI.

## 2. Model references

A model is named `provider/model` wherever a model is chosen: `model`, `fallback_models`, `agent.<name>.model`,
`command.<name>.model`, `--model`, `/model` and the picker (`Config::parse_model_ref`).

- The first segment is a provider id (a built-in or a `providers` key): the rest is the model id on it.
  `openrouter/anthropic/claude-sonnet-5.5` is model `anthropic/claude-sonnet-5.5` on `openrouter`;
  `ollama/qwen3:8b` is `qwen3:8b` on `ollama`.
- Otherwise the whole string is a model id on `nvidia`: `minimaxai/minimax-m3.1-flash`, `qwen3-coder`.
- **The `nvidia/` exception**: `nvidia/<x>` with no further `/` is NVIDIA's model `nvidia/<x>`, so every 0.2 config
  keeps working (`nvidia/nemotron-3-ultra-550b-a55b`). With a further `/`, the vendor segment is NVIDIA's:
  `nvidia/openai/gpt-oss-120b` is NVIDIA's `openai/gpt-oss-120b` (plain `openai/gpt-oss-120b` would go to the
  `openai` provider).

`hae models [--provider ID]` lists a provider's `/models` as references (default: the provider of your model), hiding only names
that are clearly not chat models (`embed`, `rerank`, `safety`, `guard`, `parse`, `clip`, `gliner`, `detector`, `riva`,
`whisper`, `tts`). No model id is ever refused. Each agent, subagent and command can run on its own provider.

## 3. Keys

Per provider, the first non-empty value wins: `api_key` (use `"{env:NAME}"` or `"{file:path}"`, not a literal), then
each variable in `api_key_env` from the environment, then (only `nvidia`) the same names in `provider.env_file`, then
the key file (below).

### The key file

`hae key set <provider>` saves a key so you do not have to export it in every shell. It asks for the key on the
terminal without showing it, or reads one line of stdin (`printf %s "$KEY" | hae key set openai`). There is no
argument for the key: a command line is visible to other users and kept in your shell's history (`hae key set
openai <key>` is refused, and says so).

| Command | Does |
|---|---|
| `hae key list [--json]` | every provider that takes a key, where its key comes from (`environment NAME`, `key file, saved <date>`, `your config`, `env file <path>`, `none`) and the key file's path; never a value |
| `hae key set <provider>` | saves (or replaces) that provider's key |
| `hae key remove <provider>` | removes it and says what applies now |

- **Where:** `<data_dir>/model-keys/keys.json`, that is `~/.local/share/hae/model-keys/keys.json` (or
  `$XDG_DATA_HOME/hae/…`); the folder is 0700, the file 0600. No config key names or moves it. It is a file of its
  own so `hae.jsonc` can be shared and committed without a secret in it.
- **Order:** read last. An `api_key`, an exported variable or `env_file` wins over it; `hae key list` says which.
- **Bound to the address:** a key is saved for the origin of the provider's `base_url` (scheme, host, port). If that
  address changes (in any config layer), the stored key is not used until you save it again, and the missing-key
  message says so. No key is saved for, or sent to, plain `http` on another machine (`http://localhost` and
  `127.0.0.1` are fine).
- **Not used, with a warning:** a file that is a link, not a regular file, readable or writable by group or others
  (`chmod 600` it), owned by another user, larger than 64 KiB or written by a newer Haecceity; and a key folder that
  is inside the project or the directory you run in (for example an `XDG_DATA_HOME` set by a repository's
  `.envrc`): a key is never written into a project.
- **The model's tools** cannot read, list, search or edit the folder, and a `bash` command that names it, a path into
  it or a glob in it is refused, in every mode. That check reads words: a command that builds the path at run time
  is not seen by it. With [the isolation](#the-isolation-of-the-agents-commands) on (macOS, Linux), such a command
  is refused too, however it spells the path. Where the isolation is off (Windows, root, an old Linux, or turned off), the
  word check is all there is: in a repository you do not trust, keep `bash` on `ask`.
- **Rotating:** `hae key set <provider>` again, then revoke the old key at the provider. **Removing:** `hae key
  remove <provider>`; the last one removes the file.
- **Backups:** the file is in clear in a backup of your home folder (an OS keychain would not be). Leave
  `model-keys/` out of file sync and dotfiles repositories.

**A key written in a config file.** When your `hae.jsonc` (any layer) or `mcp.json` holds a secret written in it (a
provider's `api_key` or a header, a remote server's header, a local server's environment value whose name looks like a
key: `…_KEY`, `…_TOKEN`, `…SECRET…`, `…PASSWORD…`, `…AUTH…`; a secret in a server's argument or address, as the settings
page finds it), that file is closed to the model: its tools cannot read, search, list or edit it, a command that names
it is refused, and with the isolation on the kernel refuses any command started after the decision that opens it. A
command already running when the key was written (a job the model left in the background) keeps what it could open
until it ends: rotate the key if one may have read it. With the isolation off nothing holds a command that builds the
file's path: it can read and change the file, and only the second layer below stands between the key and the model;
the start-up line says which of the two holds. The cost is that the model can no longer read or change that file for you. Haecceity says so at start
and in `hae doctor`, with the ways out: save the key in the web page (Settings › Providers and keys, or Settings ›
Connections for a server), or with `hae key set <provider>` (the key file), or put `"{env:NAME}"` in its place.
A file with no such value stays readable and editable (each write asked, with what will be written shown). It is
decided at start, at each new chat and after each save of the settings page. As a second layer, every value Haecceity
holds as a secret is replaced by `***` in what a tool returns to the model and the front ends, in `@file` text and in
instructions: that is a best-effort filter, not a boundary (a command that encodes, reverses or splits a value gets
past it).

Every provider's key variables (the built-in names above, every `api_key_env` name, and every `{env:}` name in an
`api_key` or in `headers` of your own config) are **key variables**: removed from every process Haecceity starts
(bash and its jobs, `` !`cmd` ``, hooks, skill scripts, MCP and LSP servers), never expanded by a project config's
`{env:}`, and redacted in traced commands. A process can still read Haecceity's own environment
([known limits](EXTENSIONS.md#known-limits-of-the-trust-rules)).

### The isolation of the agent's commands

In `auto` and `yolo` the commands the agent runs run as you. On **macOS and Linux** they run as you *except toward Haecceity's
own keys and settings*: every process Haecceity starts for the model (`bash` and its jobs, `` !`cmd` ``, hooks,
skill scripts, MCP and LSP servers, git on the project, the Claude Code CLI of `claude-subscription`) runs under a
policy the kernel enforces (a Seatbelt profile, applied through `/usr/bin/sandbox-exec` before the program starts; on
Linux a seccomp filter, [below](#the-isolation-on-linux)). The policy is the same one on both systems.
It is on by default, needs nothing from you, and costs a few milliseconds per command.

Under it, a command, however it spells the path (a variable, a glob, a script it wrote, a link, a copy, another
spelling of the folder):

- **cannot read** the stored model keys, the forge and MCP sign-ins, a team's publishing key, the catalog's key,
  your sessions, chats or the knowledge store;
- **cannot read a `.env` file** (`.env`, `prod.env`, `.env.local`, in any folder and any case; not `.env.example`) that
  you did not allow, nor change, rename, remove or hard-link one ([below](#env-files-and-the-agents-commands)); it can list one,
  make one and write to it;
- **cannot read your browsers' folders** (Chrome, Firefox, Safari, Edge, Brave, Orion and others: sign-ins, history, cache), and
  neither can the agent's own tools. A browser that is not on the list, one whose profile is somewhere else, and one started
  for the first time during a session are not covered;
- **cannot change the desktop app** (`~/Applications/Haecceity.app` and the programs beside `hae`; on Linux its menu entry and icon), nor connect to
  the app that runs;
- **cannot write** the config, data or state folder (your `hae.jsonc` and `mcp.json`, the trust store),
  `~/Library/LaunchAgents` (macOS) or the running `hae` program (and not the old `sentinel` folders next to them, which the
  first start of a 0.3 `hae` would otherwise move in as yours), nor remove, replace or rename any folder above
  them, a link included (a config folder that is a link into a dotfiles folder stays that link), nor make one of
  them that does not exist yet;
- **cannot open a terminal it did not make**: not the one `hae` runs in, nor any other window of yours, for writing
  (a false question on your screen) or for reading (what you type). `script`, `expect`, a build or a test that makes a
  pseudo-terminal of its own works as before;
- **cannot connect to the page of `hae serve`** (ports 29760 to 29775, on any host): with the sign-in your browser keeps in a
  file, a command could act as you there. Nor listen on them, where your browser would take it for the page. A `hae serve --port` outside them says that this does not hold;
- **can** do everything else as before: read your whole home folder (`hae.jsonc` included), write the project and
  the rest of the home folder, use the network.

On Linux a command also **cannot** read the environment or the memory of any process outside it (`/proc/<pid>/environ`,
`ps e`, a debugger), Haecceity's own included.

**In a chat with no folder** ([WEB-UI](WEB-UI.md#a-chat-with-no-folder)) the policy is the same: it is built from Haecceity's folders and your home, not from the project. So a
command you allow there can read your whole home folder and write most of it, `~/.ssh` and `~/.zshrc` among them, and use the network. What differs is where it
starts: with no folder named it runs in your home folder, and the ask shows the folder. A rule of yours with a relative pattern is joined to the project and never applies there.

The agent's own `write` and `edit` tools run in Haecceity itself, outside the policy, so for the places commands
may not write they ask instead, in every mode (yolo included), and `--auto` refuses. A yes for the whole chat is never offered, in any chat, for your
home folder, a folder above it, a folder of keys (`~/.ssh`, `~/.aws`, …) or one that holds it.

The team clone's git is the one exception inside it: it reads and refreshes its forge sign-in and writes only its
clone. The word checks (a `bash` command naming a key folder is refused, writing a config file asks) stay as they
were; the isolation is under them, not instead of them.

**How you see it.** When it is on you see nothing, and `hae doctor` says `ok    isolation   on: …`. When it is
off, every front end says so once at start:

```
isolation: off: <reason>. Commands the agent runs can read your stored keys and .env files and change Haecceity's settings; hae doctor says more.
```

and keeps saying so for the whole session: `isolation off` in the terminal UI's status line, a chip in the web
page's header. `hae doctor` gives the reason (`warn  isolation   off: <reason>; …`) and, where there is one, the
fix.

| The reason | When |
|---|---|
| `not built for this system` | Windows, and Linux on a processor other than x86_64 and aarch64: there is no isolation there |
| `turned off in your settings` | `"isolation": {"children": "off"}` in your settings file. The page turns it on again (Settings › Isolation) and never off |
| `turned off for this process (HAE_ISOLATION=off)` | that variable in the environment `hae` started with |
| `Haecceity already runs inside a sandbox` | `hae` was started inside another sandbox, which cannot be stacked; on Linux also WSL2 with `networkingMode=mirrored`, which uses the one place the isolation needs |
| `Haecceity runs as root` | the effective user is root, as in most containers unless you name a user |
| `Linux <version> is too old, it needs 5.14` | Ubuntu 20.04, Debian 11, RHEL 8, Amazon Linux 2 |
| `this kernel or container does not allow seccomp user notification` | a container whose own seccomp profile refuses it (Docker's default allows it) |
| `kernel.yama.ptrace_scope is 2 or 3 on this system` | an administrator turned off the call the isolation reads a program's file names with |
| `/usr/bin/sandbox-exec is missing` | a macOS without that system tool |
| `the start-up check failed (<what>)` | at each start one command runs under the real policy and tries every protected place; anything that does not hold turns the isolation off and names the place |

With the isolation off the commands run as in 0.3.1-prerelease-1: only the word checks stand between them and your
keys and settings.

**Turning it off.** For one process: `HAE_ISOLATION=off hae …`. Always: `"isolation": {"children": "off"}` in your
own `hae.jsonc` (or `HAE_CONFIG`, `HAE_CONFIG_CONTENT`, `--config`). A project cannot do either: a project config's
`isolation` is ignored with a warning, and the variable is read only from the environment `hae` itself started with
(not from `env_file`, nor from anything a command sets). A line in your shell profile sets it for every session,
which is why an off isolation is shown for the whole session.

**What does not work inside.**

| What | The way through |
|---|---|
| `sudo`, `su`, `crontab`, `at`; on macOS `top` too | run it yourself |
| macOS: `open`, AppleScript that drives another application, `launchctl` jobs, `brew services` | run it yourself |
| macOS: `diskutil`, mounting a disk image with `hdiutil attach` (the disk daemon acts outside every path rule, and through it a command could remount the volume that holds your data folder elsewhere) | run it yourself |
| A program that sandboxes itself: SwiftPM (`swift build`, `swift test`, `swift run`, `swift package …`, at the manifest and at the macro step), a browser a test starts (Chromium, Electron, Playwright) | its own switch: `--disable-sandbox` (`swift package --disable-sandbox <verb>`), `--no-sandbox`. A `bash` result showing that failure ends with a line telling the agent so |
| `sourcekit-lsp` on a Swift package (its manifest does not load) | name the LSP server you configured for it in `isolation.outside` (`lsp:<its name>`, below), or start that session with `HAE_ISOLATION=off` |
| Linux: a program that mounts, changes its root folder or makes a sandbox of its own (bubblewrap, Flatpak builds, rootless Podman, `unshare -m`, a browser with its own sandbox) | its own switch (`--no-sandbox`), or run it yourself |
| Linux: a 32-bit program | run it yourself |
| An MCP server that signs in through a browser, or keeps a token in a folder of Haecceity's | `isolation.outside` |
| A command that needs your own browser profile (a downloader that borrows its sign-in, `mkcert -install` for Firefox) | run it yourself, or start that session with `HAE_ISOLATION=off`; for an MCP server, `isolation.outside`. A test that starts a browser with a profile of its own works as before |
| macOS: a program that shows a web view (`WKWebView`) or downloads through the system's background service | run it yourself |
| `git config --global`, `git lfs install`, and any other change of your global git settings (`~/.gitconfig`, `~/.config/git`, the files they include): "Operation not permitted" | run it yourself, or set it for the project (`git config`) |
| Your own tmux or screen sessions | a server of the agent's own (`tmux -S <path>`), or do it yourself |
| `hae` started by a command (`hae run`, `hae knowledge build`, `hae team sync`, `hae key set`): it cannot read your stored key, write a session or act for you | run it yourself |
| Replacing the running `hae`, or the one in `~/.local/bin`: a `cargo build` of Haecceity when the session runs from its `target/`, the install script, `cargo install` | run the session from an installed `hae`, or do it yourself |
| macOS: `ls -l` of the data folder ends with an error for the protected entries | cosmetic |

`swiftc` and `swift file.swift` are not affected. With `--disable-sandbox` SwiftPM no longer sandboxes a package's
manifest, plugins and macros: they run with the agent's rights, which are still inside this policy.

<a id="env-files-and-the-agents-commands"></a>
**`.env` files.** A `.env` file goes to the model, and is changed by it, only with your yes:

- A command that **names** the file (`cat .env`, `docker compose --env-file .env config`) asks first, in every mode but
  yolo. Your yes lets that one command read the files it named, and no other `.env` file. `hae run --auto`, with nobody to
  ask, refuses it.
- A command that reaches one **without naming it** (`grep -r`, a script, a copy) gets "Operation not permitted" for that
  file and goes on with the others. So does one that would change it (`echo x > "$f"`); making a new one is allowed.
- The `write` and `edit` tools ask before they change one. The question, the session file, the exports and the work
  record hold how many lines changed, and none of the lines. Your `permission.read` rule lets them change it too.
- In yolo nothing asks, and commands read them. Hooks and MCP and language servers started inside do not, in any mode.

So a program that loads `.env` by itself does not get it under the agent: `docker compose` with an `env_file`, an npm
script with `dotenv` (which often says nothing and runs without the variables), `python-dotenv`, `direnv`, an MCP server
with its own `.env`. Two ways through:

- have the agent name the file in the command, and say yes;
- allow it for good, in **your own** `hae.jsonc`, for one project or for all. The same rule lets the `read` tool and
  every command, hook and server show those files to the model unasked, since a program that can read a file can print it:

```jsonc
"permission": {
  "read": {
    "/Users/me/work/shop/*.env": "allow",       // .env and prod.env of one project
    "/Users/me/work/shop/*.env.*": "allow"      // .env.local, .env.test
    // or "*.env": "allow" for every project
  }
}
```

A project's config cannot do this. git is affected where a `.env.*` file is tracked. While one is changed, a plain
`git diff` or `git add -A` of a command stops at it and shows nothing of the other files; leaving it out works without a
question, and the agent is told how: `git diff -- ':(top)' ':(top,exclude,icase)*.env' ':(top,exclude,icase)*.env.*'`. A
command cannot switch to a branch where it differs, nor remove a worktree that holds one, until you allow it. `/diff` and `/review` leave `.env` files out and name
the ones that may have changes.

**`.env` files that git keeps.** What was committed or stashed is in git's own store under no name, so the isolation cannot
close it. Haecceity tells the git of every command that these files are binary: `git show`, `git log -p`, `git diff`,
`git stash show -p` and `git grep` name them and show no line, on every system. Any other way git has to print a file asks
when the repository keeps such a file: `git show --text`, `git cat-file`, `git archive`, `git format-patch`, the old
`git merge-tree`, a content named by its id, `git blame` of a file the command does not spell out (`… | xargs git blame`),
an external diff program the command sets, an alias of any of these, and a git subcommand Haecceity does not know.
**This is not a lock.** A program that decodes `.git/objects` itself, a script or program that starts one of those git
commands, git under another name (`G=git; $G …`), an external diff program your own git config sets (isolation off), or a
`.gitattributes` in the repository that calls the file text can still show it. **A key that was ever committed is best
replaced.** git older than 2.31 does not read this setting.

**Outside on purpose: `isolation.outside`.** A list of names in your settings file whose programs start with no policy
(the page shows it under Settings › Isolation and can take a name off it; adding one is done in the file, by hand):

```jsonc
"isolation": {
  "outside": ["lsp:sourcekit", "mcp:github", "hook:format"]
}
```

`mcp:<server>`, `lsp:<server>`, `hook:<name>`. Such a program reads and writes as you, Haecceity's keys and settings
included; it was approved on the trust screen as any other. A name applies only to a server, LSP server or hook
defined in your own layers: a project that defines one of the same name does not get it (it starts inside, with a
warning). The agent cannot ask to run one command outside in this release.

**A listed program runs outside only when it is installed where your account cannot write** (`/usr/bin`; not
`~/.local/bin`, not Homebrew's folder, not the project; `/Applications` only if your account cannot write it). You may
name it by its full path or by a bare name (`npx`, `prettier`, `rust-analyzer`), which Haecceity looks up on your `PATH`.
Either way it checks the file, the interpreter on its first line, and every folder and link on the way to them. If your
own commands can write one of these, a command the agent runs could replace the program, so it starts **inside** the
isolation: it runs, but not outside. Haecceity names each such item at start and says why (`isolation.outside:
mcp:<name> starts inside the isolation: …`). So `npx`, `uvx` and `node` from Homebrew, and everything in `~/.local/bin`,
cargo's or nvm's folder, run inside. To run one outside, install it where your account cannot write, or name such a copy.
A relative path, `env`, and a script that starts with `#!/usr/bin/env …` always start inside.

A hook's line is run by `/bin/sh`. The programs it names are checked the same way, and one that does not pass puts the
whole hook inside; so does a line that starts with anything but a plain name or path, or that sets `PATH` itself.

What starts outside gets your `PATH` without its relative and empty entries, and without every folder that is in, or leads
by a link into, an open project, a git worktree of it or a temporary folder. (A server's own `environment` may set
`PATH`: the server then gets that one as you wrote it, yours to keep safe.)

What the program then reads is not checked: **a program listed as outside that reads the project's files as
configuration or code runs what the agent wrote**, with your rights and your keys. `git` is the common case: it reads
`.git/config` and `.git/hooks`, which one command of the agent can change. No check beforehand holds (git reads each file again when it runs), so **a listed hook whose line
names `git` starts inside the isolation** (by name or path, also in quotes, backticks or `$(…)`; a mere mention such as
`echo git` counts), with a line at start that says so. A script or program of the line that runs `git` itself is not
seen. A listed server whose program is `git`
starts inside. The same holds, with nothing switched off, for a server started by `npx`, `uvx` or `node server.js`, a
hook that runs `make`, `npm run` or a script of the project: they run what the agent can edit. Do not list those.

**Cost.** On macOS about 7 to 12 ms more per command, and about 20 ms once at each start for the check.

On Linux a command starts 1 to 2.5 ms later, and each file a program opens takes 0.01 to 0.04 ms more. You do not notice it in
a build or an ordinary command; you do in one that opens thousands of files and does little with each. Measured on GitHub's
Ubuntu 24.04 machine: `rg` over 20,000 small files 0.36 s in place of 0.06 s, `grep -r` over the same 0.80 s in place of 0.13 s,
`cp -r` of 1,000 files 0.21 s in place of 0.06 s (3 to 9 times as long, by machine and program), `git status` over the 20,000 files 0.07 s in place of
0.05 s, a `cargo build` of 10 crates 4.6 s in place of 4.5 s. If that is too slow for your work, the isolation can be turned off
([above](#the-isolation-of-the-agents-commands)). That leaves open what it closes: the agent's commands, hooks and servers can
then read your stored keys and sign-ins, read a `.env` file they do not name (`grep -r`, a script) with no question, and change
Haecceity's settings.

<a id="the-isolation-on-linux"></a>
**On Linux.** No setting, no other program to install and no rights beyond your own are needed. It works on **kernel 5.14 or
later**, x86_64 and aarch64, as a normal user: Ubuntu 22.04, Debian 12, Fedora 35, RHEL 9 (with Rocky and Alma), Amazon Linux
2023 and what came after them. Its tests run on Ubuntu 22.04 and 24.04 (x86_64) and 22.04 (aarch64), with kernels 6.8 and
7.0; the others are named because their kernels have what it needs, and were not tried. `hae doctor` says what holds on yours.

Each program the agent starts asks a small process of Haecceity's (`/proc/self/exe __session` in `ps`) for every file it opens, renames,
links or removes. That process looks at the file itself, not at the name used, opens it for the program if the policy lets it,
and answers "Operation not permitted" if not. So the rules above hold for every command, hook and server as on macOS, for a
file made after the program started too.

- **In a container** it works for a normal user under Docker's default settings (`docker run --user 1000 …`, or `USER` in the
  image). As root, the default of most images, it is off and Haecceity says so. By Docker's documented profile, not tried here.
- **In WSL2** it is expected to work with the default network setting, and to be off, and said, with
  `networkingMode=mirrored`. Read in WSL's source, not tried here. A Windows program started from WSL runs outside it.

**Known limits.**

- The isolation protects Haecceity's own keys, sign-ins, trust decisions and settings from the commands the agent
  runs. It is not a sandbox: those commands still read and change your other files (ssh keys, other tools' tokens,
  the project) and use the network as you.
- `.env` files are known by name. A copy you made under another name and a hard link that was there before are readable;
  the target of a `.env` link is closed when the link is at the top of the project. A `.env` file committed to git or
  stashed is hidden, not closed ([above](#env-files-and-the-agents-commands)). A file the agent wrote itself is closed too
  once it is called `.env`. On a disk that keeps case, a rule for `prod.env` covers `PROD.ENV` as well.
- It is a list of what a command may not touch. A command can still ask a program outside it to act for you:
  Docker, `ssh` to this machine, an editor's or a terminal's command server (your `screen`, `tmux`, `zellij`, `dtach` and
  `abduco` sessions are closed, wherever and whenever you started them, and so is a socket only your account may use of any
  other program that holds a terminal: `tmate`, kitty's and WezTerm's remote control. An editor's is not).
  It can also leave a file you run later (a shell profile, a setting of a project's git, a program on your `PATH`).
- A command can start `tmux` or `screen` sessions of its own (not macOS's own `screen`, which needs a setuid program); the
  next command cannot reach them. On macOS a socket that
  only your account may use and that appears after the command began is closed to that command, unless it is directly in
  the folder `$SCREENDIR` names: start Docker or a database before the command that needs it.
- The ports of `hae serve` are closed to commands, not to what connects for them: a proxy or a port forward you run on
  this computer, a browser started with a debugging port. A `hae` older than 0.3.2 running beside does not close them.
- On Linux Haecceity's small process makes each connection for the program. So a local service that asks who connected
  (D-Bus) is told that process's number, with your account as before; a program closed to its own user cannot connect;
  and one that catches a signal while it waits to connect goes on waiting. In Docker with its default profile the
  kernel connects instead, after the check: there a program written for it can change the address in between.
- On Linux a terminal is known as yours by the program that controls it (your shell): one that nobody controls yet, for
  the instant a window needs to start its shell, is open. A pseudo-terminal made by another command of the agent is
  closed. On macOS `ls -l /dev` in a command says "Operation not permitted" for the terminals it did not make.
- What a program listed in `isolation.outside` starts by name itself is not checked: the line of a server started as
  `sh -c "…"` or by a hook's `sh -c '…'`, the programs a script runs. (A hook's line whose program is named
  in a way Haecceity cannot judge, `~/x`, `$HOME/x`, in quotes or after a redirection, starts inside, with a start-up
  line. So does one that runs a program which starts another in a way Haecceity does not follow: `find -exec`,
  `/usr/bin/time`, `lockf`, `sudo`, `xcrun`, `flock`, `trap` and the like; the list is not complete.) It is found on your `PATH`
  as above, and where your account can write there (Homebrew's folder, `~/.local/bin`) a command the agent runs can
  replace it; it then runs outside, with your keys. Name such programs by the full path of a copy your account cannot
  write.
- On macOS a command can still unmount a volume that holds your data folder (`umount -f`): Haecceity then stops (its files
  vanish). It cannot mount that volume elsewhere (`diskutil` is closed) to read it. A disk image's own file is a file
  like any other: a command can attach a copy of it.
- A folder above your config, data or state folder that does not exist when a command starts cannot be made by a
  command until Haecceity has made it (a fresh account without `~/.config`). The old `sentinel` folders are read-only
  for commands for as long as the rename's migration exists; with the isolation off a command can plant
  them as it can write your config.
- A key exported from a shell profile is readable where you put it. With the isolation on, `hae key set`
  keeps it where commands cannot read it.
- On macOS, a key in the environment of `hae` itself is readable by the commands the agent runs (`ps`), as before.
  Store it with `hae key set` instead; `hae doctor` says when it finds one. On Linux with the isolation on, a command
  cannot read it.
- With the isolation off, a command that builds the path of a config file at run time can read a key written in it;
  only the filter above stands, and a command that transforms the value gets past it. Keep keys out of config files
  (`hae key set`).
- **Windows has no isolation in this release** (`isolation: off: not built for this system` at start): the commands
  the agent runs can read your stored keys and change Haecceity's settings, as in 0.3.1-prerelease-1, and one that does
  not name a `.env` file (`grep -r`) can show it to the model unasked. The same is true wherever Haecceity says it is off.
- On Linux:
  - the **names and sizes** in the protected folders can be listed (`stat`); what the files hold cannot be read. On macOS not
    even that;
  - `systemd-run --user`, a D-Bus service, Docker and a Windows program under WSL run outside it, as Docker does on macOS;
  - a file is judged by its path as Haecceity sees it. A protected folder that is mounted at a second place (a bind mount you
    made) is open there, and so is a `.env` that a container mounts under another name;
  - a program that closes itself to its own user (`ssh-agent`, one whose file you may not read) can open no file inside;
    `strace -p` and `gdb -p` reach only processes the same command started; `io_uring` and Landlock are not offered, and
    programs fall back to ordinary calls;
  - a program that works directly with a device driver (a GPU library) sees Haecceity's process as the one that opened the
    device. Not tried: name the server in `isolation.outside` if it fails;
  - a program that catches a signal while it waits for the other end of a named pipe goes on waiting;
  - if Haecceity's helper process is killed, the program it watches ends, or can open nothing more: it never runs open.
- On macOS it rests on `sandbox-exec`, a system tool Apple has marked deprecated since 2017 and still ships and uses
  (SwiftPM runs it). If a macOS update removes it, Haecceity says `isolation: off` at start and protects as
  0.3.1-prerelease-1 did.
- What you copied is readable by commands: a key you pasted into the set-up stays on the clipboard until you copy
  something else.
- A command can stop Haecceity (it runs as you); it cannot read its memory.
- Your global git settings are closed to commands as they were when Haecceity started: a file you include later is closed from
  the next start. The team clone's git takes only the network settings from them ([Teams](TEAM.md#the-team-clones-git)).
  A command of 0.3.1 or earlier may have left a proxy or a certificate there: `git config --global --list --show-origin` shows it.
- A snapshot or backup of your home folder that you can read holds the files as they were.

## 4. Your own OpenAI-compatible endpoint

```jsonc
{
  "providers": {
    "acme": {
      "base_url": "https://llm.acme.example/v1",   // requests go to {base_url}/chat/completions
      "api_key_env": ["ACME_API_KEY"],
      "headers": { "x-team": "{env:ACME_TEAM}" },   // headers' {env:} names become key variables too
      "requests_per_minute": 0                      // 0 = no client-side limit
    }
  },
  "model": "acme/qwen3-coder"
}
```

`providers.<id>` keys (`ProviderEntry`): `dialect` (`openai_chat` or `anthropic_messages`), `base_url`, `api_key`,
`api_key_env` (`[]` = no key), `headers`, `connect_timeout_ms`, `first_byte_timeout_ms`, `stream_idle_timeout_ms`,
`requests_per_minute`. The built-in `custom` provider is the same with no base URL: `{"providers": {"custom":
{"base_url": "…"}}}` then `"model": "custom/<id>"`. Not verified against a real server.

## 5. Local servers

Ollama, LM Studio, vLLM and llama.cpp are built in with their default ports and no key; change the address with
`providers.<id>.base_url` (keep the `/v1` suffix). Not verified against a real server.

- **Discovery** asks the server about the model once per session, with no key and a 5 s limit: Ollama
  `POST /api/show` (context length, `tools` capability), LM Studio `GET /api/v0/models/<id>` (`max_context_length`),
  OpenRouter `GET /models` (context length, output limit, `tools`). vLLM and llama.cpp are not asked.
- An unknown model starts at a **128 000**-token window and learns its real one from the first context-overflow
  error (§8).
- Reasoning written inline as `<think>…</think>` (common for local Qwen and DeepSeek builds) is shown as reasoning
  with `"models": {"qwen3:8b": {"think_tags": true}}`.

## 6. The Anthropic dialect

`anthropic` speaks the Messages API (`POST {base_url}/messages`) with `x-api-key` and
`anthropic-version: 2026-10-21` (a configured `anthropic-version` or `anthropic-beta` header wins). Thinking is
`adaptive` when on, `disabled` when off, and `enabled` with `budget_tokens` only when `models.<id>.reasoning_budget`
is set (older models). A model that always thinks (Opus and Sonnet from 5.5, every Fable and Mythos) refuses
`disabled`: for it off means no `thinking` field and `output_config.effort: "low"` (T105-001). Thinking blocks with their signatures are sent back unchanged during a tool loop. Not verified
against a real server.

Limits: `temperature`, `top_p` and `top_k` are never sent (that API version rejects them);
no client-side rate limiter; the thinking-block memory is per process (a resumed session's earlier turns go back
without them); no prompt caching is requested (§10), no citations or server tools; `max_tokens` defaults to 32 000 when nothing
else sets it; tool results never carry `is_error`.

## 7. Model profiles

What Haecceity sends to a model comes from its profile (`crates/hae-provider/src/profile.rs`), merged lowest
first:

1. the **models.dev snapshot** `data/models-dev.json` (window, output limit, tool calling, reasoning flag, whether it
   takes pictures; shared data, a hint; refreshed by `python3 -I scripts/refresh-models.py --keep-missing`, never fetched at runtime);
2. **built-in measured profiles**, only on `nvidia`: the five Nemotron models (`KNOWN_MODELS` in `models.rs`) and
   seven models measured on 2026-12-07: `minimaxai/minimax-m3.1-flash`, `mistralai/mistral-large-4-1t-a52b`,
   `moonshotai/kimi-k3.1-pro`, `poolside/laguna-xs-2.1` (no parallel calls), `stepfun-ai/step-5-preview`,
   `thinkingmachines/inkling-2-small`, `z-ai/glm-5.3-flash` (360 000 ms first-byte wait); `reasoning_budget` (rejected by
   every one of them where it was tried) is never sent to them;
3. what the server reports (**discovery**, §5);
4. your **`models.<key>`** record (the key is the reference, else the bare model id).

Nothing known: a 128 000 window, `max_tokens` 16 384 but at most a quarter of the window and at most the model's
output limit, and no thinking, sampling or `parallel_tool_calls` field.

`models.<key>` keys: `context_window`, `max_output_tokens`, `temperature`, `top_p`, `top_k`, `enable_thinking`,
`reasoning_budget`, `parallel_tool_calls`, `preserve_reasoning_in_history`, `options` (extra body fields, sent
verbatim), `prompt_addendum`, `reasoning` (`none`, `nemotron`, `toggle`, `effort`, `openrouter`, `anthropic`; other
words are ignored), `think_tags` and `images`.

**Pictures** (0.3.2). A model that reads pictures gets the ones you attach (`@shot.png`) and the ones `read` opens; any
other model gets their names, and you are told. Which one a model is comes from the models.dev snapshot; every Claude
model on `anthropic` and `claude-subscription` reads them; a model the snapshot does not know (Ollama, LM Studio, a
provider of your own) counts as one that does not. Your word wins:
`"models": {"ollama/qwen3-vl:8b": {"images": true}}`. If a server refuses a request because of its pictures, set
`"images": false` for that model, or change the model: the chat goes on with the names. On a chat-completions provider a picture is an
`image_url` part with a `data:` address, and a tool's picture follows its result in a `user` message, because a `tool`
message takes text only. At most the newest 20 pictures, and 20 MB of base64, go with one request. No real server was
tried with pictures.

A field a server rejects with `400 … Unsupported parameter(s): \`x\`` is dropped and the request retried once, with
one notice (`…; retrying without \`x\` (not sent to <model> again this session)`). A refused form of `thinking`
(`disabled`, `enabled`, `adaptive`) is handled the same way: the request goes again once in the form the model takes.

## 8. Thinking levels

The picker (`/model`), `/model`, `/effort [off|low|medium|high]` offer the levels the profile has; each kind sends
them its own way:

| kind | who | off | low / medium | high |
|---|---|---|---|---|
| `nemotron` | Nemotron | `chat_template_kwargs.enable_thinking: false` | `reasoning_budget` 1024 / 4096 where measured | `enable_thinking: true` |
| `toggle` | MiniMax M3.1 Flash, `enable_thinking` set | `enable_thinking: false` | not offered | `enable_thinking: true` |
| `effort` | OpenAI reasoning models (models.dev) | nothing (the model's default) | `reasoning_effort: "low"` / `"medium"` | `"high"` |
| `openrouter` | OpenRouter reasoning models | `reasoning: {"effort": "none"}`; `"low"` for a model that must reason | `{"effort": "low"}` / `"medium"` | `"high"` |
| `anthropic` | Claude (models.dev) | `thinking: {"type": "disabled"}`; the lowest effort where refused (§6) | not offered | `{"type": "adaptive"}` |
| `none` | the other six measured NVIDIA models, unknown models | nothing | not offered | nothing |

A model of kind `none` answers `/effort` with `<model> has no thinking levels`. Reasoning is read from
`reasoning_content`, from `reasoning`, and (with `think_tags`) from `<think>…</think>`. Only the Nemotron kind was
measured through hae.

## 9. The learned window

On a context-overflow error Haecceity reads the window from the message (`maximum context length is N`, `context
length of N`, `context window of N`, `N … maximum`), else halves the current one, compacts, and retries once. The
same when Claude Code refuses the prompt itself (`Prompt is too long`). The
window is kept per model reference in `<data_dir>/learned-limits.json` (next to `sessions/`) and used whenever it is
lower than the profile's.

## 10. Timeouts and limits

| Key (per provider) | Default | Meaning |
|---|---|---|
| `connect_timeout_ms` | 10 000 | TCP and TLS connect |
| `first_byte_timeout_ms` | 300 000 | wait for the response headers (a profile can raise it: GLM 360 000) |
| `stream_idle_timeout_ms` | 120 000 | between two stream chunks; also the whole wait for an error body |
| `requests_per_minute` | 30 on `nvidia`, none elsewhere | client-side spacing; halved for 60 s after 3 rate limits in a row |
| `provider.max_retries` | 5 | 5xx, timeouts, transport errors (429 is waited out separately) |

In the page: Settings › Providers and keys (**Wait to connect**, **Wait for the answer to start**, **Longest pause
inside an answer**, **Requests a minute**, **Tries after a failure**).

An error body is read up to 64 KiB, and the server's text kept in an error is cut to 2 000 characters.

**No redirects.** Provider requests (both dialects, `/models`, discovery) never follow a redirect: the next hop
would get the key headers, every configured header and the conversation (T43-002). A 3xx fails the turn with a
message naming only the target's scheme, host and port; set `base_url` to the new address if you trust it.

### The prompt cache

Many servers keep the beginning of a request (its tools, then the system text, then the messages) and read it from a
cache when the next request starts the same way. Haecceity counts the prompt tokens a server **reports** as read from
its cache: `cached_tokens` in the `usage` of the events, left out when it is 0. They are part of the prompt tokens, not
extra. `/usage` does not show them. A 0 means "nothing was cached" or "the server does not say": the two look the same.

Two subagents of the same agent, model and chat send the same tools and system text (a test pins it), so the second can
read what the first left there. A subagent and its caller never do: their tools and system text differ.

What each provider's public pages say (read on 2026-12-25; none of it was measured with Haecceity):

| Provider | What its pages say | What Haecceity does |
|---|---|---|
| `nvidia` | We found nothing about a prompt cache on the pages of the hosted API ([LLM APIs](https://docs.api.nvidia.com/nim/reference/llm-apis) and the Nemotron 3 Ultra pages). | Reads `usage.prompt_tokens_details.cached_tokens`; it was 0 in the two recorded answers that have it. |
| `anthropic` | Caching is opt-in: the request marks what to keep with `cache_control`. The prefix must reach a length that depends on the model (512 to 4 096 tokens). An entry lasts 5 minutes by default and can be read only after the first answer has started, so requests sent together can each miss. [Prompt caching](https://platform.claude.com/docs/en/build-with-claude/prompt-caching) | **Sends no `cache_control`**, so expect 0. Reads `cache_read_input_tokens`. |
| `claude-subscription` | A subagent has its own prompt and tools; its first request does not read its caller's cache. [Subagents and the cache](https://code.claude.com/docs/en/prompt-caching) | Requests the cache (§15.6) and reads `cache_read_input_tokens`. |
| `openai` | On by default for the models that support it, from 1 024 tokens on GPT-5.6 and later; the whole prefix must match, tool definitions included. [Prompt caching](https://developers.openai.com/api/docs/guides/prompt-caching) | Reads `usage.prompt_tokens_details.cached_tokens`. The page names the field of the Responses API only, which Haecceity does not use. |
| `openrouter` | Automatic for some providers (OpenAI, Grok, Z.AI, Gemini 2.5 and later among them); Anthropic and Alibaba models need `cache_control`. [Prompt caching](https://openrouter.ai/docs/guides/best-practices/prompt-caching) | Reads the same field, which the page documents. Sends no `cache_control`. |
| `llamacpp` | On by default (`--cache-prompt`); the number of slots (`--parallel`) is chosen automatically by default. [Server README](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md) | Reads the same field, which the page documents. |
| `vllm` | Prefix caching reuses full blocks from the start (`--enable-prefix-caching`). The count per request needs `--enable-prompt-tokens-details`. [Automatic prefix caching](https://docs.vllm.ai/en/latest/features/automatic_prefix_caching/) | Reads the same field, when the server sends it. |
| `ollama` | `OLLAMA_NUM_PARALLEL` (requests at once) is 1 by default on most backends ([FAQ](https://docs.ollama.com/faq)). We found no cached-token field on the [OpenAI compatibility page](https://docs.ollama.com/api/openai-compatibility). | Would read the same field; expect 0. |
| `lmstudio` | Four predictions at once by default with the llama.cpp engine ([Parallel requests](https://lmstudio.ai/docs/app/advanced/parallel-requests)). We found nothing about a prompt cache or its count. | Would read the same field; expect 0. |

Subagents run one at a time on `nvidia` and on the four local servers by default; `subagents.parallel_by_provider`
changes it ([EXTENSIONS.md](EXTENSIONS.md) §6).

## 11. What a project cannot do

A project's `hae.jsonc` cannot set `provider` or `providers` (dropped with the warning `<file>: provider
settings from a project config are ignored (they could redirect the API key)`, or `providers settings …`), so a
cloned repository cannot choose where your key goes or add a provider. Its `{env:NAME}` of a key variable becomes
empty (`… reads the API key; a project config cannot, replaced by nothing`). It can name a model (`model`,
`fallback_models`, `agent.<n>.model`, `command.<n>.model`) only on the provider you already use; one on another
provider is ignored with a warning (0.3.2): `<file>: model "<ref>" from a project config is on another provider than
your config's model; ignored. Set it in your own config to use it.`, or for an agent or a command `agent <name>: its
model <ref> is on another provider than this session and was set by the project; ignored. …`. It can also set `models.<id>` records, except
`options` (`<file>: models.<id>.options from a project config is ignored`: they would go into the body sent with
your key).

## 12. Troubleshooting by message

| Message | Meaning and fix |
|---|---|
| `no API key found: set NAME (tried: …)` | The provider has no key. Save one: Settings › Providers and keys in the page, or `hae key set <provider>`; or export the variable. `/doctor` lists each provider in use. |
| `provider <id>: set providers.<id>.base_url` | `custom`, or a provider you added, has no base URL. |
| `provider <id>: no such provider` | `hae models --provider <id>` with an id that is neither built in nor configured. |
| `the provider redirected (<status>) to <origin>; Haecceity does not follow provider redirects, set the provider's base_url to the new address if you trust it` | §10. |
| `authentication failed (<status>): …` | 401/403: wrong key for this provider, or the key lacks access to the model. |
| `model <id> unavailable (<status>): …` | 404/410: not deployed for your account or retired; the next model of Settings › Models › If the model is not available (`fallback_models`) is tried. |
| `bad request: … Unsupported parameter(s): \`x\`` | Retried once without `x` (§7). If it repeats, set the matching `models.<id>` key off. |
| `context length exceeded: …` | The window is learned and the history compacted (§9). |
| `rate limited: …` | Waited out (up to 15 minutes per request); lower **Requests a minute** (`requests_per_minute`). |
| `server error (<status>): …` | Retried up to `provider.max_retries`. |
| `no response within <ms> ms` | No response headers within `first_byte_timeout_ms`; raise **Wait for the answer to start** (Settings › Providers and keys) for slow queues. |
| `stream idle for <ms> ms` | No chunk within `stream_idle_timeout_ms` (**Longest pause inside an answer**). |
| `transport error: …` | Connect, TLS or reset; check `base_url` and the network (a sandbox proxy needs `SSL_CERT_FILE`). |
| `cannot decode response: …` | The server's stream is not OpenAI chat (or Messages for `anthropic`): check `dialect` and the `/v1` suffix. |
| `Claude Code is not installed where Haecceity runs. …`, `Claude Code isn't signed in where Haecceity runs it. …`, `Claude plan limit reached …`, `Incomplete upstream response (…)` | `claude-subscription`: §15.8. |
| `<model> has no thinking levels` | The model's kind is `none` (§8); set `models.<id>.reasoning` if you know its control. |

## 13. Upgrading from 0.2.0

- Names: NeMoSentinel (`nemo`), later Sentinel (`sentinel`), is now Haecceity (`hae`); config files, directories and
  variables were renamed. The Sentinel names are still read for one release (directories moved on first run).
- Configs: nothing to change. The `provider` block still configures NVIDIA; a model id without a known provider
  segment is still an NVIDIA id.
- Sessions: the session file format is 2 (a `provider` key; the model id is the id on that provider). Version 1 files
  load and resume on `nvidia`; a 0.2 `hae` refuses version 2 files.

## 14. The models.dev data

`data/models-dev.json` is a trimmed copy of `https://models.dev/api.json` (fetched 2026-12-28; providers `nvidia`,
`openrouter`, `openai`, `anthropic`; fields `context`, `output`, `tool_call`, `reasoning`, `temperature`,
`images`). models.dev lists no retired model, but the file keeps those it had (`--keep-missing`, T105-003): a proxy, a local endpoint or the
provider may still serve them. It is MIT licensed (`Copyright (c) 2025 models.dev`); the full licence text is the
file's `license` key and is reproduced in [`../NOTICE.md`](../NOTICE.md).

## 15. Claude on your Claude subscription (`claude-subscription`, experimental)

`claude-subscription` runs Claude models on your Claude Pro or Max plan through the **official Claude Code CLI**,
with no API key. Haecceity keeps its own agent loop, tools, permissions and compaction; Claude Code is only the
model client. It is a port, in behaviour, of the hermes-agent plugin `claude-subscription-directsdk`.

### 15.1 Set up

1. Install Claude Code: `curl -fsSL https://claude.ai/install.sh | bash` (Fable 5.2 needs Claude Code 2.1.321 or
   later, Haiku 5.5 2.1.293, Sonnet 5.5 2.1.284, Opus 5.5 2.1.280; run `claude update`). Haecceity looks for `claude`
   on `PATH`, then in `~/.local/bin`, `~/.claude/local`, `~/bin`, `~/.npm-global/bin`, `~/.bun/bin`,
   `~/.volta/bin`, the mise, asdf and Nix shims, `/opt/homebrew/bin` and `/usr/local/bin`; a `PATH` copy older than
   2.1.280 is passed over for a newer one there. Elsewhere: `export CLAUDE_SUBSCRIPTION_DIRECTSDK_COMMAND=/path/to/claude`.
2. Sign in with your Claude account: `claude auth login`. `/doctor` (with a `claude-subscription` model in use)
   says `claude code: credentials: ✓ (Claude Max)` or the exact command to run.
3. Pick a model: `hae --model claude-subscription/sonnet`, `"model": "claude-subscription/opus"` in your
   config, `/model claude-subscription/fable`, or a `claude-subscription` row in the `/model` picker (listed when
   `claude` is installed: your account's own models once Claude Code has answered, in the background, the first time
   the list is asked for; until then, and when it cannot answer, the built-in table, with a line saying why).

Authentication belongs to Claude Code: Haecceity never opens, copies, refreshes or prints its login (the Keychain on
macOS, `~/.claude/.credentials.json` elsewhere, or `CLAUDE_CODE_OAUTH_TOKEN`). The one thing it touches is an empty
`.oauth_refresh.lock` older than 60 s that a Claude Code that died mid-refresh left behind. `ANTHROPIC_API_KEY`,
`ANTHROPIC_AUTH_TOKEN` and `ANTHROPIC_FOUNDRY_API_KEY` are never passed to Claude Code (they would bill API usage),
nor any other provider's key. `CLAUDE_CODE_OAUTH_TOKEN`, `ANTHROPIC_CUSTOM_HEADERS` and
`CLAUDE_SUBSCRIPTION_DIRECTSDK_PROXY_AUTH` are key variables (§3): hidden from bash, hooks and every other
process Haecceity starts, redacted everywhere.

### 15.2 Models

| Route sent to Claude Code | Window | Short names |
|---|---|---|
| `claude-sonnet-5-6[1m]` | 1 000 000 | |
| `claude-sonnet-5-5[1m]` | 1 000 000 | `sonnet`, `sonnet-5.5` |
| `claude-sonnet-5[1m]` | 1 000 000 | |
| `claude-haiku-5-5[1m]` | 1 000 000 | `haiku` |
| `claude-haiku-4-5-20251001` | 200 000 | `claude-haiku-4-5` |
| `claude-opus-5-6[1m]` | 1 000 000 | |
| `claude-opus-5-5[1m]` | 1 000 000 | `opus` |
| `claude-opus-5[1m]` | 1 000 000 | |
| `claude-opus-4-8[1m]` | 1 000 000 | |
| `claude-fable-5-2[1m]` | 1 000 000 | `fable` |
| `claude-fable-5-1[1m]` | 1 000 000 | |
| `claude-mythos-5-2[1m]`, `claude-mythos-5-1[1m]` | 1 000 000 | verified organizations only; never in the picker |

Short, dotted and `anthropic/…` forms resolve to these. Another Claude id is sent as typed. It is
budgeted at 1 000 000 when it is a Fable or Mythos, a Sonnet from 5 or an Opus from 4.7, which run with that window by
default on every plan (Claude Code's documentation, 2026-12-27), and else at 200 000; Opus 4.6 and Sonnet 4.6 have 1M
only as `…[1m]`, on some plans or for usage credits, so a typed `…[1m]` id gets no window promise. **Claude Code's own
figure wins:** each answer says which window it used (`modelUsage.<model>.contextWindow`), and Haecceity budgets by that
from then on, larger or smaller (T105-002); not for an id Claude Code says it does not recognise. `/context`, `/usage`
and the `usage_updated` event show the window in use. To compact earlier (each request of a long chat counts in full
against your plan), set `"models": {"claude-sonnet-5-6": {"context_window": 200000}}`. Another vendor's id
(`gpt-5.1`, `o3`, `gemini-3-pro`) is refused at once with `Model not found for provider claude-subscription: …`,
so your `fallback_models` serve the turn. `hae models --provider claude-subscription` asks Claude Code for
your account's own picker (no model request), adding every pinned route it did not name; when Claude Code cannot answer (signed out, not
found, no answer in time), it prints the table above and a line `hae: built-in list: <why>`.

### 15.3 Thinking

`/effort` and the picker offer `off`, `low`, `medium`, `high`. On: `thinking: adaptive` (not on Haiku 4.5) and the
effort (`output_config.effort` and `--effort`). Off: `thinking: disabled`, except on the models that refuse it
(Fable, Mythos, Haiku 5.5, Opus and Sonnet from 5.5), where the lowest effort is sent instead. Thinking is shown as
reasoning; signed thinking goes back unchanged during a tool loop.

### 15.4 What it costs against your plan

Every request runs as one Claude Code request and counts against your plan's session (5-hour) and weekly limits.
Claude Code names its caller on every request, and Anthropic decides by that name whether a request counts against
your plan: **verified on 2026-12-17 with Claude Code 2.1.332**, Claude Code's own name for `claude -p` (`sdk-cli`, what
Haecceity sends by default, `caller: claude-code-default`) was counted against the plan (`5h-status: allowed`, extra
usage off), while `hae` was refused as a third-party app ("Third-party apps now draw from your extra usage").
This is Anthropic's behaviour, not a documented contract, and can change. The original plugin's README measured
`sdk-cli` drawing the 5-hour window about 1.7x faster per token than a client's own name (anthropics/claude-code#97074;
Max, Opus 5.5, October 2026; Anthropic documents no weighting). Claude Code asks for the
one-hour prompt cache on a subscription. **Fable on Pro (and Team/Enterprise standard seats) bills usage credits
from the first request**; Opus 1M may too on Pro. Past your plan limit the account may draw paid **extra usage**:
see `extra_usage` below, and turn extra usage off in your account if you never want it. `/usage` adds the plan
limits Claude Code reports (session, week, per model, extra usage, credits spent, share per surface), then the
plan-window status of the last answer a turn got in this Haecceity (`Last Claude answer (<time>): 5-hour window:
allowed, 12% used, resets …`, `7-day window: …`, `Extra usage: rejected, (out_of_credits)`), read from Anthropic's
`anthropic-ratelimit-unified-*` response headers.

### 15.5 Settings

`providers.claude-subscription.settings` in your own config (a project config cannot set them):

```jsonc
{
  "providers": {
    "claude-subscription": {
      "settings": {
        "caller": "claude-code-default",          // claude-code-default | hae: the caller name Claude Code sends
        "claude_config_dir": "~/.claude-work",   // a login made with CLAUDE_CONFIG_DIR=~/.claude-work claude auth login
        "max_concurrent": 4,                      // Claude Code processes at once in this Haecceity (about 250 MB each)
        "claude_code_telemetry": false,           // let Claude Code send its telemetry and error reports
        "extra_usage": "notify",                  // allow | notify | ask | stop
        "extra_usage_allowed_until": "",          // ask mode: an ISO time until which extra usage is allowed
        "extra_usage_reserve_percent": "",        // ask/stop: refuse once a plan window reaches this percent
        "upstream_url": "",                       // an organization gateway instead of https://api.anthropic.com
        "upstream_proxy": "",                     // http://host:port CONNECT proxy for that hop
        "upstream_ca_file": ""                    // a PEM bundle added to the system roots
      }
    }
  }
}
```

- **`caller`** (default `claude-code-default`): the name Claude Code gives its caller on every request
  (`cc_entrypoint` in its billing block, `(external, <name>)` in its User-Agent). `claude-code-default`: Haecceity sets
  no caller name and removes an inherited one, so Claude Code uses its own for a `claude -p` run (`sdk-cli` in Claude
  Code 2.1.332); on 2026-12-17 Anthropic counted it against the plan (§15.4). `hae`: Haecceity sets
  `CLAUDE_CODE_ENTRYPOINT=hae`; on 2026-12-17 Anthropic billed it as a third-party app's extra usage (refused
  with extra usage off). No other value is accepted (another product's name included):
  anything else refuses every request with a message naming the two. `HAE_CLAUDE_CALLER=hae|claude-code-default`
  in the environment overrides the setting for one run without editing config. The original plugin's README measured
  Claude Code's default `sdk-cli` drawing the 5-hour plan window about 1.7x faster than a client's own name (Max,
  Opus 5.5, October 2026; Anthropic documents no weighting). Anthropic's classification can change; §32h of
  `docs/TUI-MANUAL-TEST.md` re-checks it. `HAE_CLAUDE_SHAPE` (§15.9) records the caller in force and the resulting User-Agent and
  `cc_entrypoint`.
- **Login directory**: `claude_config_dir`, else `CLAUDE_SUBSCRIPTION_DIRECTSDK_CONFIG_DIR`, else `CLAUDE_CONFIG_DIR`,
  else Claude Code's default. `~/.claude` itself is never exported (macOS would look for a differently named
  Keychain item). Claude Code prefers `CLAUDE_CODE_OAUTH_TOKEN` (from `claude setup-token`) over a directory; a
  nonempty `claude_config_dir` drops an inherited token.
- **`max_concurrent`** (default 4): a call past the limit waits in order within its timeout, with one log warning
  after 2 s; not a whole number of at least 1: 4.
- **`claude_code_telemetry`** (off): off, Claude Code runs with `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC`,
  `DISABLE_TELEMETRY` and `DISABLE_ERROR_REPORTING` (the picker and `/usage` probes lift the first two unless you
  exported them). Always: `DISABLE_AUTOUPDATER`, `DISABLE_FEEDBACK_COMMAND`, `CLAUDE_CODE_DISABLE_TERMINAL_TITLE`.
- **`extra_usage`**: `allow` does nothing; `notify` logs one warning per limit window; `ask` refuses until you set
  `extra_usage_allowed_until` to the time the refusal names; `stop` refuses until the limit resets. In `ask` and
  `stop` a process that knows nothing yet asks Claude Code once (`get_usage`, no model request) and refuses when it
  cannot tell. An unknown value counts as `stop`. A refusal sends the turn to your `fallback_models`.
- **Gateway** (`upstream_url`, `upstream_proxy`, `upstream_ca_file`): the Claude login's bearer goes to that host
  (one log warning names it). `upstream_url` must be `https://` (`http://` only on loopback) with no
  credentials, query or fragment; the proxy's `user:password` goes in `CLAUDE_SUBSCRIPTION_DIRECTSDK_PROXY_AUTH`;
  gateway auth headers in `ANTHROPIC_CUSTOM_HEADERS`. An invalid value refuses every request (never a silent
  direct route). An inherited `ANTHROPIC_BASE_URL`, or a Bedrock, Vertex or Foundry switch, is refused.

### 15.6 How a request runs (what is sent, openly)

Each model call starts `claude -p --model <route> --input-format stream-json --output-format stream-json
--verbose --include-partial-messages --tools '' --system-prompt-file <f> --settings <f> --setting-sources ''
--strict-mcp-config --disable-slash-commands --max-turns 1 --permission-mode dontAsk --no-session-persistence
--mcp-config <json> [--effort <e>] --session-id <uuid>` in its own process group, in the private folder
`$TMPDIR/hae-claude-cwd-<uid>/<chat id>`: Claude Code names it to the model (so the chat's id leaves the machine in
that path), and the agent may use it without an ask. It is that chat's alone, and it is deleted with what is in it
when the chat ends: another chat's folder is a place outside the project like any other (T108-004). Claude Code's own tools, skills, settings files,
slash commands, memory, `CLAUDE.md` files, `@file` mentions, auto-compaction and retries are off. Haecceity's tools
are listed to it as `mcp__hae__<name>` by an inert inventory that refuses every call: Haecceity runs the tools.
The conversation is replayed as stream-json frames. `ANTHROPIC_BASE_URL` is a loopback relay on a random port and
route that forwards exactly **one** Messages request per call to `api.anthropic.com` (or your gateway) with Claude
Code's own headers and identity unchanged, and refuses Claude Code's own retries (`HAE_MODEL_ADMISSION_CONSUMED`),
except one after an expired login (so Claude Code can refresh it) or a connection failure before any byte. It
adds `eager_input_streaming` to tools and keeps the prompt-cache breakpoints on content the next call replays.
The environment Claude Code gets: no `CLAUDE_CODE_ENTRYPOINT` (an inherited one removed; `hae` with
`caller: hae`), `CLAUDE_CODE_DISABLE_ARTIFACT=1`,
`ENABLE_TOOL_SEARCH=false`, `CLAUDE_CODE_MAX_RETRIES=0`, `DISABLE_AUTO_COMPACT=1`, `DISABLE_COMPACT=1`,
`CLAUDE_CODE_TOTAL_TOKENS_REMINDER=off`, `CLAUDE_CODE_DISABLE_AUTO_MEMORY=1`, `CLAUDE_CODE_DISABLE_CLAUDE_MDS=1`,
`CLAUDE_CODE_DISABLE_FILE_MENTIONS=1`, `CLAUDE_CODE_MAX_OUTPUT_TOKENS`, the traffic flags above, and `USER`/`LOGNAME`
(without them Claude Code reads as signed out). A parent Claude Code or Agent SDK session's variables are removed
(`CLAUDECODE`, every `CLAUDE_AGENT_SDK_*`, `CLAUDE_CODE_CHILD_SESSION`, `CLAUDE_CODE_SESSION_ID`, …; the list is
`HOST_SESSION_ENV` in `claude_code/setup.rs`): started from a shell such a session opened (an Orca agent terminal, a
Claude Code `!` shell), Claude Code would otherwise send `agent-sdk/…` in its User-Agent and run as a nested session.
The relay speaks HTTP/1.1 and, to `api.anthropic.com` only, gzips bodies of 4 KB or more as Claude Code itself does
(off with `CLAUDE_CODE_GZIP_REQUEST_BODIES=0`, behind `upstream_proxy`, or with a custom CA variable set).

### 15.7 Limits

- Pictures are sent as on `anthropic` (§7); documents and structured output are not. `tool_choice` other than
  automatic and `parallel_tool_calls: false` are refused; `temperature` and `top_p` are dropped (subscription models
  reject them); `options` may only carry `max_tokens`, `stop_sequences`, `temperature`, `top_p`.
- One Claude Code process per call (about 250 MB, a spawn each time); the read-idle limit is
  `first_byte_timeout_ms` (300 s).
- One login per Haecceity: Hermes' login pool (several accounts in rotation) is not ported.
- List-price cost is not recorded; Windows is not specially handled.

### 15.8 Troubleshooting by message

| Message | Meaning and fix |
|---|---|
| `model … unavailable (503): Claude Code is not installed where Haecceity runs. Install Claude Code with …` | Install it, or set `CLAUDE_SUBSCRIPTION_DIRECTSDK_COMMAND` to its full path. A pinned path that is gone is named (`… points at <path>, which isn't there …`). |
| ``model … unavailable (401): Claude Code isn't signed in where Haecceity runs it. Sign in with `claude auth login` …`` | Run that exact command (it names `CLAUDE_CONFIG_DIR=…` when your login lives elsewhere). On macOS, when `claude auth status` says you are signed in but Haecceity runs from a service that cannot read the login Keychain: `claude setup-token` and export the token as `CLAUDE_CODE_OAUTH_TOKEN`. |
| `claude code: Claude Code would sign in with an Anthropic API key, …` (`/doctor`) | Claude Code is set up for API billing (an API key, a key helper, Bedrock/Vertex/Foundry): run `claude auth login` with your Claude account and remove the switch. |
| `bad request: OAuth provider refuses conflicting native auth/backend overrides: ANTHROPIC_BASE_URL` | Unset it (or `CLAUDE_CODE_USE_BEDROCK`/`VERTEX`/`FOUNDRY`) where Haecceity starts; use `upstream_url` for a gateway. |
| `model … unavailable (429): … (plan window resets at <time>)` | Your plan's session or weekly limit is used up; the turn moves to `fallback_models`. Wait for the reset, or allow extra usage in your account. |
| `rate limited: Incomplete upstream response (first upstream attempt: status 429 …)` | A short throttle while the window is open: waited out and retried. |
| `model … unavailable (429): Claude plan limit reached (resets at …): this account is now drawing paid extra usage, and the extra_usage setting is 'ask' …` | Set `extra_usage_allowed_until` to the time named, or `extra_usage` to `allow`/`notify`. |
| `… Could not check whether this Claude account is drawing paid extra usage (…)` | `ask`/`stop` could not ask Claude Code; fix the cause named, or set `extra_usage` to `notify`. |
| `model … unavailable (…): Claude refused this request and would bill it to extra usage ("Third-party apps now draw from your extra usage") …` | Anthropic classified the request as a third-party app's. With `caller: hae` the message names the setting and the one command that tries the default (`HAE_CLAUDE_CALLER=claude-code-default hae run …`, §15.5 `caller`); with the default caller it is an account matter. Run it again with `HAE_CLAUDE_SHAPE` (§15.9) and keep the line; check your plan's extra-usage settings at https://claude.ai/settings/usage (on Team/Enterprise, your admin). |
| `Incomplete upstream response (first upstream attempt: status …, capture …, native retries denied: …, upstream said: …) (request_id=req_…)` | The one admitted request failed; the status decides retry (5xx, no status) or not (400). Quote the request id to Anthropic support. |
| `Native API error: …` | Claude Code answered an error itself (for example `400 Claude Code … does not support this model`: run `claude update`). |
| `bad request: upstream_url must be an https:// URL …`, `upstream_proxy must be http://host:port …`, `upstream_ca_file '…' is not a readable PEM CA bundle …` | A gateway setting is set but unusable; fix or remove it. |
| `Invalid native stream-json output: …`, `Native history replay not supported …`, `Native exited before replay acknowledgment …` | The installed Claude Code speaks a different stream-json; `claude update`, and report the version (`claude --version`). The text ends with Claude Code's first stderr lines. |
| `Claude request timed out after N s waiting for a free Claude Code slot (… running, max_concurrent …)` | Raise `max_concurrent`, or run fewer subagents at once. |

### 15.9 Diagnosing a refused request: `HAE_CLAUDE_SHAPE`

Set `HAE_CLAUDE_SHAPE` to a file path and every `claude-subscription` turn appends one JSON line to it with the
**shape** of what was sent and what came back, and nothing secret:

```sh
HAE_CLAUDE_SHAPE=/tmp/claude-shape.jsonl hae run --model claude-subscription/sonnet "di hola"
cat /tmp/claude-shape.jsonl
```

Each line has `caller` (the `caller` value in force), `argv` (the relay's route, the temp folder and the session id replaced by `<relay>`, `<tmp>`,
`<session-id>`), `env_names` (the names of the variables `claude` got, no values), `entrypoint` (the caller name),
`sent` (method, path, `gzip`, the forwarded headers with values only for `user-agent`, `anthropic-version`,
`anthropic-beta`, `content-type`, `accept*`, `x-app`; every other header, `authorization` included, as `<len N>`; and
the body's structure with every text, token and identifier as `<len N>`, except Claude Code's own identity line and the
billing header's `cc_version`, `cc_entrypoint` and `cch`), `received` (status and the `anthropic-ratelimit-unified-*`
plan-window headers), `upstream_said` (Anthropic's error message), `native_retries_denied` and `exit_code`. Paste the
line into a bug report as is. Unset, nothing is written.

`HAE_NO_REAL_CLAUDE=1` is the test harnesses' guard: with it, only an absolute
`CLAUDE_SUBSCRIPTION_DIRECTSDK_COMMAND` is ever started (no `PATH` lookup, no install folder, no fallback), so a test
can never reach a real Claude Code.
