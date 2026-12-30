# What the agent can touch

A command the agent runs is a program on your computer, started with your account. The isolation is a set of limits that macOS or Linux puts on that program. It is on by default. Check it with `hae doctor`:

```text
ok    isolation   on: the commands the agent runs cannot read your stored keys or .env files, or change Haecceity's settings
```

It covers every program Haecceity starts for the agent: commands, background jobs, hooks, MCP servers and language servers. It works on the file itself, so it does not matter how a command spells the path.

## Closed

A command **cannot read**:

- your saved provider keys, your sign-ins to GitHub, Gitea and MCP servers, and your team key
- your chats and the knowledge map's files
- the rest of Haecceity's data and state folders (`~/.local/share/hae`, `~/.local/state/hae`): saved tool outputs, memory, logs, approvals. A skill's own files stay readable
- `.env` files that you did not allow
- the folders of your browsers, with their sign-ins and history

A command **cannot change**:

- Haecceity's settings, its data and the `hae` program
- the desktop app
- your global git settings
- `~/Library/LaunchAgents` on macOS

A command also **cannot** type into or read your open terminals, your `tmux` and `screen` sessions, or connect to the page of `hae serve`.

## Open

A command **can**:

- read and change every other file of yours, inside and outside the project, including `~/.ssh` and `~/.zshrc`
- use the network
- ask a program that runs outside the limits, such as Docker, to do something for it

This is the same in [a chat with no folder](no-folder.md), with one difference: a command that names no folder runs in your home folder, so a careless `rm -r *` reaches all of it. The question before the command shows the folder.

So the isolation protects Haecceity's own secrets and a few others. It is not a sandbox. The [permission mode](permission-modes.md) decides whether a command runs at all.

The agent's own tools for reading and editing files are not commands. They ask before they leave the project, except in yolo. With no project they ask for every folder.

## .env files

A `.env` file goes to the model only with your yes. This covers `.env`, `prod.env`, `.env.local` and the like, in any folder. `.env.example` is open.

- When a command names the file, Haecceity asks you. Your yes covers that command and that file.
- When a command reaches the file without naming it, the system refuses the file and the command goes on:

```text
grep: ./.env: Operation not permitted
```

A program that loads `.env` by itself does not get it either. Node scripts with `dotenv` often say nothing and run without the variables. Have the agent name the file in the command, or [allow it with a rule](permission-rules.md#let-the-agent-use-a-env-file).

A `.env` file that was ever committed to git can still be reached through git's own store. Replace the keys in it.

## What stops working

| You see "Operation not permitted" from | What to do |
|---|---|
| `git config --global …`, `git lfs install` | Run it yourself, or set it for the project with `git config` |
| `sudo`, `crontab`; on macOS `open`, `launchctl`, `brew services`, `diskutil` | Run it yourself |
| `swift build` and other `swift` package commands on macOS | Add `--disable-sandbox` |
| Chromium, Electron or Playwright started by a test | Start it with `--no-sandbox` |
| A tool that needs your browser's sign-in | Run it yourself |

## When it is off

Haecceity says so when it starts, and the terminal shows `isolation off` in its last line:

```text
isolation: off: <reason>. Commands the agent runs can read your stored keys and .env files and change Haecceity's settings; hae doctor says more.
```

The usual reasons:

| Reason | Meaning |
|---|---|
| `Haecceity runs as root` | Common in containers. Start it as a normal user. |
| `Linux … is too old, it needs 5.14` | Ubuntu 20.04, Debian 11 and RHEL 8 are too old. |
| `turned off in your settings` | The setting below. |
| `Haecceity already runs inside a sandbox` | It was started inside another sandbox. |

On Linux it was tested on Ubuntu 22.04 and 24.04. Other systems with kernel 5.14 or later have what it needs but were not tried.

## Turn it off

For one run:

```sh
HAE_ISOLATION=off hae
```

For good, in your settings file:

```jsonc
{ "isolation": { "children": "off" } }
```

The page can turn it on again (**Settings › Isolation › Turn it on**) but never off. A project cannot change it.

The reason to turn it off is speed on Linux, where each file a program opens takes a little longer. A search over 20,000 files took 0.36 seconds instead of 0.06 in our measurement; a build took about the same time. On macOS the cost is about 10 milliseconds a command.

## Let one program out

An MCP server that must sign in through your browser cannot work inside. Name it in your settings file:

```jsonc
{ "isolation": { "outside": ["mcp:github"] } }
```

The forms are `mcp:<server>`, `lsp:<server>` and `hook:<name>`. The program then runs with all your rights. Haecceity accepts it only when it is installed where your account cannot write, such as `/usr/bin`. A program in `~/.local/bin` or in Homebrew's folder still starts inside, and Haecceity says why when it starts. In the page, **Settings › Isolation** lists what is outside and **Move inside** takes one back in; it never puts one out.
