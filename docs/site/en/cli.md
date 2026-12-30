# The hae command

`hae` alone opens the terminal. With a word after it, it does one thing and ends. `hae <command> --help` prints the same as this page, in more words.

## Options of every command

| Option | What it does |
|---|---|
| `--model <MODEL>` | Uses this model, as `provider/model` |
| `--agent <AGENT>` | Starts with this [agent](subagents.md#your-own-agent) |
| `-c`, `--continue` | Opens the most recent chat of the project |
| `--session <SESSION>` | Opens the chat with this id |
| `--permission-mode <MODE>` | Starts in `manual`, `accept-edits`, `plan` or `auto` |
| `-h`, `--help` | Prints the help |

These two work only without a command:

| Option | What it does |
|---|---|
| `--yolo` | Starts in [yolo](permission-modes.md). Only in a git repository, and not as root. |
| `-V`, `--version` | Prints the version |

Many commands take `--json` and then print JSON for a program to read. The tables say which.

## Chats

| Command | What it does |
|---|---|
| `hae run <PROMPT>...` | [Runs one turn](scripts.md) and prints the answer |
| `hae serve` | Opens [the page](page.md) |
| `hae app` | Opens this folder in [the desktop app](desktop-app.md) |
| `hae acp` | Talks to [an editor](scripts.md#in-an-editor) |

| Option | Of | What it does |
|---|---|---|
| `--format <FORMAT>` | `run` | `text`, or `json` for one event a line |
| `--auto` | `run` | Says yes when something asks, with [exceptions](scripts.md#when-something-would-ask) |
| `--check <CMD>` | `run` | A command that must pass when the turn ends |
| `--port <PORT>` | `serve` | The port. `0` takes any free one. |
| `--open` | `serve` | Opens the link in your browser |
| `--max-sessions <MAX_SESSIONS>` | `serve` | How many chats can be live. 4 if you do not say. |
| `--yolo` | `serve` | Offers yolo in the page |
| `--stdio` | `serve` | No page: a program talks to it on its input and output |

`hae run` ends with these codes: 0 finished, 1 failed, 2 wrong command line, 3 stopped because it repeated itself, 4 the check failed.

## Set up and look

| Command | What it does |
|---|---|
| `hae setup` | Chooses a provider and a model, step by step |
| `hae doctor` | [Checks the setup](troubleshooting.md). Ends with 1 if something failed. |
| `hae update` | [Updates Haecceity](updating.md) to the newest stable version |
| `hae models` | Lists the models of a provider |
| `hae commands` | Lists the slash commands |
| `hae extensions` | Lists agents, commands, skills, hooks, plugins and language servers, and the warnings |
| `hae learn` | Counts what went wrong, for each model |
| `hae trust list` | Lists what you approved in this project |
| `hae trace show <SESSION>` | Shows the evidence of a chat |
| `hae trace replay <FILES>...` | Works out the outcomes again from files |

| Option | Of | What it does |
|---|---|---|
| `--provider <PROVIDER>` | `models` | Another provider than that of your model |
| `--days <DAYS>` | `learn` | The last days to count. 30 if you do not say. |
| `--mode <MODE>` | `learn` | `tui`, `run` or `all` |
| `--check` | `update` | Asks whether there is a newer version and changes nothing |
| `--root <ROOT>` | `trace replay` | The folder of the project, for a file of events |
| `--protected <PROTECTED>` | `trace replay` | A pattern of files that should not change. Can be repeated. |
| `--json` | `commands`, `learn`, `trust list`, `trace replay` | Prints JSON |

## Keys

| Command | What it does |
|---|---|
| `hae key set <PROVIDER>` | [Saves a key](keys.md). It asks for it, or reads one line of its input. |
| `hae key list` | Says where each key comes from |
| `hae key remove <PROVIDER>` | Removes a saved key |

| Option | Of | What it does |
|---|---|---|
| `--json` | `key list` | Prints JSON |

## The knowledge map

| Command | What it does |
|---|---|
| `hae knowledge build` | Builds or updates [the map](knowledge-map.md) |
| `hae knowledge status` | Counts, size and last build |
| `hae knowledge open <NAME>...` | A thing and what it connects to. Ends with 1 if there is none. |
| `hae knowledge more <NAME> <RELATION>` | The rest of a long group |
| `hae knowledge show <NAME>...` | The lines it is made of |
| `hae knowledge find <TEXT>...` | Finds things |
| `hae knowledge made <NAME>...` | Which chats made it |
| `hae knowledge chats` | The chats of the project |
| `hae knowledge me` | Your projects on this computer |
| `hae knowledge map` | The whole map as JSON |
| `hae knowledge purge` | Deletes now what is no longer true |
| `hae knowledge forget <KEY>` | Deletes the map of a project whose folder is gone. `/knowledge status` shows the key. |

| Option | Of | What it does |
|---|---|---|
| `--all` | `knowledge find` | Searches all your projects |
| `--in` | `knowledge more` | What points to it, and not what it points to |
| `--kind <KIND>` | `knowledge more` | `dependency`: what a package depends on |
| `--offset <OFFSET>` | `knowledge more` | Skips the first ones |
| `--limit <LIMIT>` | `knowledge more`, `knowledge made` | How many to show |
| `--yes` | `knowledge purge`, `knowledge forget` | Does not ask |
| `--json` | `knowledge build`, `knowledge status`, `knowledge open`, `knowledge more`, `knowledge made`, `knowledge chats`, `knowledge find`, `knowledge me` | Prints JSON |

## MCP servers

| Command | What it does |
|---|---|
| `hae mcp add <NAME> <URL>` | [Adds a server](mcp.md) at an address |
| `hae mcp add <NAME> -- <COMMAND>...` | Adds a program on this computer |
| `hae mcp list` | Lists the servers |
| `hae mcp get <NAME>` | Shows one, without its secrets |
| `hae mcp test <NAME>` | Starts one and says whether it works |
| `hae mcp enable <NAME>` | Turns one on in this project |
| `hae mcp disable <NAME>` | Turns one off in this project |
| `hae mcp login <NAME>` | Signs in to one |
| `hae mcp logout <NAME>` | Deletes that sign-in |
| `hae mcp import` | Copies the servers of other tools |
| `hae mcp remove <NAME>` | Removes one |

| Option | Of | What it does |
|---|---|---|
| `--header <NAME=VALUE>` | `mcp add` | A header, with the key as `{env:NAME}`. Can be repeated. |
| `--env <NAME=VALUE>` | `mcp add` | A variable of the program. Can be repeated. |
| `--scope <SCOPE>` | `mcp add` | `user`, or `project` to write it in the project's `hae.json` |
| `--literal` | `mcp add`, `mcp import` | Keeps a key as plain text |
| `--probe` | `mcp get` | Starts it and lists its tools |
| `--no-browser` | `mcp login` | Prints the address and does not open it |
| `--callback-port <CALLBACK_PORT>` | `mcp login` | The port the browser comes back to |
| `--from <TOOL\|PATH>` | `mcp import` | One tool, or a file |
| `--dry-run` | `mcp import` | Only shows what it would add |
| `-y`, `--yes` | `mcp import` | Does not ask |
| `--json` | `mcp list`, `mcp get` | Prints JSON |

## Skills

| Command | What it does |
|---|---|
| `hae skills search <QUERY>...` | Searches the official [skills](skills.md) |
| `hae skills install <IDENTIFIER>` | Installs one |
| `hae skills list` | Lists the installed ones |
| `hae skills inspect <TARGET>` | Shows one, installed or not |
| `hae skills check [NAME]` | Looks for newer versions |
| `hae skills update [NAME]` | Gets them |
| `hae skills uninstall <NAME>` | Removes one |

| Option | Of | What it does |
|---|---|---|
| `--allow-dangerous` | `skills install`, `skills update` | Installs it although the scan found something dangerous |
| `--json` | `skills list` | Prints JSON |

## The web

| Command | What it does |
|---|---|
| `hae web search <QUERY>...` | [Searches](web.md) |
| `hae web fetch <URL>` | Reads a page |
| `hae web sources` | Lists the sites it can search |
| `hae web log` | Lists the requests it made |
| `hae web index stats` | Counts the pages it kept |
| `hae web index clear` | Deletes them |
| `hae web index export <FILE>` | Writes them to a file |
| `hae web crawl` | Reads linked pages for some time |

| Option | Of | What it does |
|---|---|---|
| `--category <CATEGORY>` | `web search` | `reference`, `docs`, `code`, `packages`, `qa`, `papers`, `security`, `standards` or `news` |
| `--sources <SOURCES>` | `web search` | Only these sites, with commas |
| `--site <SITE>` | `web search` | Only inside this host |
| `--recency <RECENCY>` | `web search` | `day`, `week`, `month` or `year` |
| `--no-read` | `web search` | Does not open the pages it found |
| `--query <QUERY>` | `web fetch` | Only the passages about this |
| `--format <FORMAT>` | `web fetch` | `markdown`, `text` or `html` |
| `--check` | `web sources` | Sends one request to each site |
| `--last <LAST>` | `web log` | How many. 50 if you do not say. |
| `--clear` | `web log` | Deletes the list |
| `--for <DURATION>` | `web crawl` | How long, such as `90s`, `2m` or `1h`. At most `2h`. |
| `--json` | `web search` | Prints JSON |

## GitHub and Gitea

| Command | What it does |
|---|---|
| `hae forge login <HOST>` | [Signs in](team-start.md) |
| `hae forge status` | Says where you are signed in |
| `hae forge check <HOST>` | [Checks a host](team-gitea.md#check-it), one line for each thing |
| `hae forge logout <HOST>` | Deletes the sign-in |

| Option | Of | What it does |
|---|---|---|
| `--pat-env <VAR>` | `forge login` | Uses the token in this variable |
| `--no-browser` | `forge login` | Prints the address and does not open it. Gitea only. |
| `--repo <OWNER/NAME>` | `forge check` | Also checks this repository |
| `--json` | `forge login`, `forge status`, `forge check` | Prints JSON |

## Team

| Command | What it does |
|---|---|
| `hae team init <REMOTE>` | [Starts a team](team-start.md) in an empty repository |
| `hae team join <REMOTE>` | Joins one |
| `hae team status` | Your role, the last sync, what waits |
| `hae team sync` | Gets and sends what is new |
| `hae team publish` | Shows a chat's [work record](team-work.md), asks, and publishes it |
| `hae team withdraw <PACKET>` | Takes one back |
| `hae team export [REPOSITORY]` | Writes the board as an HTML file |
| `hae team rebuild` | Reads the team's files again from the start |
| `hae team rotate-key` | Makes a new key to sign with |

For leads:

| Command | What it does |
|---|---|
| `hae team roster add <LOGIN>` | Accepts a member's key |
| `hae team roster add-lead <ACCOUNT>` | Adds a lead |
| `hae team roster retire-key <FINGERPRINT>` | Stops accepting a lost key |
| `hae team roster scope <ACTION> <ENTRY>` | `add` or `remove` an owner or a repository |
| `hae team remove <LOGIN>` | Marks a member as gone |
| `hae team directive new` | Writes a directive |
| `hae team ontology new <LABEL> [DEFINITION]` | Adds a word |
| `hae team ontology propose <LABEL> [DEFINITION]` | Proposes one. Members can too. |
| `hae team ontology approve <TOPIC\|PROPOSAL>` | Accepts a topic or a proposal |
| `hae team ontology reject <PROPOSAL>` | Refuses a proposal |
| `hae team ontology rename <SLUG> <LABEL>` | Renames a word |
| `hae team ontology merge <FROM> <INTO>` | Joins two |
| `hae team ontology unalias <SLUG> <ALIAS>` | Takes another name off |
| `hae team ontology retire <SLUG>` | Stops using one |
| `hae team ontology restore <SLUG>` | Uses it again |
| `hae team ontology lock <SLUG>` | Marks it as settled |
| `hae team ontology unlock <SLUG>` | Takes the mark off |

| Option | Of | What it does |
|---|---|---|
| `--as <ACCOUNT>` | `team init`, `team join` | Your account, such as `github.com/ana` |
| `--name <NAME>` | `team join` | The name the others see |
| `--lead-key <FINGERPRINT>` | `team join` | The lead key that the lead read out to you |
| `--session <SESSION>` | `team publish` | The chat. It is required. |
| `--view` | `team publish` | Only shows the record |
| `--yes` | `team publish` | Publishes without asking |
| `--out <FILE>` | `team export` | The file to write |
| `--force` | `team export` | Replaces it if it exists |
| `--key <KEY>` | `team roster add` | The member's key, as `SHA256:…` |
| `--public <PUBLIC>` | `team roster add-lead` | The public key, as `ssh-ed25519 …` |
| `--title <TITLE>`, `--body <BODY>` | `team directive new` | The text |
| `--applies-to <APPLIES_TO>` | `team directive new` | `team`, `repo:<host>/<owner>/<name>` or `concept:<slug>`. Can be repeated. |
| `--important` | `team directive new` | Puts it first |
| `--valid-from <VALID_FROM>`, `--valid-to <VALID_TO>` | `team directive new` | The dates it counts |
| `--supersedes <ID>` | `team directive new` | The directive it replaces |
| `--json` | `team …`, except `team export` | Prints JSON |
