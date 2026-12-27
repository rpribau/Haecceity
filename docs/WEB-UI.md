# The web UI (alpha)

`hae serve` serves a chat page for the project you start it in, built into the `hae` binary: nothing else
to install. It runs the same engine as the TUI, with the same permission rules, trust rules and sessions. This guide
is for using it. Labels, keys and messages below are the ones the page and the binary print; where the page has a
button, its name is in **bold**.

Status: **alpha**. It is tested in Chrome on macOS (the automated suite of `ui/e2e/real-*.spec.ts` and the mock suite);
Firefox, Safari and other systems have not been checked by a person yet (`docs/UI-MANUAL-TEST.md`).

## Start

In the project folder, with your provider's key in the environment as for the TUI (README "API key", docs/PROVIDERS.md),
or with none: then `hae serve` prints `No key for <provider>: the page opens on the set-up.` before its banner and the
page opens on **The set-up** (below). `hae serve --stdio`, `hae run` and `hae acp` still stop without a key.

```sh
hae serve --open        # serve on 127.0.0.1 and open the pairing link in your default browser
hae serve               # the same; open the printed link yourself
```

It prints (to stderr):

```
Haecceity 0.3.0 · web UI (alpha) · project my-project
Serving on http://127.0.0.1:65201 (this machine only)
Open this link once to pair your browser (valid 5 minutes):
  http://127.0.0.1:65201/#pair=…
Press p then Enter for a new link. Ctrl+C stops the server and saves every session.
```

Options (`hae serve --help`):

| Flag | What it does |
|---|---|
| `--port <PORT>` | Port on 127.0.0.1 (0: a free one) [default: 0] |
| `--open` | Open the pairing link in the default browser |
| `--stdio` | Speak the wire on stdin/stdout: no web UI, no pairing (see "Scripts and editors") |
| `--yolo` | Allow yolo mode, with the TUI's refusals (root, a git repository) |
| `--max-sessions <MAX_SESSIONS>` | Live sessions at most [default: 4] (1-16) |
| `--model <MODEL>`, `--agent <AGENT>` | As for the TUI |

**Stop** with Ctrl+C: it prints `Stopping: closing every session…`, saves every session and exits 0. Open pages show
the reconnecting banner until you start it again.

**On another machine**: the server listens on 127.0.0.1 only. Start it with a fixed port there
(`hae serve --port 53817`), forward the port from your machine (`ssh -L 53817:127.0.0.1:53817 host`), then open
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

- **Sidebar** (**Chats and places**): the project, **New chat**, **Go to anything** (⌘K, Ctrl+K elsewhere),
  **Knowledge**, **Review** (only while something waits, with its count), the project's chats under Today, Yesterday
  and Earlier, each with its state ("A turn is running", "Waits for you", "The turn failed"), and **Settings** at the
  foot. Until the first chat: "Saved chats of this project appear here." At 860 px or narrower the sidebar is a sheet
  from the header's menu button; Esc or a tap outside closes it, and choosing anything in it closes it.
- **The chat** (the transcript): each turn reads **Request → Work → Outcome**. Your request is the turn's heading; the
  work is a quiet indented log, one line per call ("Read", "Edited", "Ran", …; a run of reads or searches folds into
  one line that opens; a failed or refused call keeps its own line); the last edit's diff is open; answers are
  markdown (tables, code with its language and **Copy**), reasoning folds under "Thinking". Every turn that changed
  something ends with its **outcome** (below). Model and project text is always shown as text: raw HTML is not
  rendered, images are not fetched, `javascript:` links are not opened, invisible and bidirectional characters are
  shown escaped (`\u{202e}`). **Jump to latest** appears when you scrolled up.
- **The empty chat**: the project's name, "Haecceity knows N things in this project: F files and S past sessions." (the
  link opens the map; absent when the map is off or empty) and **Waiting for you** with Review's count when project
  code waits.
- **Composer**: "Tell Haecceity what to do". Below it **Mode: …**, **Agent: …** (hidden on narrow windows), the context
  used by the last call, **Model and thinking: …**, and **Send** or **Stop**. Under it, where they act, the keys:
  ↵ send · ⇧↵ new line · / commands · ⇧⇥ next mode · Esc stop (hidden at 860 px or narrower).
- **Status** (above the composer, only when there is something to say): "Retrying in N s (attempt N): …",
  "Compacting…", **Queued prompts**.

There is no rail and no status bar: each fact lives once (mode and model in the composer, the connection only when it
is broken).

Keys: Enter send · Shift+Enter new line · `/` commands (↑ ↓ to choose, Tab to complete, Enter to run, Esc to close) ·
Shift+Tab next mode (when the editor is empty) · Esc stop the running turn (when no menu is open) · ⌘K go to anything ·
F6 / Shift+F6 next / previous region (the sidebar, the transcript, an open ask or card question, the status, the
composer). A message over 4 MiB (the limit of one `hae serve` message) is not sent: an error says so and the
text stays in the composer.

### Go to anything (⌘K)

One box finds a chat (the server searches every chat's words), a thing in the map, a Settings section or row (by its
name or its config key), and the page's actions (**New chat**, **Open the knowledge map**, **Review what waits to
run**, **Settings**, the theme choices, **Third-party licences**) and the commands by what they do, `/name` on the
right. ↑ ↓ move, Enter opens, Esc closes. The highlighted row stays the one you saw while later results arrive. A
project's own command is never offered here (type it in the composer). A command that takes arguments is put in the
composer to finish.

### New chat

**New chat** (the sidebar, the palette, or `/new` in the composer) starts a chat with the config as it is now: a
setting you saved in Settings applies to it. The chat you leave stays in the list and keeps the settings it started
with.

### Prompts, queue and Stop

Enter sends. While a turn runs, a new prompt waits under **Queued prompts** ("They run in order, each when the turn
before it ends.") and runs next; a queued prompt cannot be withdrawn. **Stop** (or Esc) interrupts the running turn: it
ends "interrupted".

### Slash commands

`/` opens the list of every command and ready skill; project-defined ones are marked `project` and need a second
Enter. Engine commands (`/status`, `/doctor`, `/usage`, `/context`, `/tools`, `/version`, `/export`, …) answer inline
as in the TUI; `/config` and `/doctor` never show a key. The page's own commands:

| Command | In the page |
|---|---|
| `/model [id]` | Without an id opens the model picker; with one switches the model |
| `/thinking` | Opens the model picker |
| `/agent [name]` | Without a name opens the agent picker |
| `/compact [focus]` | Compacts now (with a focus: keeps what it names) |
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

The star (★) adds a model to your favourites or takes it out: it saves `ui.favorite_models` in your own config with
`/config set` (a person's click or key only, as every Settings control), so the TUI, other tabs and Settings › Models ›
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
  chat** (only when the ask offers one), and the primary, named by what it does: **Run once**, **Edit once**, **Write
  once**, **Apply once**, **Fetch once**, **Search once**, **Start once** (else **Allow once**). A refusal without a
  reason ends the turn; with one the model reads it and continues.
- **Plan ready: N steps**: the steps numbered with the files each names, **Then:** how it runs after (Ask each time,
  Accept edits, Auto; YOLO only with `--yolo`; arrow keys move), **Keep planning…** (what should change) and **Approve
  and start**.
- **A question** (the model's `ask_user`): the options as rows with their number (1-9 answer while the ask has the
  focus, never from its field), **Or answer in your own words** with **Send**, and **Skip, end the turn**.

A failed turn ends with what happened, that nothing changed, and the actions (**Retry the turn**, **Choose another
model**). A model without a key says **No key for <provider>**, **Set it up here** (the set-up, below), the variable to
set as a command with **Copy the command**, and a model that has a key; the block itself has no field for the key.

## The set-up

The page opens on it by itself when the main model's provider has no key (`initialize` says `setup_needed`), and from
**Settings › Providers and keys › Set up a model** at any time. A person whose environment works never sees it. It is
the terminal's five steps (`hae setup`, docs/design/V0.3.1.md §5.1):

1. **Choose how to talk to a model.** NVIDIA, OpenAI, Anthropic, OpenRouter, **A local server**, and **Claude plan,
   through the Claude Code CLI · experimental** (last, never the first choice), then the providers of your own config
   that need a key. Each row says its state before anything is asked (`Key in NVIDIA_API_KEY (your environment)`,
   `Key saved 21 Dec`, `Key in your config`, `Needs a key`, `claude found` / `claude not found`); what is usable now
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
   counted); any id typed is offered as itself. **Use for new chats** saves `model` with `/config set` (a click or a key
   of yours; an id the picker does not know is refused there, and the page shows the line to put in your config).
5. **Ready**: `New chats use <model>, saved in <config>`, and **Start the first chat**. No restart: the key is used by
   the next request.

Esc goes one step back (on the first step it leaves). The key lives only in that field while its three steps are
open: it is cleared when a key is saved, when you leave the step, and when the tab was hidden for more than a minute.
It is never in the page's storage, a URL, a toast or the console, and nothing the server sends carries it.

Afterwards **Settings › Providers and keys** shows each key's source in words: `In OPENAI_API_KEY (your environment).
A restart of hae serve picks up a changed variable.`, or `Saved 21 Dec · in ~/.local/share/hae/model-keys/keys.json`
with **Replace** (the set-up at that key) and **Remove** (it asks once). No character of a key is ever shown, because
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

**Settings** (the sidebar, the palette, or bare `/config`) has fifteen sections in five groups and an **Overview**:
**Needs you** (a model in use without its key, a server that needs a sign-in, config warnings, what waits in Review)
and **At a glance** (the model and mode for new chats, who receives your turns, connections, skills, the map).
**Find a setting** (and the palette, ⌘K) finds a row by its name, its meaning or its config key and lands on it.

Every row says what it does, shows its value in words, its config key, where the value comes from (**Default**, **Your
config**, **Project**, **Environment**, … with the file in its tooltip), and how to change it: the exact JSON for your
file or the command, with **Copy**. A key is shown as **Set** or **Not set** with its variable name, never its value.

**What Settings can write.** The eleven keys of the table in "In the terminal only" have a control (a switch, a
choice, a list): a click or a key of yours saves it to your config with `/config set`; the row says what changed and
offers **Undo**; a script's click saves nothing. A saved value applies to new chats. The rows show what your config
files say now (what a new chat starts with); where the open chat started with another value the row adds "This chat
still uses <value>", also after a reload. **New chat** starts with the saved value. In **Connections**, each server's
switch uses or stops it in this project (`/mcp enable|disable`, never your config). One more write, from the
MCP registry only: **one remote MCP server at a time** into your `<config_dir>/mcp.json` (and removing a server added
that way); see "In the terminal only".

**Connections › Add a server** (0.3.1). The row right under the list of servers opens the catalog in place of the
section (the section list stays; "‹ Connections" goes back). Nothing is asked until you submit a search (three to 64
characters; the line under the box names the registry your words go to). Each result reads who published it first
(the GitHub account or the domain the registry checked, a letter tile instead of any icon), then the registry name,
the version and its age, then the publisher's title and description behind a rule, then the host; the ones that
cannot be added from here follow under "Not addable from here" with the reason, and those that need a program on
this machine are only counted. Opening one shows its recipe: the registry name as the heading (never the publisher's
title), **where your requests go** in large type with the whole address under it, the publisher's words behind the
rule as plain text (escaped, no link, no image), and for each header the name of an environment variable (the host's
suggestion first), **Set** or **Not set** where `hae serve` runs, and in the page's own words "The value of $NAME is
sent to <host> with every request"; a variable that already holds another credential is refused before any click.
"What will be written" is the host's own entry; **Add this server** is at the end, enabled once the end of the
details has been on screen and 300 ms have passed, from your click or a key whose focus arrived by Tab (a script's
click adds nothing). A refusal says why in words; a record the registry changed in between is read again. After an
add: the file, the entry, **Undo**, **New chat** (this chat goes on without it) and, for a server without a header,
`hae mcp login <name>` with **Copy**. Connections then lists it ("Starts in your next chat" until a new chat loads it)
with "From the registry: <name> <version>" (its recipe, which says when the registry's record changed since) and
**Remove**; a server added any other way is removed in a terminal.

**What it cannot write.** Every other row says how to change it (the file and the JSON, or the command) and has no
control: providers, keys of anything but a model provider (those are the set-up's), headers, permission rules, hooks, MCP servers, plugins, agents, commands, `verify.command`,
skill paths, a project's config files. A pending project server links to **Review**; a server that needs a sign-in
shows `hae mcp login <server>`. **Settings › Knowledge** shows the store (counts, size, path, last build) with
**Open the map** and **Rebuild…** (it asks first). On a narrow screen the sections list comes first and a section opens
on its own, with **‹ Settings** to go back.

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
inspector says it in words. This window serves one project, so
another project's own map opens from that project's `hae serve`.

## Team

**Before there is a team** (0.3.1): **Team** is always in the sidebar, and with no team open it is the **start page**,
one important thing per state: "A team follows work in a git repository" (this folder is in none), "This repository
has no remote" (with `git remote add origin <address>` to copy), "Teams do not work on <host>" (a Gitea needs a
`forge` entry first), "GitHub Enterprise is not supported for teams", "Start a team for <owner>/<name>" with "Sign in
to <host> first" (`hae forge login <host>` to copy; **Check again** reads this machine only), "Start a team for
<owner>/<name>" (signed in: the team repository's address, suggested beside the working one and editable, a link to
the forge's page for a new repository, **Look at this repository**), and "Join the team your config names"
(`team.repository` set, never joined: **Look at this team**). **Invited to a team? Join it** opens **Join a team**
from every state (the address, an optional lead fingerprint). Under it, **People in this repository** "from this
clone's history": the author names as git has them, their commits and last day, never an e-mail address; "They are
not members". **Ask GitHub who can push here** (or Gitea) lists the forge's collaborators in a separate list, on
that click only.

**Look** sends `/team start|join <address> --plan` (the forge is asked about the repository, your role there, and
whether it is empty or holds a team; nothing is written) and draws the engine's plan: the facts, each step with where
it lands (**On this machine**, **On <host>**, **In your config**) and its files, **Not done**, **End of the plan**.
**Start the team ↵** / **Join the team ↵** opens only after the end was on screen and 300 ms passed, from your own
pointer or a key whose focus arrived by Tab (as Review's approve); it sends `--confirm <hash>`. A repository that
already holds a team offers **Join this team**; one that is missing, holds other files or gives you read access only
says so ("Nothing was written anywhere"). A refused write says what happened at each place (on the forge, on this
machine, your config); the result lists what to do next (the fingerprint to read out, the key to add, the branch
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

## Themes

The page follows the system's light or dark setting. The palette (⌘K) offers the other two of **Switch to the dark
theme**, **Switch to the light theme** and **Follow the system theme** (kept in this browser).

## Several tabs and windows

Every tab of a paired browser can open a chat: a new tab opens a new chat, a link from the sidebar (or
`?session=<id>`) opens that one. Two tabs on the same chat show the same transcript, including a prompt sent from the
other tab and a turn already running; an ask answered in one tab closes in the other. At most `--max-sessions` chats
are live at once (default 4): past that an idle one is closed (saved), or the server answers "too many live sessions;
close one first".

## Reconnecting

If the connection drops, one banner says "Reconnecting to `hae serve`, next in N s. Your session keeps running
there; nothing is lost." with **Retry now**; when it is back, "Connected again. Nothing was lost." and the page replays
what it missed (nothing lost, nothing twice). The draft stays editable. After a server restart the pairing ends (see
Pairing).

## In the terminal only

The page takes one kind of secret, in one place: a model provider's key, in the set-up, sent once to `hae serve` on
this machine over the paired connection (not encrypted; it does not leave this machine), written to your key file and
never sent back. Every other secret (an MCP header, a token, a forge sign-in) stays in the terminal. It can write **one file**, your own config
(`~/.config/hae/hae.jsonc`, or `hae.json` when that is the one you have), and only these keys, one at a
time, with `/config set <key> <json>` (S2):

| Key | Values |
|---|---|
| `model`, `knowledge.model.model` | a model the model picker lists (`knowledge.model.model` also `null`: the chat's model) |
| `ui.favorite_models` | a list of at most 64 model ids (the picker's star writes it) |
| `fallback_models` | up to 8 such models |
| `default_agent` | an agent you can start in (`/agents`) |
| `tui.permission_mode` | `manual`, `accept-edits`, `plan` or `auto` (the mode new chats start in); **never `yolo`** |
| `knowledge.model.mode` | `turn_end` or `off` |
| `knowledge.enabled`, `compaction.auto`, `learn.ledger`, `lsp.enabled`, `verify.remind` | `true` or `false` |

The change is an edit of the file's text: your comments, key order and formatting stay. It is written atomically and
applies to new chats (**New chat** on the page; the open chat keeps its settings and Settings says so; the terminal reads
it the next time `hae` starts); the reply shows the old and the new value and the file. It is refused, and the file left byte for byte as it was, when the file
is a symbolic link, writable by other users, or not valid JSONC. Only a person can send it: a paired browser
(the page sends it from a real click or key, like a trust decision) or the terminal. `hae run`, `--auto`, an
editor over ACP, a `hae serve --stdio` client and anything a model does (its answer, a subagent, a skill or a
project command's text) cannot.

**One MCP server from the registry (0.3.1).** The page can also add **one remote MCP server at a time, only from the
MCP registry**, to `<config_dir>/mcp.json` only, and remove a server it added. The host (`hae serve`) fetches the
registry's record, never the page; you read what will be written (the address and its host, every header name, which
are secrets, and for each the name of the environment variable whose value is sent with every request), and your
click adds exactly that entry, with the same writer as `hae mcp add` (atomic, 0600; refused when the file is a link,
writable by others or not plain JSON). The page sends choices only (a registry name, a version, a remote's number,
variable names, a local name), never an address, a header, a command or a secret: secrets stay `{env:NAME}`
references. The host refuses the add unless this paired browser asked for that record and was shown that exact entry
at least 300 ms before, and the record, fetched again, is unchanged; a variable that already holds another
credential (a provider's key, a forge token, a web key, `HAE_*`, the TLS and proxy variables) is refused. Where each
such server came from is kept in `<data_dir>/mcp-catalog.json`, and only a server listed there whose entry is still a
remote on that host can be removed from the page. A server that needs a local program, a project's servers and
anything with a secret value stay in the terminal. `hae run`, `--auto`, an editor over ACP, a `hae serve --stdio`
client and anything a model does cannot add or remove one; `"mcp_catalog": {"enabled": false}` turns it off.

The page **never** writes: a project's config files, any other key (permission rules, hooks, MCP servers, plugins,
providers, base URLs, keys, headers, `extensions`, `verify.command`, agents, commands; refused with the file to edit
instead), the trust store, the memory files, the knowledge store, or a path that comes from what it sends. These stay
commands:

- `hae mcp login <server>` (and `logout`): MCP sign-in.
- `hae mcp add`, `hae mcp import`, `remove`, `enable`, `disable`: MCP configuration (docs/MCP.md), except the one
  registry server at a time above.
- `hae skills install <identifier>` and the other `skills` commands.
- Provider keys from the environment: set them where `hae serve` runs and restart it (a key typed in the set-up needs
  no restart). `hae key set|list|remove` manages the key file from a terminal.

## Security, in plain words

- **This machine only**: the server listens on 127.0.0.1 and refuses any other `Host` or `Origin` (open `http://localhost:PORT/`
  and it answers `open http://127.0.0.1:PORT`).
- **A one-time link**: pairing takes the printed secret, once, within 5 minutes; anyone else needs a new link from your
  terminal, and the terminal tells you each time a browser pairs.
- **No cookies**: the token is sent by the page itself; another website you visit cannot ride on it, open the socket or
  show the page in a frame.
- **The page is not the gate**: `hae serve` checks every answer and every trust decision itself (who sent it, once,
  for the item and hash shown); the page only shows them.
- **Trust needs your own click** on a page you opened (a real pointer or key, after reading to the end): no script,
  `--stdio` client, editor or URL can approve project code.

Known limits: a program running as your user can read the printed link (or the `--open` command line) and pair
first; the "paired a browser" line is the signal. The token lives in the page's storage, so the page allows no inline
or remote script (CSP). No TLS: loopback only, by design.

## What is alpha, known limits

- Look and wording may still change. Tested in Chrome on macOS only (see Status).
- Not shown because the engine does not send it: tool durations, per-message times, a trust item's "first seen" date;
  rename works for the open chat only.
- A command line (`/review …`) appears only in the tab that sent it; a turn a command starts can mark a waiting prompt
  as started one turn early until the turn ends (the transcript is right afterwards).
- A queued prompt cannot be withdrawn.
- MCP sign-in, adding servers, installing skills and every secret but a model provider's key stay in the terminal
  (above).
- The set-up's key crosses from the browser to `hae serve` unencrypted, on this machine only (root can read loopback
  traffic); a key is not wiped from the browser tab's memory; a page that was taken over can replace or remove a saved
  key, never read one. A browser may still offer to remember the field: decline.
- The licences of what the page bundles: the palette's **Third-party licences** (`/licenses.txt`).

## Troubleshooting

| You see | Meaning and fix |
|---|---|
| `hae: no API key found: set NVIDIA_API_KEY (tried: NVIDIA_API_KEY)` (exit 1) | The main model's provider has no key: export it in this shell, or pick another model (docs/PROVIDERS.md) |
| `hae: cannot listen on 127.0.0.1:N: Address already in use (os error 48)` (exit 2) | Another program uses that port: pick another `--port`, or omit it |
| `hae: --yolo needs a git repository, so its changes can be reviewed and undone` (exit 2) | `--yolo` outside a git repository (or as root): drop `--yolo` or use a repository |
| "That pairing link was already used or has expired. …" | Press p then Enter in the terminal and open the new link |
| "This browser's pairing ended (hae serve restarted?). Open a new link." | The server restarted: open the link it printed |
| "hae serve refused this browser. Open a new link." | The token was refused: open a new link |
| `pairing refused: open the newest link the terminal printed` (a page from an old link) | Use the newest link |
| "Reconnecting to hae serve…" | The server stopped or the network dropped: start it again, or **Retry now** |
| `open http://127.0.0.1:N` | You opened `localhost` or another name: use the printed `127.0.0.1` address |
| **Review** with a count in the sidebar | Project code or a memory write waits for your decision |
| **No key for <provider>** in a turn | The chosen model's provider has no key in the server's environment: set it, or choose a model that has one |

## Scripts and editors

### `hae serve --stdio`

The same JSON-RPC protocol as the page (`docs/design/WIRE-V1.md`), one message per line on stdin/stdout, with no web UI
and no pairing. It never decides trust. Example:

```sh
printf '%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"wire":1,"client":{"name":"me","version":"1"},"capabilities":{"interactive":true}}}' \
  '{"jsonrpc":"2.0","id":2,"method":"session/open","params":{}}' | hae serve --stdio
```

A client that declares `"auto_respond": true` in its capabilities gets the asks answered by the policy of
`hae run` (docs/design/notes/UI5.md); trust items stay pending.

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
Details and limits: docs/design/notes/UI6.md.
