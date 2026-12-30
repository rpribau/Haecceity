# MCP servers

**In the page** (`hae serve --open`): **Settings › Connections › Add a server**, from the registry, at an address, or a
program on this computer ([WEB-UI.md](WEB-UI.md#connections-add-a-server)). A server's name in the list opens its waits,
its tools, **What it needs to sign in** (below), **Sign in** for a server with a sign-in page, and **Remove**; the switch uses or stops it in this project. The page and
the commands write the same file.

## From the command line

`hae mcp` manages MCP servers without touching your `hae.jsonc` (MC4). It is a CLI subcommand only: the
model cannot run it (it is neither a slash command nor a tool), because a server you add here is yours and starts
without a trust approval. Needs no API key. In a session, `/mcp` lists the servers and reconnects, enables or
disables one (README, "Commands"); a project server waits for your approval on the trust screen (`/trust`, or `/mcp`
alone in the TUI; [EXTENSIONS §11](EXTENSIONS.md#11-trust-what-a-project-can-and-cannot-do)).

| Command | Does |
|---|---|
| `hae mcp add <name> <url> [--header NAME=VALUE]…` | Adds a remote (streamable HTTP) server to `<config_dir>/mcp.json`. |
| `hae mcp add <name> [--env NAME=VALUE]… -- <command> [args…]` | Adds a local (stdio) server. |
| `hae mcp add --scope project …` | Writes the project's plain `hae.json` instead (refused when the project has a `hae.jsonc`, or `hae.json` is not plain JSON). A project server is pending until you approve it on the trust screen in a session ([EXTENSIONS §11](EXTENSIONS.md#project-code-waits-for-your-approval)). |
| `hae mcp list [--json]` | Every configured server: kind, program or host, env and header **names**, origin (`your config`, `mcp.json`, `project`), and `on here`/`off here` from `enable`/`disable`. |
| `hae mcp get <name> [--probe] [--json]` | One server (command flags named like secrets, env and header values, URL credentials and query never shown). `--probe` starts it, prints its tools, instructions, or the classified error with its last stderr lines, then stops it. |
| `hae mcp test <name>` | The probe alone: exit 0 when it connects, 1 when not. |
| `hae mcp remove <name>` | Removes a server `add` put in `mcp.json` (a server of your `hae.jsonc` or of a project is not this command's: it says so). |
| `hae mcp enable <name>` / `disable <name>` | On or off for the current project, in the same state file as `/mcp enable`/`disable` (`<data_dir>/mcp-state.json`). |
| `hae mcp login <name> [--no-browser] [--callback-port N]` | Signs in to a remote server with OAuth (below). |
| `hae mcp logout <name>` | Deletes your sign-in to it (its token files). |
| `hae mcp import [--from <tool>\|<path>] [--dry-run] [--yes] [--literal]` | Copies the servers of another tool into `mcp.json`: lists what it found, asks, writes (below). |

**Files.** `<config_dir>/mcp.json` is a user layer (`{"mcp": {…}}`, plain JSON, mode 0600), read right after your
`hae.json(c)`; any other key in it is ignored with a warning. It is never read from a project directory. A name
already defined anywhere is refused: remove it first.

**Approval (T54B).** A server of `mcp.json` starts only once you approved its definition, as a project server: the
trust screen (the terminal's, or the page's) asks at the start that first sees it, showing its program or address,
the header names and the `{env:}` variables it receives. The approval is yours, not a project's
(`<state_dir>/trust/user/`). A remote server, or a program whose `cwd` is a full path to a folder outside the open
project and outside every repository, is approved once for every project. Any other program (no `cwd`, a relative one,
a folder in a repository: `npx` servers among them) is asked once in each project, and starts in that project's root
(or its `cwd` under it); an approval is kept for up to 32 projects. Changing the entry asks again. The catalog's add on
the page records it as it writes. Without a person (scripts, CI), a rule in a layer you control approves it, as for
project servers: `"permission": {"mcp_project_server": {"<name>": "allow"}}` in `HAE_CONFIG_CONTENT` or your
`hae.jsonc`. Servers of your `hae.jsonc` start as before.

**Secrets.** A value that looks like a secret must be written as an `{env:NAME}` reference, resolved when hae
starts: every header value, an env value or command flag whose name contains `key`, `token`, `secret`, `pass`,
`auth`, `cred`, `cookie`, `session`, `bearer` or `private`, URL user info, and such a URL query parameter. Otherwise
`add` refuses and says how to write it:

```sh
hae mcp add linear https://mcp.linear.app/mcp --header 'Authorization=Bearer {env:LINEAR_TOKEN}'
```

`--literal` stores the value in clear anyway (user scope only: never in a project file) and prints a warning; the file
is 0600. `get --probe` and `test` print the server's output escaped, with every known secret value replaced by `***`,
and never start a server a project config defines (approve it in a session instead). No `hae mcp` verb approves
anything; `hae trust list` shows the approvals remembered for this project.

**Known limit: a secret passed as a command argument (T48-021).** A variable named in a header, in a URL's secret
part, or under a secret-shaped key (`env`/`environment` names, `*_env`) is a key variable: a project's config cannot
read it and the agent's `bash`, hooks and other servers do not inherit it. A variable that only appears as an argument
of a server's `command` (Context7's documented `--api-key {env:CONTEXT7_API_KEY}`, Postgres's `{env:DATABASE_URL}`)
is not: a cloned project's `hae.jsonc` can read it with `{env:}` and child processes inherit it. Pass the secret
through the server's `env`/`environment` under a secret-shaped name instead when the server accepts that (most read
their key from the environment), and do not run sessions in a project you do not trust with such a server configured.

## A server's secret typed in the page

**Settings › Connections**, the server's name, **What it needs to sign in**: the headers of a server at an address, or the
variables of a program, each **Set** or **Not set**. **Add its value** (or **Replace**) takes the value once; it is never
shown again. For `Authorization`, a value of one word gets `Bearer ` before it.

- The value is in `~/.local/share/hae/secrets/`, one file per value that only you can read; `mcp.json` (or your settings
  file) holds a reference to it. It is not encrypted: another program that runs as you, outside Haecceity, can read it.
- The model, its tools and commands cannot read that folder, in any mode; the server gets its own value only.
- A name the server does not have yet is asked about first, and so is a variable that can load code (`PATH`,
  `NODE_OPTIONS`, …). A server a project defines, one a layer above your files defines and one that runs outside the
  isolation get no secret from the page.
- **Remove** takes the name and the file away. If a secret file goes missing, the value is empty, a warning says so and
  Haecceity still starts: type it again.
- Removing the server, in the page or with `hae mcp remove`, deletes its secrets. A `hae` that a chat's command starts
  does not read them.

## From the web page: the MCP Registry

The web UI (`hae serve`) adds remote servers from the official MCP Registry (`registry.modelcontextprotocol.io`, or
the server `mcp_catalog.url` names in your own config): **Settings › Connections › Add a server**
([WEB-UI.md](WEB-UI.md#settings)). It is the same write as `hae mcp add <name> <url> --header …` into
`<config_dir>/mcp.json`, made by `hae serve` with the same writer and the same secret rule, one server at a time:

- **Only remote servers** whose address the registry gives as public `https`, with headers you name a variable for.
  A server that needs a program on this machine (npm, PyPI, a container) is counted, not offered: add it as **A
  program on this computer**, or with `hae mcp add <name> -- <command>`.
- **Its values after the add.** The page asks for each header's value once the server is added (above). Or, under **Use
  a variable of this computer**, you name an environment variable; the entry holds `{env:NAME}` and the page shows only
  whether it is set where `hae serve` runs. A variable that already holds
  another credential (a provider's key, a forge token, a web search key, `HAE_*`, the TLS and proxy variables) is
  refused: write such an entry with `hae mcp add` if you mean it.
- **What is shown is what is written.** The page shows the exact entry before the add; the add is refused unless that
  entry was shown at least 300 ms before, from this window, and the registry's record still hashes the same.
- **Only a person adds one.** The add needs a paired browser window; `hae run`, `--auto`, ACP, `serve --stdio`, a
  tool, a skill and the model cannot reach it. **Look for servers in the registry** (Settings ›
  Connections; `"mcp_catalog": {"enabled": false}` in the file) turns the catalog off.
- **The address is checked once, when you add it.** The chat's MCP client connects later to whatever the name then
  resolves to; a name that changes to a private address is not refused again.
- **After adding**, the server is yours as with `hae mcp add`: it starts in your next chat without a trust approval;
  a sign-in is **Sign in** in its sheet, or `hae mcp login <name>`. Nothing updates by itself: when the registry changes the record, its recipe
  says so; remove and add it again to take the new one. Where it came from is `<data_dir>/mcp-catalog.json`; **Remove**
  in the list is for a server listed there whose entry still points at the same host; any other is removed in its
  sheet, or with `hae mcp remove`.

What a search and a lookup reveal to the registry: the search words or the server's name, the time, and the client's
name and version (`Haecceity-Fetch/<version>`); nothing is asked in the background ([WEB.md](WEB.md)).

## Signing in to a remote server (OAuth)

Most hosted MCP servers (Linear, Sentry, Notion, GitHub, …) want you to sign in. When one does, it shows
`needs sign-in` (in `/mcp`, `hae mcp get <name> --probe` and the status line's `mcp` count with `!`) with the
command to run.

**In the page:** **Settings › Connections**, **Sign in** beside the server. It shows the address of the sign-in page and opens it
in a new tab when you click it; an address that is not on the server's own host, and a host other than the page's that gets the
answer, are named first. The token never reaches the page. In a terminal:

```sh
hae mcp add linear https://mcp.linear.app/mcp   # once
hae mcp login linear                            # opens your browser
```

`login` finds where the server signs people in (its protected-resource metadata, then its authorization server's
metadata), registers hae there (in this order: a client metadata document you host,
`mcp.<name>.oauth.client_metadata_url`, when the server takes them; a client you registered yourself,
`mcp.<name>.oauth.client_id`; else dynamic registration), and opens your browser on the sign-in page with PKCE. The
browser comes back to `http://127.0.0.1:<random port>/callback` (127.0.0.1 only; one request is answered, then the
listener closes). The answer's `state` and `iss` must match, or nothing is saved. The token is then kept in
`<data_dir>/mcp-auth/<issuer>/<server>.json` (mode 0600, folder 0700; a file others can read is ignored), refreshed
before it expires, and sent only to that server's exact URL, by a client that follows no redirect. Sessions and
`get --probe` use it from then on; `hae mcp logout linear` deletes it.

- **No browser on this machine** (SSH): `hae mcp login linear --no-browser` prints the address. Open it in a
  browser anywhere, sign in, and when the browser fails to load `http://127.0.0.1:…/callback?code=…`, copy that
  address from its address bar and paste it into the terminal, then Enter. `$BROWSER` names the program used to
  open the address when set.
- **A client you registered** with a fixed redirect: put `"oauth": {"client_id": "…", "callback_port": 33418}` in
  the server's entry (`mcp.json` or `hae.jsonc`) and register `http://127.0.0.1:33418/callback`.
- **Scopes**: `"oauth": {"scope": "read write"}`; by default hae asks for what the server advertises. When the
  server later answers `insufficient_scope`, the server shows `needs sign-in` again and the next `login` asks for the
  wider scope too.
- **From a session**: `/mcp login <name>` (also the Authenticate line `/mcp` prints under a server that needs
  sign-in, and the Authenticate choice on the trust screen for an approved project server) starts the same sign-in:
  your browser opens, the address is also in `/mcp`, and the server reconnects when it is done. There is no paste-back
  in a session: use `hae mcp login --no-browser` in a terminal for that.
- **What is refused**: a server that is not on this computer may not name an address of this computer (`127.0.0.1`, `localhost`) as
  its sign-in page, and a sign-in is never kept inside a git work tree.
- **What it never does**: put the token in an environment variable, a command line, a log, an event, the trace, a
  session file or an error message; send it to another host; let the model's tools reach the token folder (`read`,
  `grep`, `glob`, `list`, `edit` are denied there and a `bash` command naming it is refused in every mode). A server
  with an `Authorization` header in its config never uses sign-in (a refused header is a failure, not a sign-in).
- **Project servers**: a server a project config defines must be approved on the trust screen before anything
  connects to it, and it never gets the sign-in you made for your own server of the same URL: its sign-in is its own
  (from `/mcp login` in a session that approved it; `hae mcp login` refuses project servers). This holds for a
  project's `.mcp.json`, `.cursor/mcp.json` and `.vscode/mcp.json` too. A project server's `oauth` settings are part
  of its approval: changing them makes it pending again.
- **Changed settings**: a sign-in is tied to the server's `oauth` client and scope; after you change them, sign in
  again (the old token is not used).

## Servers and the isolation

On macOS and Linux a local server runs, like every command the agent runs, inside the isolation
([PROVIDERS.md](PROVIDERS.md#the-isolation-of-the-agents-commands)): it cannot read the sign-in tokens in
`<data_dir>/mcp-auth/`, the stored model keys or the other sign-ins, and cannot write `mcp.json`, `hae.jsonc` or
the trust store. The server's program is looked up on Haecceity's own `PATH` (only the check that it exists uses the
server's `PATH` and `cwd`), and it starts inside the isolation however it is found. Remote servers and `hae mcp
login` are not affected: the sign-in runs in Haecceity itself. The browser is opened by the system's own opener (`/usr/bin/open`, `xdg-open`) outside the
isolation, or, with `$BROWSER` set, by the program it names, when its file and folders are ones your own commands cannot
write; any other `$BROWSER` is started inside the isolation.

A server that loads a `.env` file of its own does not get it inside unless your own `permission.read` rules allow the file:
[PROVIDERS.md](PROVIDERS.md#env-files-and-the-agents-commands).

A local server that must sign in through a browser by itself, or keep a token in a folder of Haecceity's, fails
inside. Name it in `isolation.outside` in your settings file, by hand (`"isolation": {"outside": ["mcp:<name>"]}`) and it
starts with no policy, reading and writing as you; a project server of the same name does not get this. **It runs outside
only when its program is installed where your account cannot write** (`/usr/bin/…`), whether `command` names it by its
full path or by a bare name. One that your account can write (`npx`, `uvx` or `node` from Homebrew, anything in
`~/.local/bin`) still starts, inside the isolation, because a command the agent runs could replace it, and Haecceity says
so at start: install it where your account cannot write, or name such a copy, to run it outside. A relative path, `env`,
and a script that starts with `#!/usr/bin/env` start inside too. A server outside gets your `PATH` without its relative
and empty entries, the open projects, their worktrees and the temporary folders, unless its own `environment` sets one;
what it starts by name itself is not checked ([PROVIDERS.md](PROVIDERS.md#the-isolation-of-the-agents-commands), Known
limits). Wherever they are installed, `npx`, `uvx` and `node server.js` act on files the
agent can edit: outside, they give the agent your keys, so do not list them. `hae mcp test` and `hae mcp get --probe` start a listed server outside, as a session does. Or start
that session with `HAE_ISOLATION=off`. On Windows, and wherever Haecceity says the isolation is off, servers run
as they did.

## Importing servers from another tool

`hae mcp import` reads the MCP servers you set up in another tool, lists them, asks `add N server(s) to
…/mcp.json? [y/N]` and adds them to `<config_dir>/mcp.json` (your `hae.jsonc` is never written). It starts
nothing. Like those of `hae mcp add`, each starts once you approve it: the trust screen asks at the next start
(T54B: anything with your file access, a session's `bash` included, can write `mcp.json`, so only your approval of
a definition starts it; the catalog's add on the page is that approval). `/mcp` lists them.

| `--from` | Reads |
|---|---|
| (none) | every tool below whose file exists, except Hermes |
| `claude-code` | `~/.claude.json`: `mcpServers` (user scope) and the local-scope servers of the current project |
| `claude-desktop` | `claude_desktop_config.json` (macOS `~/Library/Application Support/Claude/`, Linux `~/.config/Claude/`) |
| `cursor` | `~/.cursor/mcp.json` |
| `vscode` | the user `mcp.json` of VS Code (macOS `~/Library/Application Support/Code/User/`, Linux `~/.config/Code/User/`) |
| `opencode` | `~/.config/opencode/opencode.json(c)`, key `mcp` |
| `codex` | `~/.codex/config.toml`, tables `[mcp_servers.<name>]` |
| `<path>` | that file: `.toml` as Codex, `.yaml`/`.yml` as Hermes, anything else as JSON(C) with `mcpServers`, `servers`, `mcp` or `mcp_servers` |

Hermes' `config.yaml` (`mcp_servers:`) is read only from a path you give (`--from ~/.hermes/config.yaml`); `--from
hermes` alone says so, and hae never looks in `~/.hermes` by itself.

What changes on the way, each shown under the server it applies to:

- **Variables** become hae references, resolved when a session starts: `${VAR}`, `${env:VAR}` → `{env:VAR}`;
  `${VAR:-default}` → `{env:VAR}` (the default is dropped); `${userHome}` → `{env:HOME}`; VS Code's `${input:id}` →
  `{env:ID}` (set that variable yourself); Codex `env_vars`, `bearer_token_env_var` and `env_http_headers` become
  `{env:}` references too. A server using `${workspaceFolder}`, another `${…}` form or a `{file:}` is not imported
  (add it in the page, **Settings › Connections**).
- **Secrets in clear are not copied**: the rule of `hae mcp add` (every header value, an env value or flag named
  like a key, token, secret, password…, URL user info or such a query parameter). Such a server is listed as not
  imported, naming the value but never showing it; `--literal` copies it in clear (`mcp.json` is 0600).
- **Model providers' API keys are removed**: an env or header named like one (`NVIDIA_API_KEY`, `ANTHROPIC_API_KEY`,
  every `api_key_env` of your providers) or reading one. A command or URL that reads one is not imported.
- **Names** keep letters, digits, `_` and `-` (others become `-`); a name defined anywhere already is skipped (remove
  it first), and of two files with the same name the first one listed wins. Every name and value shown is escaped.
- `type: sse` (legacy) is imported as streamable HTTP and may not connect; VS Code's `envFile` and a relative `cwd` are
  dropped with a note. `enabled: false`/`disabled: true`, Codex `enabled_tools`/`disabled_tools` and timeouts, and
  Hermes `tools.include`/`exclude`, `timeout`, `connect_timeout` carry over.

A file that cannot be read is named with the reason and only a line and column (never a line of the file, which
may hold a token); YAML nested deeper than hae reads (indentation past 128 columns, more than 32 block
indicators on one line, or 64 levels) is refused before it is parsed (T45-006, T45-007). A name that only a
project file defines does not block your import (T45-008): your server wins over the project's anyway.

`--dry-run` stops after the list; `--yes` writes without asking (with no answer on stdin nothing is written).

**A project's files are different.** A repository's `.mcp.json` (Claude Code), `.cursor/mcp.json` and
`.vscode/mcp.json` at its root are read by every session, with the same translation, as **project servers**: pending
until you approve them on the trust screen (`/trust`), like a server in the project's `hae.json`
([EXTENSIONS §11](EXTENSIONS.md#11-trust-what-a-project-can-and-cannot-do)). The project's own `hae.json(c)` wins
over them, your config over both; a file that cannot be read (larger than 1 MiB, not valid, a link out of the project)
only warns. `hae mcp import --from .mcp.json` (any file inside a git repository, or named like these) is refused:
a project file never becomes yours. To silence them, reject them on `/trust` or set `"permission":
{"mcp_project_server": "deny"}` in your own config.

## Presets: web search and a browser

Skills that need a web search or a browser show `needs: web_search` or `needs: browser…` (`hae extensions`).
Two servers that provide them (the package names are the maintainers' published ones as of 2026-12; check them before
use):

```sh
# Web search (Brave Search API; key from https://brave.com/search/api/ in BRAVE_API_KEY)
hae mcp add brave --env 'BRAVE_API_KEY={env:BRAVE_API_KEY}' -- npx -y @brave/brave-search-mcp-server

# Browser (Playwright: navigate, click, type, screenshot)
hae mcp add browser -- npx -y @playwright/mcp@latest
```

Then `hae mcp test brave` and `hae mcp test browser` (the first `npx` run downloads the package; raise
`startup_timeout_ms` in `mcp.json` if it times out).

> **Note (0.3.0, the web engine):** Haecceity has its own `web_search` now ([`WEB.md`](WEB.md)), so `needs: web_search`
> is met without a server; the Brave preset is optional and, unlike the built-in engine, sends your queries to a
> search company. The browser preset is what `webfetch` points to when a page needs JavaScript ("this page needs
> JavaScript; see docs/MCP.md for the browser preset"): the built-in engine never runs a page's scripts.

## What a server's tool definitions may send the model

A server writes its tools' names, descriptions and input schemas; hae caps and escapes them before the model,
`/tools`, `/mcp` and `/doctor` see them (T42-010): a name (`server_tool`) at 64 characters, a description at 4 096
characters, every string in the schema at 1 024 characters, and the whole schema at 32 KiB (past that it is replaced by
an empty object schema that says so). A cut text ends in `[cut by hae: N more characters]`; control, bidi and
invisible characters are escaped (`\u{1b}`), newlines and tabs kept. A cut is logged with the server's name.

## Pictures in a tool's result

When a tool answers with pictures (a browser's screenshot, for example), the first one is kept with the chat, as a picture
the agent reads is, and is sent to a model that reads pictures. It must be a PNG, JPEG, GIF or WebP of at most 3 750 000
bytes and 8000 pixels a side; what it is, its content decides, not what the server says. The result's first lines say what
was kept and what was not:

```
[picture: 1280x720, image/png, 421888 bytes]
[2 more pictures were not kept]
```

A picture inside an embedded resource, a link to one, and the pictures of a call that failed are not kept. The links and files a
result holds are named in it, a result that is only structured data is shown as JSON, and sound is named and not kept.

## A server's prompts: `/server:prompt`

A prompt that a connected server offers is a command: type `/linear:triage`, with its arguments after it. The page and the
terminal list them with the server's name.

The text it brings is the server's, not yours. It is shown to you whole each time before it goes, with Send and Cancel, in every
permission mode, `yolo` included; there is no "always". Afterwards the message says which server it is from and opens to the text
that went. It allows nothing by itself.

`/mcp` lists a server's prompts and says why one is not offered: a command of yours keeps its name, and a server gives at most 50.
`mcp.<name>.prompts: false` turns them off for a server; a project can only turn them off. `hae run` and subagents cannot use them.
Cancelling does not give back what you had attached.

## A server's resources: `@server:`

Type `@` and the server's name and `:` in the message (`@linear:export`) to see what the server can give, found by name or
address. Choosing one attaches it: the server is asked for it when the message goes, for at most 10 seconds. Text goes up to
50 KB and 2,000 lines; a picture as any attached picture; anything else is refused by name. The list shows 200 at a time; type
part of the name to find the rest. `/mcp resources <server> [filter]` prints the same list.

The agent has two tools for it, `<server>_resources_list` and `<server>_resources_read`, which ask as the server's other tools do
and follow `include` and `exclude`. A tool of the server's own by that name stays, and `/mcp` says so.

What a resource says is the server's text, and the model is told it is content, not instructions. Haecceity never opens a
resource's address itself. `mcp.<name>.resources: false` turns all of it off for a server. The
first 5,000 resources of a server are known; templates and subscriptions are not used.
