# Settings file reference

They go in `~/.config/hae/hae.jsonc`. A name with dots is one object inside another: `web.log` is

```jsonc
{ "web": { "log": false } }
```

A **†** means that a change applies the next time Haecceity starts. The others apply to the next chat.

**Project** says whether [a project](settings.md#settings-of-a-project) can set it in its own file:

- **yes**
- **stricter**: only to make it stricter
- **approval**: only after [you approve it](project-code.md)
- **no**

A time that ends in `_ms` is in milliseconds. A dash means that there is no value until you set one. This list is checked against the program.

## Models

`<model>` is written as you choose it, such as `openai/gpt-5.6`. Without a value, Haecceity uses what it knows about the model.

| Setting | Built-in value | What it does | Project |
|---|---|---|---|
| `version` | `1` | The format of the file. Leave it out. | yes |
| `model` | `"nvidia/nemotron-3-ultra-550b-a55b"` | The model of new chats | yes |
| `fallback_models` | `[]` | Up to 8 models to try when that one is not available | yes |
| `ui.favorite_models` | `[]` | The models you marked with a star | no |
| `default_agent` | `"build"` | The agent that new chats start with | no |
| `models.<model>.context_window` | — | How many tokens it can read at once | yes |
| `models.<model>.max_output_tokens` | — | The most tokens of one answer, thinking included | yes |
| `models.<model>.temperature` | — | 0 to 2. Higher is more varied. | yes |
| `models.<model>.top_p` | — | 0 to 1. Another way to limit variety. | yes |
| `models.<model>.top_k` | — | Chooses among the `k` most likely words | yes |
| `models.<model>.enable_thinking` | — | Whether it thinks before it answers | yes |
| `models.<model>.reasoning_budget` | — | The most tokens for thinking, on models that accept it | yes |
| `models.<model>.reasoning` | — | How it is told to think: `none`, `nemotron`, `toggle`, `effort`, `openrouter` or `anthropic` | yes |
| `models.<model>.think_tags` | — | It writes its thinking between `<think>` marks in the answer | yes |
| `models.<model>.preserve_reasoning_in_history` | — | Sends its earlier thinking back to it | yes |
| `models.<model>.parallel_tool_calls` | — | Lets it call several tools at once | yes |
| `models.<model>.images` | — | Whether it reads pictures | yes |
| `models.<model>.prompt_addendum` | — | Text added to the instructions for this model only | yes |
| `models.<model>.options` | — | Fields added to each request as they are | no |

## Providers

`provider` is NVIDIA. Its waits and tries are also the ones of the others, unless they have their own. [Choose a model](models.md) has examples.

| Setting | Built-in value | What it does | Project |
|---|---|---|---|
| `provider.base_url` † | `"https://integrate.api.nvidia.com/v1"` | The address | no |
| `provider.dialect` † | `"openai_chat"` | How it talks: `openai_chat` or `anthropic_messages` | no |
| `provider.api_key` | — | The key, as `"{env:NAME}"`. Better to [save it](keys.md). | no |
| `provider.api_key_env` | `["NVIDIA_API_KEY"]` | The variables where the key is looked for | no |
| `provider.env_file` | — | A `.env` file where those variables are looked for too | no |
| `provider.headers` † | `{}` | Headers added to each request | no |
| `provider.connect_timeout_ms` † | `10000` | The wait to connect | no |
| `provider.first_byte_timeout_ms` † | `300000` | The wait for the answer to begin | no |
| `provider.stream_idle_timeout_ms` † | `120000` | The longest pause inside an answer | no |
| `provider.max_retries` | `5` | How many times a failed request is sent again | no |
| `provider.requests_per_minute` † | `30` | The most requests a minute. `0` is no limit. | no |
| `provider.settings` † | `{}` | Settings that only some ways of talking use | no |
| `providers.<provider>.base_url` † | — | The address of another provider, or of one you add | no |
| `providers.<provider>.dialect` † | — | As for `provider` | no |
| `providers.<provider>.api_key` | — | As for `provider` | no |
| `providers.<provider>.api_key_env` | — | As for `provider`. `[]` means that it needs no key. Without it, a provider of your own uses the key saved for it, if there is one. | no |
| `providers.<provider>.headers` † | — | As for `provider` | no |
| `providers.<provider>.connect_timeout_ms` † | — | As for `provider` | no |
| `providers.<provider>.first_byte_timeout_ms` † | — | As for `provider` | no |
| `providers.<provider>.stream_idle_timeout_ms` † | — | As for `provider` | no |
| `providers.<provider>.requests_per_minute` † | — | As for `provider`. No limit if you do not set it. | no |
| `providers.<provider>.settings` † | — | As for `provider` | no |

## Permissions and safety

| Setting | Built-in value | What it does | Project |
|---|---|---|---|
| `tui.permission_mode` | `"manual"` | The [mode](permission-modes.md) of new chats: `manual`, `accept-edits`, `plan` or `auto` | no |
| `permission` | — | Your [rules](permission-rules.md) | stricter |
| `isolation.children` † | `"on"` | `"off"` turns the [isolation](isolation.md) off | no |
| `isolation.outside` † | `[]` | Programs that run outside it, such as `"mcp:github"` | no |
| `terminal.enabled` | `true` | [Terminals](terminals.md) in the page | no |
| `folders.browse` | `true` | The folder chooser of the page in a browser: it shows the names of your folders and opens one as a project | no |
| `update.check` | `true` | Asks GitHub once a day whether [a new version](updating.md) is out | no |
| `extensions.project` | `true` | `false` ignores all commands, agents, skills, hooks and plugins of projects | no |

## Checks

[Check what a turn did](check-the-work.md) explains them.

| Setting | Built-in value | What it does | Project |
|---|---|---|---|
| `verify.command` | — | The command that must pass when a turn ends | approval |
| `verify.timeout_ms` | `300000` | How long it may take | yes |
| `verify.protected` | `[]` | Files that a turn should not change | stricter |
| `verify.deliverables` | `[]` | Files that must exist when a turn ends | stricter |
| `verify.ignore` | `[]` | Folders whose changes do not count | no |
| `verify.remind` | `false` | Reminds the model to check, once a turn | no |
| `verify.strict` | `false` | `hae run` also fails when nothing was checked | no |
| `verify.report` | `true` | Says the outcome of each turn | no |
| `verify.trace` | `true` | Keeps the evidence of each chat | no |

## Agents and commands

You can also write [an agent](subagents.md#your-own-agent) or [a command](commands-and-snippets.md) as a file.

| Setting | Built-in value | What it does | Project |
|---|---|---|---|
| `agent.<name>.description` | — | What it is for | yes |
| `agent.<name>.mode` | `"all"` | `primary`, `subagent` or `all` | yes |
| `agent.<name>.model` | — | Its model. Otherwise that of the chat. | yes |
| `agent.<name>.prompt` | — | Its instructions | yes |
| `agent.<name>.permission` | — | Its rules | stricter |
| `agent.<name>.steps` | — | The most steps in one turn | yes |
| `agent.<name>.temperature` | — | As for a model | yes |
| `agent.<name>.top_p` | — | As for a model | yes |
| `agent.<name>.enable_thinking` | — | As for a model | yes |
| `agent.<name>.parallel_tool_calls` | — | As for a model | yes |
| `agent.<name>.instructions` | `true` | `false` leaves out `AGENTS.md` and the like | yes |
| `agent.<name>.hidden` | `false` | Leaves it out of the lists | yes |
| `agent.<name>.disable` | `false` | Turns it off | yes |
| `command.<name>.template` | — | The text of the command | approval |
| `command.<name>.description` | — | What the list says about it | approval |
| `command.<name>.agent` | — | The agent that runs it | approval |
| `command.<name>.model` | — | The model that runs it | approval |

## Subagents

A value outside its limits is changed to the nearest one, with a warning.

| Setting | Built-in value | What it does | Project |
|---|---|---|---|
| `subagents.explore` | `"auto"` | When the model is offered `explore`: `on`, `off`, or `auto`, which leaves it out on NVIDIA's Nemotron models | no |
| `subagents.parallel` | `3` | How many that only read run at once, up to 8 | no |
| `subagents.parallel_by_provider` | — | The same for each provider. It is 1 for `nvidia`, `ollama`, `lmstudio`, `llamacpp` and `vllm`. | no |
| `subagents.batch` | `false` | Lets the model ask for several in one call | no |
| `subagents.per_turn` | `8` | The most in one turn, up to 32 | no |
| `subagents.tokens_per_turn` | `200000` | The most tokens of all of them in one turn. `0` is no limit. | no |
| `subagents.seconds` | `600` | The most time of one. `0` is no limit. | no |
| `subagents.result_bytes` | `8192` | How long a report can be | no |

## MCP servers

[Connect MCP servers](mcp.md) shows how to add one without the file.

| Setting | Built-in value | What it does | Project |
|---|---|---|---|
| `mcp.<name>.type` | — | `local` for a program, `remote` for an address | approval |
| `mcp.<name>.command` | — | The program and its arguments, as a list | approval |
| `mcp.<name>.cwd` | — | The folder it starts in | approval |
| `mcp.<name>.environment` | `{}` | Its variables | approval |
| `mcp.<name>.url` | — | The address | approval |
| `mcp.<name>.headers` | `{}` | Headers of each request | approval |
| `mcp.<name>.enabled` | `true` | `false` turns it off | approval |
| `mcp.<name>.startup_timeout_ms` | `15000` | The wait for it to start | approval |
| `mcp.<name>.tool_timeout_ms` | `120000` | The wait for one call | approval |
| `mcp.<name>.timeout_ms` | — | Old name for both waits | approval |
| `mcp.<name>.max_output_chars` | — | The longest result | approval |
| `mcp.<name>.required` | `false` | The turn stops if it does not start | approval |
| `mcp.<name>.include` | `[]` | Only these tools, with `*` as a wildcard | approval |
| `mcp.<name>.exclude` | `[]` | Not these tools | approval |
| `mcp.<name>.prompts` | `true` | Offers its prompts as commands | stricter |
| `mcp.<name>.resources` | `true` | Offers what can be attached from it | stricter |
| `mcp.<name>.oauth.client_id` | — | The app you registered at the server | approval |
| `mcp.<name>.oauth.client_metadata_url` | — | The address of the description of your app | approval |
| `mcp.<name>.oauth.callback_port` | — | The port the browser comes back to | approval |
| `mcp.<name>.oauth.scope` | — | The permissions to ask for | approval |
| `mcp_catalog.enabled` | `true` | Lets the page search the public list of servers | no |
| `mcp_catalog.url` | — | Another list | no |

## Hooks, skills and plugins

| Setting | Built-in value | What it does | Project |
|---|---|---|---|
| `hooks.<name>.event` | — | `session_start`, `pre_tool`, `post_tool` or `turn_end`. [Required](hooks-and-plugins.md). | approval |
| `hooks.<name>.command` | — | What it runs. Required. | approval |
| `hooks.<name>.tools` | — | Only for these tools. Otherwise for all. | approval |
| `hooks.<name>.timeout_ms` | `60000` | How long it may take | approval |
| `hooks.<name>.enabled` | `true` | `false` turns it off | approval |
| `skills.paths` | `[]` | More folders with [skills](skills.md) | yes |
| `plugins.paths` | `[]` | More folders that are plugins | yes |
| `plugins.disabled` | `[]` | Plugins that are not loaded | yes |

## Code helpers

| Setting | Built-in value | What it does | Project |
|---|---|---|---|
| `lsp.enabled` | `false` | [Checks the code](hooks-and-plugins.md#errors-from-your-compiler) after each edit | stricter |
| `lsp.wait_ms` | `5000` | The longest wait after an edit | yes |
| `lsp.servers.<name>.enabled` | `true` | `false` turns one off | approval |
| `lsp.servers.<name>.command` | — | The program, for a server you add | approval |
| `lsp.servers.<name>.extensions` | — | The kinds of file it reads, such as `["zig"]` | approval |
| `lsp.servers.<name>.env` | `{}` | Its variables | approval |
| `lsp.servers.<name>.initialization` | — | What it is sent when it starts | approval |

## Web

[Search the web](web.md) explains it.

| Setting | Built-in value | What it does | Project |
|---|---|---|---|
| `web.enabled` † | `true` | The web | stricter |
| `web.allow_domains` † | `[]` | Only these sites. Empty is any. | no |
| `web.deny_domains` † | `[]` | Never these sites | stricter |
| `web.sources.<site>.enabled` † | `true` | Whether it searches there. `/web sources` has the names. | stricter |
| `web.sources.<site>.key_env` | — | The variable with a key for that site | no |
| `web.limits.searches_per_turn` † | `8` | Searches in one turn | stricter |
| `web.limits.searches_per_session` † | `200` | Searches in one chat | stricter |
| `web.limits.fetches_per_turn` † | `30` | Pages read in one turn | stricter |
| `web.fetch.timeout_s` † | `30` | The wait for a page, in seconds | stricter |
| `web.cache.max_mb` † | `500` | The space for recent answers | no |
| `web.index.record` † | `true` | Keeps the pages it read | stricter |
| `web.index.max_gb` † | `2` | The space for them | no |
| `web.crawl.background` † | `false` | Reads linked pages by itself | no |
| `web.crawl.pages_per_day` † | `2000` | The most pages a day | no |
| `web.crawl.pages_per_host_per_day` † | `200` | The most from one site | no |
| `web.server.url` † | — | A search server of your own. It receives every question. | no |
| `web.server.key_env` | — | The variable with its key | no |
| `web.log` † | `true` | Keeps a list of the requests | no |
| `web.lang` † | — | The language of Wikipedia, such as `es`. Otherwise that of your system. | no |

## Context and memory

| Setting | Built-in value | What it does | Project |
|---|---|---|---|
| `instructions` | `[]` | More files to send with every message | yes |
| `compaction.auto` | `true` | Summarizes the older part of a chat when the context is nearly full | yes |
| `compaction.prune` | `false` | Drops old results of tools | yes |
| `compaction.reserved_tokens` | — | The space that is kept free | yes |
| `tool_output.max_lines` | `2000` | The lines of a result that the model gets | yes |
| `tool_output.max_bytes` | `51200` | The bytes | yes |
| `learn.ledger` | `true` | Counts what went wrong, on this computer | yes |

## Knowledge map

[The knowledge map](knowledge-map.md) explains it. A project may only leave more out.

| Setting | Built-in value | What it does | Project |
|---|---|---|---|
| `knowledge.enabled` | `true` | The map | no |
| `knowledge.map_tokens` | `600` | The summary at the start of a chat. `0` also takes the tool away. | no |
| `knowledge.retrieve_tokens` | `400` | What is added to your message about the things it names. `0` turns it off. | no |
| `knowledge.hint` | `true` | Points the model to the map when it searches for a name | no |
| `knowledge.tool_max_chars` | `6000` | The longest answer of the map | no |
| `knowledge.languages` | — | The languages it reads. All of them if you do not set it. | stricter |
| `knowledge.exclude` | `[]` | Folders to leave out, such as `"fixtures/**"` | stricter |
| `knowledge.git` | `true` | Reads the last 500 commits | stricter |
| `knowledge.max_files` | `20000` | The most files | no |
| `knowledge.max_file_bytes` | `1048576` | The largest file it reads | no |
| `knowledge.max_nodes` | `200000` | The most things on the map | no |
| `knowledge.model.mode` | `"turn_end"` | `off` stops [the names a model adds](knowledge-map.md#the-names-a-model-adds) | no |
| `knowledge.model.model` | — | The model that adds them. Otherwise that of the chat. | no |
| `knowledge.model.max_tokens_per_turn` | `4000` | What it may spend in one turn | no |
| `knowledge.model.max_tokens_per_session` | `60000` | What it may spend in one chat | no |
| `knowledge.chats.enabled` | `true` | Past chats on the map | no |
| `knowledge.chats.turn_chars` | `1200` | How much of a turn is kept there | no |
| `knowledge.chats.long_chats` | `200` | How many recent chats keep that much | no |
| `knowledge.chats.retrieve` | `true` | Says which chat last changed a file | no |
| `knowledge.chats.retain_days` | `0` | Empties the text of older chats there. `0` never does. | no |

## Team

[Work in a team](team-work.md) explains it.

| Setting | Built-in value | What it does | Project |
|---|---|---|---|
| `team.repository` | — | The address of the team's repository | no |
| `team.publish` | `"ask"` | At the end of a chat: `ask`, `auto` or `off` | no |
| `team.level` | `"work"` | `notes` also publishes the texts of the model's notes | no |
| `team.chats.share` | `"off"` | What you may share of a chat: `off`, `notes` or `excerpts` | no |
| `team.redact` | — | Files that are never named. By default `.env` files and those that look like secrets or keys. | no |
| `team.redact_labels` | `[]` | Words that are taken out of titles and labels | no |
| `team.sync_minutes` | `10` | Minutes between two syncs | no |
| `team.idle_minutes` | `30` | Minutes without a message that end a chat | no |
| `team.directives_tokens` | `400` | The space for directives in the instructions | no |
| `team.directives_unattended` | `false` | Uses them in `hae run` too | no |
| `team.stalled_days` | `7` | Days without news that mark a card as stalled | no |
| `team.detail_days` | `90` | Days that files and functions of a record stay on your computer | no |
| `team.max_clone_mib` | `512` | The largest team repository it downloads | no |
| `team.max_packets_per_day` | `100` | The most records it accepts from one person in a day | no |
| `team.board_write` | `false` | Has no effect in this version | no |
| `forge.<host>.kind` | — | `gitea` for a Gitea, `github` for a GitHub Enterprise | no |
| `forge.<host>.client_id` | — | The [app](team-gitea.md) registered there for Haecceity | no |
| `forge.<host>.token_env` | — | The variable with a token of yours | no |
| `forge.<host>.allow_private` | `false` | It is on your own network | no |
| `forge.<host>.ca_file` | — | The certificate of your own authority | no |
| `forge.<host>.tenant` | — | Has no effect in this version | no |

## tui

The look of [the terminal](terminal-ui.md).

| Setting | Built-in value | What it does | Project |
|---|---|---|---|
| `tui.theme` † | `"auto"` | `dark`, `light` or `auto` | yes |
| `tui.ascii` † | — | Plain characters. By default only where the system needs them. | yes |
| `tui.motion` † | `"full"` | `reduced` for less movement | yes |
| `tui.screen_reader` † | `false` | Output for a [screen reader](terminal-ui.md#with-a-screen-reader) | yes |
| `tui.show_thinking` † | `true` | Shows the model's thinking | yes |
| `tui.keybinds` † | `{}` | Your own [keys](terminal-ui.md#keys) | no |
| `tui.mouse` † | `true` | The mouse wheel scrolls the chat | yes |
