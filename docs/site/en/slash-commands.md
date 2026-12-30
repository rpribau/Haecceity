# Slash commands

Type `/` in a chat to see the commands. `/help` lists them all, and `/help knowledge` shows one.

`<x>` is something you replace. `[x]` is optional. `a|b` means one of them. The last column says where a command works: **T** in the terminal, **P** in the page, **S** in a script with `hae run "/…"`.

## Chat

| Command | What it does | |
|---|---|---|
| `/new`, `/clear`, `/reset` | Starts a new chat | T P |
| `/resume [n\|id\|title]`, `/continue` | Opens a past chat of this project | T P |
| `/rename <title>` | Names the chat | T P |
| `/branch [--at <n>] [title]`, `/fork` | Continues in a copy of the chat, up to turn `n` | T P |
| `/search [--all] <text>` | Searches past chats of this project, or of all | T P S |
| `/export [file] [md\|json]` | Writes the chat to a file in the current folder | T P S |
| `/copy [<n> \| code]` | Copies the last answer, an earlier one, or the last code block | T P |
| `/undo` | [Takes back](go-back.md) the last turn and its edits | T P |
| `/redo` | Brings back what you took back | T P |
| `/retry [--yes]` | Replaces the last answer. `--yes` skips the question when files have to go back. | T P |
| `/rewind [<n>] [--chat \| --files]` | Goes back to before message `n`: all, only the chat, or only the files | T P |
| `/btw <question>` | Asks something that the agent does not see | T P |
| `/attach <path or address>` | [Attaches](attach.md) something to the next message. `drop <n>` and `clear` take it off. | T P |
| `/status` | Shows the chat, the model, the mode and the servers | T P S |
| `/help [name\|group]` | Lists the commands | T P S |
| `/exit`, `/quit` | Quits. In the page, close the tab. | T P |

`/rewind` also takes `--is <id>`, `--force <hash>` and `--json`. The program uses them to make sure that the message and the files are the ones you saw.

## The turn that is running

| Command | What it does | |
|---|---|---|
| `/steer <text>` | [Stops the current step](steer-and-queue.md) and follows this now | T P |
| `/queue` | Lists the messages that wait | T P |
| `/stop` | Stops the turn, as Esc does | T P |
| `/task [@agent] <what to find>` | Gives a task to a [subagent](subagents.md) | T P S |
| `/tasks` | Lists subagents and background commands | T P S |
| `/tasks stop <n>` | Stops a command | T P |
| `/terminal` | Opens a [terminal](terminals.md) under the chat | P |

## Model and mode

| Command | What it does | |
|---|---|---|
| `/model [id]`, `/models` | [Chooses the model](models.md) | T P |
| `/effort [off\|low\|medium\|high\|xhigh\|max]` | How much the model thinks | T P |
| `/thinking` | Shows or hides the model's thinking | T P |
| `/agent [name]` | Changes to another [agent of yours](subagents.md#your-own-agent) | T P |
| `/mode [manual\|accept-edits\|plan\|auto]` | Shows or changes the [mode](permission-modes.md) | T P |
| `/plan [task]` | Changes to plan mode, and plans the task | T P |
| `/permissions [revoke <n>\|all]` | Shows the rules, and takes back an "always" | T P S |

## Context and tokens

| Command | What it does | |
|---|---|---|
| `/context` | Shows how full the context is, and with what | T P S |
| `/compact [focus]` | Replaces the older part of the chat with a summary that keeps `focus` | T P |
| `/usage`, `/cost` | Shows the tokens used | T P S |

## The work

| Command | What it does | |
|---|---|---|
| `/diff [staged\|all\|session] [--stat]` | Shows changes: not staged, staged, both, or the agent's | T P S |
| `/review [base\|A..B\|A...B]` | [Reviews](check-the-work.md#ask-for-a-review) your changes | T P S |
| `/security-review [base\|A..B\|A...B]` | Looks for vulnerabilities in them | T P S |
| `/trace` | Shows the evidence of the last turn | T P S |

## Memory

| Command | What it does | |
|---|---|---|
| `/init [focus]` | Writes or updates [AGENTS.md](memory.md) | T P S |
| `/learn`, `/refine` | Proposes lessons from this chat | T P S |
| `/memory [pending]` | Shows the instruction files, or what waits for your yes | T P S |
| `/memory approve <n>`, `/memory reject <n>` | Saves or drops one | T P S |

## The knowledge map

`/knowledge` alone opens [the map](knowledge-map.md). All of these work in T, P and S, except `/knowledge forget`, which needs a person.

| Command | What it does |
|---|---|
| `/knowledge open <name>` | A thing and what it connects to |
| `/knowledge more <name> <relation>` | The rest of a long group |
| `/knowledge show <name>` | The lines it is made of |
| `/knowledge find [--all] <text>` | Finds things in this project, or in all |
| `/knowledge path <a> -> <b>` | How two things connect |
| `/knowledge recent <name>` | What past chats did about it |
| `/knowledge made <name>` | Which chats made it |
| `/knowledge chats [--json]` | The chats, with what each one produced |
| `/knowledge me` | Your projects on this computer |
| `/knowledge status` | Counts, size and last build |
| `/knowledge reject <id>` | Removes a name that a model added |
| `/knowledge rebuild [--all]` | Builds the map again. `--all` drops the model's names too. |
| `/knowledge purge` | Deletes now what is no longer true. It otherwise goes after 90 days. |
| `/knowledge forget <chat> [--notes] [--yes]` | Deletes a chat everywhere on this computer. `--notes` deletes its notes too. |

### Notes

`/note` works in T and P.

| Command | What it does |
|---|---|
| `/note` | Lists your notes and what the model suggests |
| `/note <text>` | Keeps a note on the last turn |
| `/note turn <n> <text>` | Keeps it on another turn |
| `/note show <id>` | Shows one |
| `/note keep <key>` | Shows a suggestion, and the command that keeps it |
| `/note drop <id>` | Deletes one |

## Team

They need [a team](team-start.md) and work in T, P and S. In S, `/team start`, `/team join`, `/team people`, `/team share` and `/card new` are refused, because only a person may use them.

| Command | What it does |
|---|---|
| `/team [status]` | Your role, what waits, the directives |
| `/team start <address> --plan`, `/team join <address> --plan` | Shows the steps to start or join. The answer gives the command with `--confirm <hash>` that does it. |
| `/team people --forge` | Who can push to this repository |
| `/team sync` | Gets and sends what is new |
| `/team publish [<chat id>] [--view]` | Publishes a work record, or only shows it |
| `/team outbox [drop <id>\|all]` | What has not been sent, or drops it |
| `/team withdraw <packet>` | Takes back a record or a piece |
| `/team share note <id>` | Shares a note |
| `/team share turn <n> [--from <a> --to <b>]` | Shares a passage of a turn |
| `/team show <id>` | Shows a directive |
| `/team mute <id>`, `/team unmute <id>` | Hides a directive for you, or shows it again |
| `/team allow <id>` | Accepts a directive that was held back |
| `/team distrust <account>`, `/team trust <account>` | Ignores what an account signed, or stops ignoring it |
| `/team triage [--evaluate]` | The chats with a possible card. `--evaluate` says how often the guesses were right. |
| `/team triage confirm <repo> <branch\|-> <card>` | Links them to a card |
| `/team triage none <repo> <branch\|->` | Says that they have none |

### Cards and the board

| Command | What it does |
|---|---|
| `/kanban [repo \| --all] [--json]` | The board of this repository, of another one, or of all |
| `/card` | The card of this chat |
| `/card <n>` | Links this chat to card `n` |
| `/card unlink [<n>]` | Takes the link back |
| `/card pin <n> <lane>` | Holds it in `backlog`, `next`, `doing`, `review` or `done` |
| `/card unpin <n>` | Lets it move again |
| `/card comment <n> <text>` | Writes a comment on the issue |
| `/card close <n> [text]` | Closes the issue |
| `/card new [--from <note>] <title>` | Makes a card that only the team sees |
| `/card new --forge <title>` | Opens an issue in this project's repository |

### Directives and words

| Command | What it does |
|---|---|
| `/directive new [--team] [--important] <title> \| <body>` | Writes a directive for this repository, or for the whole team |
| `/ontology [--json]` | Lists the team's words |
| `/ontology propose <label> [-- <definition>]` | Proposes one |
| `/ontology new <label> [-- <definition>]` | Adds one |
| `/ontology approve <topic\|proposal id>` | Turns a topic or a proposal into a word of the team |
| `/ontology accept <id>`, `/ontology reject <id>` | Answers a proposal |
| `/ontology rename <slug> <label>` | Renames one |
| `/ontology merge <a> into <b>` | Joins two |
| `/ontology unalias <slug> <other name>` | Takes another name off |
| `/ontology retire <slug>`, `/ontology restore <slug>` | Stops using one, or uses it again |
| `/ontology lock <slug>`, `/ontology unlock <slug>` | Marks one as settled, or not |

Only a lead can do more than propose.

## What you added

| Command | What it does | |
|---|---|---|
| `/mcp` | Lists the [MCP servers](mcp.md) | T P S |
| `/mcp reconnect <server>` | Starts one again | T P S |
| `/mcp enable <server>`, `/mcp disable <server>` | Turns one on or off in this project | T P S |
| `/mcp login <server>` | Signs in to one | T P S |
| `/mcp resources <server> [filter]` | Lists what can be attached from it | T P S |
| `/skills [list]` | Lists the [skills](skills.md) | T P S |
| `/skills info <name>` | Shows one | T P S |
| `/skills reload` | Finds the ones you added since the chat started | T P S |
| `/skill <name> [text]` | Uses one | T P S |
| `/snippet` | Lists your [snippets](commands-and-snippets.md) | T P S |
| `/snippet show <name>` | Shows one | T P S |
| `/snippet save <name> [--replace] [--description <line>] <text>` | Saves one | T P |
| `/snippet delete <name>` | Deletes one | T P |
| `/agents` | Lists the agents | T P S |
| `/hooks` | Lists the [hooks](hooks-and-plugins.md) | T P S |
| `/plugins` | Lists the plugins | T P S |
| `/tools` | Lists the tools the model can use | T P S |
| `/trust` | Opens what [waits for your approval](project-code.md) | T P |

`/snippet`, `/kanban`, `/team` and `/ontology` print JSON with `--json`.

## The web

| Command | What it does | |
|---|---|---|
| `/web` | Shows how [the web](web.md) is set | T P S |
| `/web search <query>`, `/search-web <query>` | Searches | T P S |
| `/web fetch <url> [query]` | Reads a page, or what it says about `query` | T P S |
| `/web on`, `/web off` | Turns the web on or off for this chat | T P S |
| `/web sources` | The sites it can search, and their state | T P S |
| `/web log [n]` | The last requests | T P S |
| `/web index [clear]` | The pages it kept, or deletes them | T P S |
| `/web crawl <minutes>` | Reads linked pages in the background | T P S |

## The program

| Command | What it does | |
|---|---|---|
| `/config` | Shows the settings in effect and the files they came from | T P S |
| `/config set <key> <json>` | Changes [one setting](settings.md#from-the-terminal) | T P |
| `/doctor`, `/debug` | Checks the setup of this chat | T P S |
| `/pwd` | Shows the project and the current folder | T P S |
| `/version` | Shows the version | T P S |
