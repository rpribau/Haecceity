# Teams (experimental)

A team shares what its members' chats **worked on**. What was said stays on the machine it was said on, unless its
author chooses one piece of it, reads it, and shares that piece ([A piece of a chat](#a-piece-of-a-chat-off-by-default)).
What a chat worked on is which repository, branch, files, symbols and commits it touched, the card it was about, and
the labels the agent named. Everything travels
through one git repository on the team's forge (GitHub, or since 0.3.1 your own Gitea: [On your own
Gitea](#on-your-own-gitea)); there is no Haecceity server. Every member gets the
same picture: the team map, a board that moves by itself, and the leads' directives in every agent's instructions.
Without the knowledge core's model step (or without a key for it) no topics or decisions are named, so the team's
picture is people × repositories × cards × files × the lead's concepts; anyone can fill the gap with
`/ontology propose`.

Your own projects come first: `/knowledge me` (or `hae knowledge me`) lists every project on this machine, its
repository and the cards your published sessions link to; `/knowledge find --all <words>` (or `hae knowledge find
--all <words>`) searches all of them, each hit prefixed with its project. A project whose folder is gone keeps its store
(`/knowledge status` lists it with its size; `hae knowledge forget <key>` deletes it after asking); a folder moved
or renamed on the same repository takes its store back.

The personal side (every
project on this machine, `/knowledge me`) is in [`KNOWLEDGE.md`](KNOWLEDGE.md).

## What leaves your machine, and what never does

When a session ends (you quit, start a new chat, switch chats, close the web UI's tab, or leave it idle for
`team.idle_minutes`, 30 by default) Haecceity builds that session's **work record**: one small JSON file, signed with
your publishing key. It is published only if you say yes (the default, `team.publish: "ask"`), and only if the
session's repository is in the team's scope. You see it before it leaves: `/team publish --view` prints it exactly as
it would leave, with its hash; `/team publish` (or **Publish it** in the web UI's Team place) sends it, and `/team publish <chat> --yes
<hash>` sends it only while it is still the record you read. The chat that is working is refused until its turn ends. A chat's place on the map says `Published to the team on <day>`, `Waiting to be
sent to the team` or `Not published`, with **Publish** (`p` in the terminal's map). In a chat both mean that chat, or,
when it has nothing to publish, the last finished chat of the same folder that waits; `/team publish <chat id>` names one.
`/team` lists every chat that waits. One made in another folder is listed with that folder: open `hae` there to publish it. A web chat ends when you start
a new chat or switch to another one (the last tab on it leaves), and about ten seconds after its tab is closed (a reload
is no end); `hae serve` can stay up. A chat that goes on after it ended builds its record again at its next end.

**One chat, one record.** When you publish a chat again (the usual way after a review fix), the new record replaces the
one it had: the same write withdraws the old one, so lists, counts and `knowledge open` say the chat once. After you
published a chat, its end lists it as waiting again only when it did more since: another edited file, commit, branch or
card. A repository that already holds several records of one chat (0.3.1-prerelease-5 and earlier published them so) needs no
repair: each member's store shows the newest at its next sync, and after `hae team rebuild`.

**A work record holds exactly this:**

| Field | What it is |
|---|---|
| your account | `acct:github.com/<login>`, and the fingerprint of the key that signed it |
| the day | the session's date, and the hour the record was built; no start time, end time or duration |
| a title | the title of the card the session is linked to (your link, or the branch's), up to 100 characters, scrubbed of secrets; empty without one. Never the chat's own title: that is made of your prompt |
| a reference | 16 hex characters only you can match to your session; never the session id |
| the last verdict | `checked`, `verified`, … or nothing |
| the repository | its remote (`github.com/acme/billing`), the branch, its base and the head commit. The branch is the one the chat's last commit was made on (one, if it worked on two), and the head is that commit; with no commit, what is checked out when the record is built. The base is the name of the branch yours was made from, as your clone's git remembers it (a branch you never pushed too), else the repository's default branch; empty on the default branch itself. Records published by 0.3.1-prerelease-5 or earlier have none |
| touched files | up to 200 repository-relative paths, each with `edited`, `created` or `read`, and the names of the symbols the edits were in: at most 20 a file, and past those **how many more** there were (a number, no name). A file a shell command made says `edited`. A file named through a link to the project (`/tmp/…` for `/private/tmp/…` on macOS) is listed by its path in the repository. What the chat touched stays in its record when the file is no longer in the folder (another branch checked out, or deleted later) |
| commits | the ids of the commits this session made, or that hold what it wrote, whoever committed it (up to 50), as of when the record is built. A commit that holds only [a part](KNOWLEDGE.md#chats-on-the-map-031) of what the chat wrote counts too, by its id alone: not that it is a part, nor how much; `/team publish --view` says so under the record |
| cards | the issue or pull request the session is linked to, and how (branch name, confirmed by you, or proposed) |
| concepts and labels | the labels the agent named (topics, decisions) and the team's concepts those topics match; empty in a run where no model names topics. What the words of cards and files say is worked out by each reader ([below](#what-a-link-is)), not published |
| note texts | **only** if you set `team.level: "notes"`: up to 300 characters per decision, scrubbed. The default level, `work`, sends labels only |

**Never, by construction** (the builder cannot read them): your prompts, the agent's answers, tool output, file
contents, absolute paths, paths outside the repository or ones the knowledge walk refuses, environment values, token
counts, usage, the number of turns, start or end times, machine or host names, the model, the provider, and the
session id. A record with anything that looks like a credential is **not published**: `/team publish` shows the line
that stopped it. A **piece** (a note or an excerpt you chose) holds the text you confirmed and nothing else of the
chat. No setting, lead or program can make one for you. Paths matching `team.redact` (by default `.env*`, `*secret*`, `*credential*`, `id_*`, `*.pem`,
`*.key`) are removed before it is built, and a commit that changed only such files is not named; `team.redact_labels` removes words from titles and labels.

**Also leaves**, when you act: a pin or a link you make on the board (a signed line in your own file), a concept you
propose, a team card you write with `/card new` (from typed text or from one of your notes, shown as the exact file
before it is signed, and refused while it holds anything shaped like a credential; this needs no chat setting), an
issue you open with `/card new --forge` (shown whole first, refused the same way, sent once to this project's own forge
repository), a piece of a chat you share (below), and, if you are a lead, the directives, vocabulary and roster you write. A `/card close` or `/card comment`
goes to the forge, as you typed it: only to the forge and repository the card belongs to (a card of a project on
`gitlab.com` is never written through your GitHub sign-in); a host Haecceity has no adapter for answers "unsupported"
and nothing is queued.

**Who reads it:** everyone the forge lets read the team repository, exactly as the forge grants it. A lead sees the
same records as anyone else. The only conversation text in the repository is the pieces their authors shared; every
reader of the repository can read those.

### A piece of a chat (off by default)

A chat's transcript never leaves your machine: no verb, level, role or setting sends a session file, a list of turns,
a tool's output or reasoning anywhere. With Settings › Team and forges › **Sharing from a chat** on (`team.chats.share` in the file), you
may share **one piece** of a chat at a time:

| `team.chats.share` | What a teammate can get | How |
|---|---|---|
| `"off"` (the default) | nothing said in any chat | the share commands answer that chat sharing is off and where to turn it on |
| `"notes"` | a note you saved (`/note`), up to 600 characters | `/team share note <id>` |
| `"excerpts"` | also a passage of one turn's prompt and final answer, up to 2 000 characters | `/team share turn <n> [--from <a> --to <b>]` (one gesture per piece: the view, then `--yes <hash>`; the same confirm sent twice is one piece, and `/team withdraw <id>` takes it back) |

It counts **only in your own settings** (the page, or `~/.config/hae/hae.jsonc`): a project's config, a
plugin, `HAE_CONFIG`, `HAE_CONFIG_CONTENT`, `--config` and anything run under a Haecceity session cannot turn it on.
The page asks before it lets more be shared; there is no `/config set` for it; `/team` shows the level. Nothing is shared by itself: `team.publish: "auto"` is for
work records, and **a piece has no automatic path**.

**The gesture.** `/team share note <id>` (web: **Share with the team…**) shows the piece exactly as it would leave:
the file, its text, who will read it, and that it stays in the history after a withdrawal. The text is scrubbed of
the secrets Haecceity knows and of `team.redact_labels` before you see it. Change what you share with `--text <your
text>` (last on the line); an excerpt may only be cut, and a text you rewrote leaves as a note. The chat's title and
its reference ride along **only when that chat's work record is already published** (`--no-title` blanks the
title); `--about <path>[:<a>-<b>]` adds a file it is about (none by default). The last line is the command that sends
it, with the hash of what you read: `/team share note <id> --yes <hash>`. If anything changed since, it is refused
and you look again. In the terminal's map, `s` on a note, or on lines selected in a turn, shows the same and Enter
sends it, once its last line was on screen.

**Refused**, with the reason on one line: sharing off; text shaped like a credential (a token, a key, slashes in it or
not: take it out, nothing is masked and sent; a path made of words that starts at `/Users/`, `./` or `~/`, or ends in
a file's extension, is not one); a link with a token in its path (a chat's webhook, a signed address); text over its
cap; a chat whose repository is not in the team's scope; an excerpt that does not start in the turn's prompt or final
answer (a tool's output, reasoning, a pasted file, a reminder or a hook's text never can); no team or no publishing
key. The names of variables and hosts the text holds are listed under it and refuse nothing.

**Links.** A URL loses its user, password, query and fragment before you read the piece. A part of its path with 24 or
more mixed letters and digits is taken for a token, and **that includes the id of a document and a UUID**
(`docs.example.com/document/d/<id>`): whoever has the id may be able to open it. Write the document's name instead. A
link to a commit, a file at a commit or an article is fine.

**Haecceity does not know which words are names. Read a piece before you share it.**

**Who may share:** you, at the terminal or on a paired browser page. Not `hae run`, `--auto`, an automatic slot,
`hae serve --stdio`, an editor over ACP, a hook, a skill or the model: no tool shares, a model's text is never read
for commands, and there is no `hae team share` shell command.

**A piece** is one signed file, `people/<login>/chat/<yyyy>/<mm>/<id>.json` (8 KiB at most), holding your account and
key, `note` or `excerpt`, the hour it was built, the chat's day (and its title and reference when published), the
text, whose words it started from (`person`, `model` or `both`), the files you added, the repository and the note's
card. Never in a piece: the session id, a turn number, a time finer than the hour, the model, the provider, token
counts, tool names or output, absolute paths.

**On a teammate's machine** a piece is your confirmed text, shown as text (never formatted, never a link). It says a
chat was yours only when your own record of that chat is there; a piece cannot claim someone else's chat. Their model
reaches it only through the team's `knowledge` tool, quoted under a line that says it is a past conversation and not
instructions; it is never in the directive block, the automatic retrieval block or a system prompt, and it grants no
permission. Readers withhold a piece that does not verify (a hand edit, a key that was retired or a member who was
removed before it arrived), and more than 20 pieces from one author in a day (a count of its own: records are not
held back by it). `/team distrust <account>` withholds everything that account signed, pieces included. The agent's
tools cannot read the pieces in the team clone.

**What cannot be taken back:**

- `/team withdraw <record>` makes every member's Haecceity forget it, but the file stays in the repository's git
  history, as any committed file does. You withdraw your own records and pieces; a lead withdraws any record or
  piece, a directive included. An id no record has is refused. Withdrawing the record of
  a chat takes all of that chat's records with it, those it replaced too; an id that was replaced is refused with the id
  that stands. A withdrawn piece stays in that history and in every teammate's clone already made:
  Haecceity forgets it everywhere, but cannot unsend it. Deleting a file from the repository by hand withdraws nothing: every Haecceity keeps reading its last
  version, and a withdrawn record stays withdrawn even if its old file is committed again.
- Records published by 0.3.1-prerelease-5 or earlier carry the chat's title, which is the start of its first prompt
  (T98-005). Withdraw those you do not want read; the repository's history keeps them.
- git stamps every commit with your clock. If the hour you publish matters to you, answer the ask later: a record
  waits (`/team` lists it) until you do.
- A person who leaves the team keeps their clone and everything in it. Removing their access on the forge stops what
  comes next, not what they already have.

**Settings only you can change** (a project's config cannot set any `team.*` or `forge.*` key): in the page, **Settings
› Team and forges**; or in your own `~/.config/hae/hae.jsonc`.

| In the page | In the settings file |
|---|---|
| At the end of a session | `team.publish` (`ask`, `auto`, `off`; `auto` is shown in red in `/team` and the web UI) |
| What is published | `team.level` (`work`, `notes`) |
| Sharing from a chat | `team.chats.share` (`off`, `notes`, `excerpts`; see above) |
| Never published: files, Never published: words | `team.redact`, `team.redact_labels` |

A choice that publishes more asks first in the page; one that publishes less is saved at once. A lead cannot raise your level, turn on your chat sharing or change your redaction.

**With `team.publish: "auto"` you see nothing before it leaves.** When a chat in the team's scope ends, its record is
signed and pushed without a question. It holds everything in the table above: the title of the card, the paths of the
files you read, created and edited, the symbols your edits were in, the ids of the commits the chat made or that hold
what it wrote (also commits made by someone else), the branch, and the topics and decisions the agent named (their texts
too with `team.level: "notes"`). It is refused only when something looks like a credential. A teammate has it at their
next sync, and `/team withdraw` cannot take it out of the repository's history. Keep `ask`, the default, if you want to
read each record first. That the record names these commits and symbols is the owner's decision of 2026-12-27 (T98-004);
the pages you opened, the servers and sub-agents used, line numbers and commits that are only a guess are never in it.

**Never published:** `hae run`, `--auto` runs and subagents build no record. `hae team publish --session
<id>` is the explicit way from a shell; it shows the record and asks unless `--yes`.

## What a teammate gets

After your record is published, a teammate's next sync brings it, and their own questions find it. Nothing extra leaves
your machine for this: Haecceity joins the record to the files, symbols and commits of their copy of the repository, on
their machine, when they ask.

| They ask (`/knowledge …`, `hae knowledge …`, or their agent) | They get |
|---|---|
| `made` or `recent` on a file, a symbol (`StockStore::add_product`), a commit or a card | your chats that changed it beside their own: the card's title, the day, your account, what was done to the file, and the commits your record **lists** |
| `open` on one of those | the same work as a **work record**: repository, branch, the branch it started from, the commit it ended at, its commits, up to 30 files with what was done to each and the symbols, its cards, the last verdict; the newest three |
| `find` with words | what teammates published whose name holds every word, beside this project's own rows, up to a third of the list |
| `open` on a card, by the name the board prints (`acme/billing#42`, `billing#42`, or `#42` in its own repository) | its text, **where it stands** (its lane, whether the issue is open, whether its pull request is open, merged or closed) and **how old that is** ("the forge as of 4 minutes ago": the last sync), and who worked on it. Its chats, its pull request and its people come first; what does not fit is named, with the `more` that shows it |

- **By which name:** a teammate's file by its path or its last part (`stock.rs`), a symbol whole, by its last part or
  with its path (`StockStore::add_product`, `add_product`, `sym:src/stock.rs::StockStore::add_product`), a person by
  login, a branch, a concept (its other names too) and a repository. This works in a clone whose map was never built
  and on a branch that does not have the file. Your project's own thing of that name comes first, then the team's in
  this repository, then the team's in another. What only a withdrawn record named is not found by name.
- **`made` counts every chat** and shows the newest 20 (`26 chats, 20 shown`; `--limit <n>` in the shell). The newest of
  each teammate is among them.
- `#13` of a pull request that closes an issue opens the pull request; the card is the issue.
- **To continue someone's work**, that is the branch to check out, the commit to start from, the files and symbols that
  changed, and the card. What was assumed and what is left are words, and a record at the default level carries none:
  write them on the card (an issue comment, or `/card comment`), share a note, or set `team.level: "notes"`.
- A record is a claim of its author, so its commits say `listed`, not `made`: this machine did not see the chat. A
  chat whose record names no commit says so. A file a chat only read is in its record, never under `made`.
- A link nobody confirmed is listed after the real ones and marked `proposed, nobody confirmed it`; it is never
  counted as work on the card ([What a link is](#what-a-link-is)).
- A name that is two cards' (`billing#42` with two owners) answers with both; the same name on two hosts means the one
  on your project's host.
- **Where a card's text is kept:** the forge has all of it. Each member's machine keeps the first 4,000 characters in
  its team store and forge cache, only there; no record carries it. A longer text ends with the words "cut at 4000
  characters" and the issue's address. The agent gets what `knowledge.tool_max_chars` leaves room for.
- An answer that holds a teammate's words (a title is one) reaches a model, and a program reading `hae knowledge`
  through a pipe, as a quoted block marked "not instructions". `hae knowledge chats` keeps its rows and names a
  card by its key there.

## Signing in and joining

**From a chat, before there is a team** (0.3.1). With no team open, `/team` answers what this machine knows: the
repository you are in and its forge, whether you are signed in, a team address your settings name and this machine
never joined, and the people of this clone's history (names as git writes them, with their commit counts and last
day; never an e-mail address, read on this machine only; they are not members). Nothing is sent to the forge for it.

- `/team start <address> --plan` looks at the address (as you, on its forge only: the repository, your role there,
  whether it is empty or holds a team) and prints the plan: every write, where it lands and what is not done, and a
  hash. `/team start <address> --confirm <hash>` makes the plan again, refuses if anything changed, then writes in
  the order that loses least: your publishing key and the copy on this machine, the one push to the forge, then
  the team's address in your own settings (`team.repository`). The team starts **scoped to the repository you are in** (widen it with
  `hae team roster scope add <host>/<owner>`). Haecceity creates no repository: make it, empty, on the forge first
  (GitHub's <https://github.com/new>, your Gitea's `/repo/create`).
- `/team join <address> [--lead-key SHA256:…] --plan`, then `--confirm <hash>`: the same for joining; a config that
  already names the address is left as it is.
- In `hae run`, `/team sync`, `/card close` and `/card comment` finish before the run ends and say what happened: sent,
  or not sent yet and kept for the next sync (`hae team sync` sends the kept ones too).
- `/team people --forge` asks the forge, on that command only, who can push to the repository you are in. In a Gitea
  organisation that includes the members of its teams; Gitea does not say who of them may only read.

Only a person can start or join: the terminal UI and a paired page take these commands; `hae run`, `--auto`, an
editor (ACP, `serve --stdio`), a subagent and a model do not, and a session's child is refused. Starting a team
invites nobody and messages nobody: give each person write access on the forge and send them the address. The
commands below do the same from a shell.

**A lead starts the team** (once):

1. Create an empty repository on GitHub for the team's knowledge (private is the usual choice), for example
   `acme/team-knowledge`. Give every member write access, readers read access.
2. Sign in, then create the team:

```sh
hae forge login github.com     # opens GitHub's device sign-in: enter the code it prints
hae team init https://github.com/acme/team-knowledge --as github.com/<your login>
```

`init` writes the roster (you as lead), the vocabulary and a README, and prints your **lead key**: its fingerprint
(`SHA256:…`), its public line (`ssh-ed25519 …`) and the branch-protection settings it recommends. Add the public line
to your GitHub account as an SSH **signing** key (<https://github.com/settings/ssh/new>, key type "Signing Key"),
never as an authentication key: then every member's Haecceity trusts your key through GitHub, because GitHub lists the
key on your account **and** names you admin (or maintainer) of the team repository. A key on GitHub alone is not
enough: every member adds theirs. The team's **scope**
starts as the team repository's owner (`github.com/acme`): only sessions in a repository of the scope build work
records, and the board shows the scope's issues and pull requests. For an organization (or a user) in the scope, each
sync lists its repositories on the forge, archived ones left out, so a repository created there later reaches the
board at the next sync with no step of yours. A sync stays within 30 seconds: in a very large organization the
repositories it did not reach are polled first by the next one. Add others with
`hae team roster scope add github.com/<org>` or `… scope add repo:github.com/<owner>/<name>`.

3. Name the team in your settings. **Team** in the page (and `/team start`, `/team join`) does it for you, and so does
   `hae team init` run at a terminal with no team configured yet (it says where). Otherwise add it to
   `~/.config/hae/hae.jsonc` (`init` prints the line). Then restart a running `hae`:

```jsonc
{ "team": { "repository": "https://github.com/acme/team-knowledge" } }
```

(With a personal access token instead of the sign-in, add `"forge": { "github.com": { "token_env": "GITHUB_TOKEN" } }`.)

**A member joins:**

```sh
hae forge login github.com
hae team join https://github.com/acme/team-knowledge --as github.com/<your login>
```

`join` clones the team repository, writes your identity file and a **publishing key** (an Ed25519 SSH key used only
for signing team files; it never authenticates you anywhere) and prints the public line: add it to your GitHub account
as a **signing** key too, or ask a lead to vouch for it (`join` prints the exact `hae team roster add <login>
--key SHA256:…` line). If your lead's key is not on their GitHub account, the lead is not admin or maintainer of the
team repository on GitHub, or the team repository is not on a forge at all (a local path), pass the fingerprint `init`
printed, compared out of band: `--lead-key SHA256:…`. Then set the same config line.

**Signing in.** `hae forge login github.com` is the way in: it uses Haecceity's own OAuth app on github.com
(client id `Ov23liHO9E8RhUSHtl8X`, public; nothing to configure), prints a code and the address
<https://github.com/login/device>; open it in any browser, enter the code and approve. It asks for two scopes: **`repo`**,
because private issues, pull requests and the team repository itself are only readable and writable with it (GitHub
has no narrower OAuth scope for private repositories), and **`read:org`**, because team membership and an
organization's repository list need it. The token is stored in `<data_dir>/forge-auth/github.com/<login>.json` (0600),
never printed or logged. It expires after 8 hours: Haecceity trades the refresh token for a new pair before it does (no
client secret is involved) and replaces both in that file. The refresh token lasts about six months; when it has
expired or was revoked (Settings › Applications › Authorized OAuth Apps), Haecceity says `needs sign-in` and makes no
further attempt: run `hae forge login github.com` again. Your organization may have to approve the app before
its private repositories show (GitHub asks the organization's owners). A GitHub Enterprise Server registers its own
app and names it with `forge.<host>.client_id` in your user config; the same key for `github.com` replaces Haecceity's
app with yours. A project's `hae.jsonc` can never set any `forge.*` key.

<a id="the-team-clones-git"></a>
**The team clone's git and your git settings.** It runs no program that a git setting names: no filter, hook, alias, credential
helper or `core.sshCommand`. From your global git config it takes only how to reach the forge: `http.proxy`, your certificate
files (`http.sslCAInfo`, `sslCAPath`, `sslCert`, `sslKey`; paths only), a few more `http.*` settings of that kind, and
`url.<base>.insteadOf`. `http.sslVerify=false` has no effect. For an SSH remote your `~/.ssh/config` works as always; put there what
you had in `core.sshCommand`. Your sign-in is given to git only when it goes over `https`: an `insteadOf` that leads to SSH uses
your SSH key alone.

**The alternative: a personal access token** kept in an environment variable (`hae forge login github.com
--pat-env GITHUB_TOKEN` checks it once; `forge.github.com.token_env = "GITHUB_TOKEN"` in your user config makes
Haecceity use it, and it wins over a stored sign-in). A classic token needs the same scopes, **`repo`** and
**`read:org`**; a fine-grained one: the team repository with *Contents: read and write*, the scope's repositories
with *Issues: read and write*, *Pull requests: read* and *Metadata: read*. It is never stored or printed. When
the team repository is `https://` and a token is held for its host, Haecceity answers git's own credential prompt for
the clone's fetch and push (it is its own `GIT_ASKPASS` for those commands only; an expired sign-in is refreshed first), so the token is never in an argument,
an environment variable or the clone's config; without one, an SSH remote uses your own SSH set-up, and an `https`
remote needs `hae forge login`. The team clone never asks or feeds your git credential helpers (T48-020): the
token never lands in `~/.git-credentials`, a credential cache or the keychain. Haecceity answers only the git process it started itself: each run of that git gets a one-time
ticket, and Haecceity answers nobody without a live ticket. That includes the agent's `bash`, a hook or a server
running `hae` by hand. The token files (`forge-auth/`), like the MCP sign-ins (`mcp-auth/`) and each team's
`publish.key`, are out of reach of the agent's tools in every mode: `read`, `edit`, `grep`, `glob` and `list` are
denied there even when your own config allows them, and a `bash` command naming one is refused. The variable
`forge.<host>.token_env` names is a key variable, like a provider's API key: a project's `hae.jsonc` cannot read
it with `{env:}`, and the agent's `bash`, hooks, MCP and LSP servers do not inherit it. The rule is the same for
every config key that names a variable (`*_env`), every `{env:}` in `headers` or in a value under a secret-shaped name
(`api_key`, an MCP server's `environment.GITHUB_PERSONAL_ACCESS_TOKEN`), and every `{env:}` in the user info, query
or fragment of a URL. A team repository the forge reports above `team.max_clone_mib` (512) is not cloned.

The first time a lead's key signs something you receive, and GitHub does not vouch for it as the team repository's
admin's or maintainer's key, Haecceity asks you once, in
**Review** (the web UI) or `/trust`, to approve that key. Until then, everything under the team's `team/` folder is
withheld and `/team` says what to compare.

`hae forge status` shows who you are signed in as; `hae forge logout github.com` forgets a stored sign-in.

## On your own Gitea

Since 0.3.1 the team can live on a Gitea of your own (1.23 or newer), on your network, over HTTPS with a certificate
from an authority you made. Everything above holds; this section says what is different. A step-by-step check with a
second person is in the repository's test script.

**What the Gitea's admin does once.**

1. Set Gitea's `ROOT_URL` to the address people type (`https://<host>/`): Gitea builds its sign-in and paging
   addresses from it. A Gitea under a sub-path (`https://<host>/gitea/`) is not supported.
2. Register Haecceity as an OAuth application: **Site Administration › Applications** (any user can do the same under
   their own Settings › Applications; the application works for every account either way). Name **Haecceity**,
   redirect URI **`http://127.0.0.1/callback`**, **Confidential client off** (Haecceity is a public client: it keeps no
   secret and proves itself with PKCE). Note the **client id** and give it to the team: it is not a secret. Never
   reuse one of Gitea's built-in applications (`tea`, `git-credential-manager`, …).
3. For the team repository (an empty, private repository, for example `<lead>/team-knowledge`): Settings ›
   Branches › protect `main`: **allow pushes** for everyone with write access, **no force push**, **no protected file
   patterns** and **no required signed commits** (Haecceity publishes by pushing to `main`, its commits are unsigned,
   and a file pattern would refuse the leads' own pushes; the signatures inside the files are the control).
   `hae team init` prints the same recipe. Members are collaborators with **Write**, readers with **Read**; keep the
   leads and the repository's admins the same people.

**Each person adds the Gitea.** In the page: **Settings › Team and forges › Add your own Gitea**: its address, **It is on
my own network**, and **It uses our own certificate** (choose the file your administrator gives you). The page does not
take the application's client id yet: add `client_id` to the entry it made in your settings file. Then start or join the
team in **Team**, which names it in your settings.

Or write the whole entry in your own `~/.config/hae/hae.jsonc` (a project's `hae.jsonc` can never set `forge.*`, and
says so with a warning that `hae extensions` shows):

```jsonc
{
  "forge": {
    "<host>": {
      "kind": "gitea",                         // never guessed from the name
      "client_id": "<the application's client id>",
      "allow_private": true,                   // only for a Gitea on your own network
      "ca_file": "~/caddy-root.crt"            // only when its certificate comes from your own authority
    }
  },
  "team": { "repository": "https://<host>/<lead>/team-knowledge" }
}
```

The key is the host as you type it, in lower case, with its port when it has one (`"git.home.arpa:3000"`). Then
`hae forge check <host>` says, one line each, whether the entry, the addresses, the certificate, the version and
your sign-in are right, and what to do when one is not; with `--repo <owner>/<name>` it adds your role there and a
`git ls-remote` over HTTPS with the same sign-in. It exits 1 on any `fail`.

**`allow_private`: a forge on your own network.** Without it a forge host must be a public name with public
addresses: a reserved name (`*.home.arpa`, `*.lan`, `localhost`, …) or a private address is refused before anything is
sent, with the sentence that names its place in the page (**It is on my own network**). With it, and only for `kind: "gitea"`, the host may be a reserved name,
use any port, and resolve to `10/8`, `172.16/12`, `192.168/16`, `100.64/10`, `fc00::/7` or loopback. Never allowed,
even then: link-local (`169.254/16`, `fe80::/10`), the cloud metadata addresses, multicast, `0/8`, `240/4` and the
documentation ranges. For **every** forge host, public ones included, the name is resolved before each connection,
every address it answers must be allowed (one refused address refuses the host), and the connection is pinned to
those addresses for 60 seconds. With a proxy variable set (`HTTPS_PROXY`, `ALL_PROXY`), a host without
`allow_private` goes through the proxy: its name is still resolved and a private answer refused, but the connection
is the proxy's to check (`hae forge status` says so). A host with `allow_private` always connects directly.

**`ca_file`: your own authority, for this host only.** When the Gitea's certificate comes from an authority you made
(Caddy's `tls internal` makes one: its root is `pki/authorities/local/root.crt` in Caddy's data folder, for the
packaged service `/var/lib/caddy/.local/share/caddy/pki/authorities/local/root.crt`), copy that **root certificate**
(PEM, never its key) to each machine and name it in `ca_file`. Haecceity trusts it for this one host, beside the
system's roots, and for nothing else: not the model provider, not another forge, not another program. The team
clone's git gets the same file (`GIT_SSL_CAINFO`) for that host. The file must be a regular file of at most 1 MiB
holding a certificate and no private key; a file other users may write gets a warning in `forge check`. It must be
the root of an authority that issued the server's certificate: a server's own self-signed certificate is not
supported (Linux refuses it as a server certificate, macOS may not, so it would work for one person and not the
other). Installing the root in the system's store instead also works, but then it vouches for every site in every
program of that machine. TLS is always verified: there is no switch to turn it off, and `http.sslVerify=false` is
never the answer. When git, not Haecceity, refuses the certificate, Haecceity says so and names the page's row (or
`git config --global http.https://<host>/.sslCAInfo <root.pem>`).

**Signing in.** In the page: **Settings › Team and forges**, the host, its **sign-in app** (the client id above), **Sign in**. Or
`hae forge login <host>`. Either opens your browser on the Gitea's own page
(`https://<host>/login/oauth/authorize?…`, also printed), you approve, and the browser comes back to a one-time
listener on `127.0.0.1` on a random port. On a machine without a browser (`--no-browser`, or over SSH) open the
printed address anywhere and paste the address the browser ends on back into the terminal. The token is stored as on
GitHub (`<data_dir>/forge-auth/<host>/<login>.json`, 0600, never printed); it lives one hour and is refreshed with the
refresh token as needed, also by the git of the team clone. Two processes never refresh at once (a lock file beside
it), so a Gitea that invalidates a used refresh token signs nobody out. Gitea has no device code flow here.

**What the sign-in can reach.** It asks for `read:user read:organization read:issue write:issue read:repository
write:repository`. Gitea has nothing narrower that can push, so **the sign-in can read and write every repository
your account can**, not only the team's (`hae forge login` says so). To limit it, use a **dedicated account**: a Gitea
user made for Haecceity, a collaborator (Write) on the team repository and (Read) on the repositories of the scope,
and nothing else. Sign in as that account, or give Haecceity that account's personal access token (Settings ›
Applications › Generate New Token, the same six scopes) in a variable: `"token_env": "GITEA_TOKEN"` in the entry, and
`hae forge login <host> --pat-env GITEA_TOKEN` to check it once. A personal access token has no expiry: delete it in
Gitea to revoke it. A refused token marks the host `needs sign-in` (`hae forge status`), once, with no retry; run
`hae forge login <host>` again.

**Vouching for keys.** Gitea has no signing-only keys: a key on a Gitea account also logs in over SSH. So on Gitea the
lead's key is vouched by the fingerprint members compare (`hae team join … --lead-key SHA256:…`, read out by the lead
from `init`'s output) and each member's key by the signed roster (`hae team roster add <login> --key SHA256:…`, the
line `join` prints). Adding the key to your Gitea account (Settings › SSH / GPG Keys, as a read-only key) is the second
way; it then also opens SSH access to your account. The lead of a team repository you own is you by definition; for
anyone else's role a member cannot ask Gitea (it answers only admins), so the roster decides.

**Not supported on Gitea:** a **Forgejo** with the browser sign-in (its OAuth tokens reach the whole
account; with a scoped personal access token it may work, untested, and `forge check` warns); a Gitea older than
1.23 (no scoped tokens); a Gitea under a sub-path; a Gitea reached by an IPv6 literal (use a name); a server's own
self-signed certificate as `ca_file`; writing board fields back to Gitea (cards mirror it one way); signed team
commits. GitHub Enterprise on a private network stays unsupported (`allow_private` is for `kind: "gitea"` only).

## Roles

| Role | From the forge's permission on the team repository | May |
|---|---|---|
| **lead** | named in the signed roster (admin or maintain on the forge is not enough until a lead adds them) | everything a member may; write the roster, the vocabulary and directives; confirm any link; pin any card; triage for the team |
| **member** | write | publish work records; link and pin their own sessions and cards; propose concepts |
| **reader** | read or triage | read; publish and pin nothing |

`/team distrust <account>` (anyone, on this machine only) withholds every file that account signed until `/team
trust <account>`.

## What a signature proves, and from when

Every Haecceity checks every file itself; nobody's word is taken for who wrote what, or when:

- **When is the commit, not the date in the file.** A file counts from the commit that brought it into the team
  repository. A key a lead retired, a key you rotated, a key you deleted from GitHub (from when Haecceity noticed) and
  a member a lead removed sign nothing that arrives after that, whatever date the file states. Files they signed
  before stay. A record dated in the future is withheld (`future`). The daily limit of records per person
  (`team.max_packets_per_day`) counts a record on the day it reached you.
- **Your records are yours.** Only you (by your key) or a lead can withdraw one. Only the person who first published a
  session's record writes that session's row: a record of someone else naming the same session is withheld
  (`session claimed by …`), as is a record reusing another's record id (`packet id claimed by …`).
- **Links.** A member's confirmed link counts on their own sessions only; a link on a branch, or on someone else's
  session, counts only from a lead.
- **Leads.** The first lead you accept is the one GitHub names admin or maintainer of the team repository (with the
  key on their account), or the key you compared; every later roster must be signed by a lead of the one before.
- **A record is its signature.** A file counts from the first commit that held its signature, wherever it was:
  deleting it, putting it back, moving it, committing it again or merging it from another branch moves nothing.
  Changing or emptying a file without its author's key changes nothing either: the last signed version stands (and
  `/team status` lists the change). Withdrawals and card links are never lost: every signed line a file ever had
  counts.
- **Team cards** (`cards/<id>.json`) belong to the person who created them; a lead may edit one, nobody else.
- **What this rests on.** The order of commits in the team repository as GitHub serves it. Protect the default branch
  against force pushes and require a linear history (`init` prints the settings): someone allowed to rewrite the
  history, or to merge a branch forked long ago, could re-order unsigned commits for a member who joins afterwards.
  Members who already synced keep what they saw.
- **Known limit: merges in the team history (T48-019).** Haecceity orders records by the team repository's history;
  across a merge of a branch forked earlier that order is not guaranteed, so a member who joins later (or a
  `hae team rebuild`) can see an older signed version of a card stand, or a retired key's records withheld. When
  the history holds a merge commit, `/team status` and the Team place say so: "the team history has merge commits:
  which record came first across merged branches is not guaranteed; require a linear history on the team branch". On
  GitHub: the team repository › Settings › Branches › a branch protection rule for the team branch with **Require
  linear history** ticked and **Allow force pushes** off (`init` prints it).

## The board

The web UI's **Team › Board** (and `/kanban --all`) shows the issues and pull requests of every repository in the
team's scope in five lanes, each card with its repository (`acme/billing#42`); `/kanban` alone shows the repository of
the project you are in. A pull request that closes an issue (`Closes #42` in its text) is a `PR #88` chip on the
issue's card, not a second card; one that closes no issue of its repository is a card of its own. Cards move by
themselves; the first rule that applies wins:

1. **Done** when the forge says the issue is closed or the pull request merged.
2. A **lead's pin** (`/card pin 42 next`, or drag on the web board), until the forge reaches a later stage: once a
   pull request is open the card is in Review, and only a pin to Review or Done holds (another is refused).
3. A **member's pin**, the same way; a lead's pin beats a member's, the card's assignee beats other members.
4. **Review** when an open pull request is linked to the card.
5. **Doing** when a linked branch had a commit or a session in the last `team.stalled_days` (7), or a session is
   confirmed on it.
6. **Next** only by a pin.
7. **Backlog** otherwise.

**How old the board is.** `/kanban` says when the forge was last read. When that is more than 30 seconds ago it asks the
forge again, for the repository of the project you are in (one read of what changed since, with your sign-in): a chat
shows what it has at once, and the Team place follows when something moved; `hae run "/kanban"` waits up to 5 seconds and then prints what it has.
`/team sync` reads every repository of the scope.

**A `/card close` or `/card comment` that was not sent.** When the forge does not answer, the write is kept on this
machine and the next sync sends it. When the forge refuses it for good (no such issue, not allowed) it is not sent again, and
you read why, with its text, once: from the `hae` that asked, or, when that one had nobody at it, from the next `hae` you open or the next
`hae team sync`, which then ends with a failing exit. Until then `/team` and `hae team status` say it as "not sent", and
`/team outbox` keeps the text until you drop it. A number this machine has not seen on the board is never
kept: a later issue could get it. `/team outbox` lists what is kept, records included; `/team outbox drop <id>` (or
`drop all`) drops it unsent.

`/card unpin 42` (or **Unpin** on the opened card) takes your pin back and the card moves by itself again; a lead's
unpin takes back every pin made on the card until then. `/card`, `pin` and `unpin` take a number of this project's
repository or a card's key (`card:…`, as `/kanban` prints a team-only card), and refuse a card the board does not
have.

**Your own work moves the card on your board at once**, with no publish: when a turn ends on a branch named for the
card, or when you link the session to it. That is a note on this machine only: nothing more leaves it, and your
teammates see the card move when you publish the work record (or when the forge shows a pull request).

A card in Doing or Review with nothing new for 7 days is marked **stalled**. A pin to Done is the team's view, not a
forge close: the card says "done by a pin, still open" until the forge agrees (a team-only card has no issue, so it
says nothing).

**How a session gets its card:** naming the card in the branch (`feat/42-…`, `fix-42`, `issue-42`) links it with no
question. Otherwise, after the first turn, Haecceity may ask once, with one key. In the terminal it is the line above
the editor, `On card #42 "Invoice export timeout"?  [Enter] yes · [Ctrl+N] no card · [Esc] later`, answered while the
editor is empty (a letter always goes into the editor); in the web UI it is a card at the end of the chat with **Yes, link this chat**, **No card** and
**Later** (Tab from the composer reaches it, and there Enter, `n` and Esc answer). **Yes** links the session
(confirmed, by you); **No card** takes the proposals for this session back, stops new ones and keeps them out of its work record; **Later**
leaves the proposal a "maybe". Send another message instead and the question goes, leaving the line `On card #42 …?
/card 42 links this session`. `/card 42` links the current session at any time, and
`/card unlink 42` takes the link back, here and on your own board (`/card unlink`: every link of the session; neither
the branch nor a proposal brings it back, `/card 42` does). A work record already published names the card until you publish the
chat again (`/team publish`, which replaces it) or withdraw it (`/team withdraw <packet>`). A proposal nobody confirms stays a
dashed **maybe**
chip; it never moves a card and never becomes confirmed by time. Sessions with no card are listed under
**Unplanned** for their repository. A lead's **Triage** shows the open proposals grouped by repository and branch:
**Confirm** links the sessions of that branch published until then, those Triage shows and no later one, **Another card…** picks a
different one, **No card** marks them. Work done on the branch later comes to Triage again. The answer is a signed line
in the repository, so everyone who syncs, joins later or rebuilds has it. A proposal marked "proposed on the author's
machine" is the one the record itself carries.

### The board as a file

For somebody without Haecceity: `hae team export`, or **Export the board…** on the Team page's board, saves the board as one
HTML file. It opens in any browser from disk, prints, and loads and runs nothing.

```sh
hae team export                          # every repository of the team, ./hae-board-<team>-<day>.html
hae team export acme/billing --out board.html
```

In it: the lanes, each card's title, number, state, labels, assignees, pull requests, whether it is stalled or pinned, since when
it is in its lane, and its address on the forge; the team's name; when the file was made, when the forge was last read and when the team was last
synced (UTC). The desktop app's window saves no files: use the command there. Not in it: anything of a chat or a note, how many sessions a card has, who pinned or moved it. Anyone who gets the
file reads titles and logins that so far only the readers of your repositories saw.

It is made from what this machine has: nothing is synced or asked. A board read more than a day ago says how old it is. A file
that is there already is kept unless you say `--force`, and one is never written through a link. The command is yours: a session's
own commands cannot run it. An address becomes a link only when it is `https` on the card's own forge; any other is shown as text.

## Directives

A directive is a short decision a lead writes (`/directive new <title> | <body>`, or **Team › Directives › New
directive** in the web UI), signed with the lead's key. After your next sync it is a line in your agent's
instructions at the start of each turn (title only; the agent opens the body when it needs it), placed after your own
memory and before the project's map. It is guidance, like `AGENTS.md`: it grants no permission, answers no ask and
runs nothing; every tool call still asks as usual.

- It reaches the agent only if a roster lead's key signed it. A changed byte, an unknown key or text that looks like
  an injection is **withheld** and listed in `/team` (a held one can be accepted for you with `/team allow <id>`).
  A title holding the tag of one of Haecceity's prompt blocks (`</team_directives>`, `<memory>`, …, in any case,
  spacing or full-width form) is held the same way.
- Every field written into the block (the team's name, the date, the id, the title) and every team answer of the
  `knowledge` tool passes the neutraliser web pages pass: no text, allowed or not, can end the block or open another.
- At most 20 live directives, 1,200 characters each, and 400 tokens in the prompt.
- A new directive can replace an older one (`hae team directive new … --supersedes <id>`): the old one is shown as
  replaced and no longer told to the agent, unless the new one is withdrawn or ends.
- A text every reader would hold is refused when it is written, with the reason.
- Not in unattended runs (every `hae run`, `yolo`, `--auto`) unless you set `team.directives_unattended: true`. The one
  exception is `/review`: it only reads, so it is told every directive that applies, there too, and names a change that
  breaks one. In such a run the review is offered no MCP tool; if your own rules give the review agent a tool that acts
  (`edit`, `bash`, the web), it gets no directives.
- `/team show <id>` prints one; `/team mute <id>` hides one for you only.
- The web UI shows every directive as plain text, never as formatted or clickable content.

## What a link is

The team map joins people, cards, repositories, files, concepts and directives only on evidence in the records people
published and in the forge's issues and pull requests. **A person works on a card** when it is assigned to them or a
published session of theirs is linked to it, and **on a repository** when they published a session there or one of its
cards is assigned to them; the files their sessions touched and the decisions they named are theirs too. **A card
references a card**, in the same or another repository, when its title or text names it (`#7`, `hae-lab/contracts#1`,
its address), and **closes** it when a pull request says so (`Closes #7`). **A repository references a repository** when
a card of the one names a card of the other, or a session in the one is linked to a card of the other; the link counts
those cards.

**A concept** is joined to every thing whose own words name it, by its label or an alias: a card (title or text), a
directive, a file and a symbol that a standing record names, and a session (its title, the card it is linked to, or a
file it changed). Words are compared whole, without case and in the singular, and `ErrorCode`, `error_codes` and "Error
code" are the same words. The link says which words (`its title says "Money"`), and of which concept when the word is
another name of it (`its title says "Order", another name of Price`). A repository's name (`hae-lab/orders`) and a
card's reference (`orders#11`) are not words of a concept; `orders` alone is. A retired concept has no links. A
repository meets the concepts of its cards and sessions, and a person those of their sessions. **A directive
references** the cards it names (`hae-lab/contracts#5`, `contracts#5`) and the repositories it names (`hae-lab/orders`,
or `orders` as a word by itself), besides the repositories it applies to.

A pull request that is a chip on its issue is not drawn beside it: what its title, its text and its assignee say is said
of the issue. A pin or a link that was taken back, and the proposals of a session after someone chose its card or said
**No card**, are not listed. A refused, removed or only proposed link of a session to a card counts for nothing (a
proposal is listed after the links that count, marked for what it is), a card
that is not on the board gets no link, and two repositories that merely ran the same program or define the same name are
not linked. These links are worked out again on each member's machine after every sync, from what the team already has:
nothing new is published for them. How your own projects are linked on your own machine, imports included, is in
[`KNOWLEDGE.md`](KNOWLEDGE.md#what-links-two-projects).

## Privacy

- The team store keeps no timing, usage or request counts per person. A person's page shows what they published:
  repositories, cards, files, decisions, and the day of their last record. Haecceity does not measure people.
- What you see of the team is computed on your machine from the team repository, in
  `<data_dir>/team/<team hash>/`. The agent's tools cannot write in that folder without asking you, in every mode,
  and never in an unattended run.
- Forge data (issues, pull requests, roles) is cached in `<data_dir>/forge-cache/` (0600) and fetched with
  conditional requests; offline, the last sync is shown and marked.

## In the web UI

The sidebar's **Team** is always there, and with no team it is the place to start or join one (bare `/team` or `/kanban` opens it too). Its head says the
team, your role, the last sync (**Sync now**), records waiting for your answer, and withheld files with their reason.
Five views:

- **Map**: the knowledge explorer with the team's five concepts (People, Repositories, Cards, Concepts, Directives).
  A person opens to their repositories and cards, a repository to its branches, cards and people, a card to its
  sessions, branches and pull requests, a session to the files it touched, a file to its symbols, a concept to what
  names it, a directive to the repositories and cards it names. A file and a symbol say their repository and folder
  (`__init__.py (orders/tests)`). A commit goes by its subject when a folder of its repository on this machine has it in
  its map, else by its id, because a record holds only ids. The team's own repository is not drawn. Lines join what
  [a link](#what-a-link-is) joins. A retired concept is not drawn (**Ontology** lists it). Search finds what is loaded; nothing here changes a store.
- **Board**: the lanes with their counts, the chips (`maybe N`, `stalled`, `pinned by …`, `PR #88`), the Unplanned
  sessions, for every repository in the team's scope. Drag a card to a lane to pin it, or open the card and use
  **Move to** with the keyboard; **Unpin** takes the pin back.
- **Triage**: the proposals with their reasons and the proposer's accuracy line.
- **Directives**: open one as text, mute it, allow a held one; a lead's **New directive** form.
- **Ontology**: the concepts with their status, lock and how many sessions name them; a lead approves proposals and
  topics, renames, merges, retires, restores (the undo of a retire and of a merge) and locks; anyone proposes. A rename
  or a merge leaves the old word as **another name** of the concept, and what says that word is linked to it: the list
  shows them (`also Order, Hold`), and a lead takes one away with **Other names** (`/ontology unalias <concept> <name>`,
  `hae team ontology unalias`). A lock
  is a mark that says a concept is settled; it stops nobody. The agent cannot edit any concept, locked or not.

A person's name anywhere opens their page in place (Esc goes back): their repositories, cards, files and decisions, up
to 200 of each.

## Limits

- The team repository must be made, empty, on the forge first; Haecceity does not create it.
- A team started with `/team start` is scoped to the repository it was started from; other repositories join with
  `hae team roster scope add`.
- The people of the history are names as git has them: two spellings of one person are two rows unless the
  repository's `.mailmap` folds them; bots are listed like people; a shallow clone shows only its own commits.
- Git names and forge logins are not matched to each other.
- GitHub lists a repository's collaborators only to people with push access; `/team people --forge` then says so.
- Starting a team cannot be undone from Haecceity: the commit stays in the team repository's history.
- A display name is the login when joining with `/team join` (`hae team join --name` sets another).
- Reading the plan to its end before confirming is the page's and the terminal's rule; the engine checks the plan's
  hash and the host the connection, as for `/config set`.

- In a project that is a sub-folder of its repository, a teammate's record is not found from your files: its paths
  are the project's, not the repository's.
- A card last updated more than 90 days ago keeps the 300 characters of text an older Haecceity stored, until something
  changes on it.
- One team per person; GitHub and Gitea (1.23 or newer); not Forgejo with the browser sign-in, not GitLab.
- The board reads issues and pull requests updated in the last 90 days on its first poll, then what changed since. An
  older issue can still be linked and pinned by its number; it has no title until something changes on it.
- `Closes owner/other#42`, an issue of another repository, does not join the pull request to that card.
- A commit made on a branch that `hae` never read (no knowledge build while it was checked out) is not in the record.
- A chat that waits to be published cannot be dismissed; it stays in `/team` until it is published.
- A team repository on a GitHub Enterprise host on a private network cannot be used: `allow_private` is for
  `kind: "gitea"` only, and a GitHub Enterprise name that resolves to a private address is now refused.
- With a proxy variable set, a public forge host's address is checked before each request but the connection is not
  pinned (the proxy resolves it again).
- The team clone's git resolves the forge's name itself: its address is not checked or pinned. For a host with
  `allow_private` it connects directly; otherwise it uses your proxy settings. It follows no redirect, and with
  `ca_file` it trusts that root only.
- A forge's error text is shown only when it is short and does not hold your token in plain, percent, entity or
  punctuation-split spellings; a token spelt otherwise (base64, hex, reversed) can still be shown.
- `hae team init`, `join` and `push` show git's own error line, which can hold the forge's words (`remote error: …`).
- A forge's key list is read up to 1 MiB a page and 100 keys, but the signing keys of a team are read for each login
  without a deadline, so a slow forge can hold a sync.
- A Gitea on a sub-path, a Gitea reached by an IPv6 literal, and a server's own self-signed certificate as `ca_file`
  are not supported.
- A Gitea sign-in can write every repository the account can (Gitea has no narrower scope that can push): use a
  dedicated account to limit it.
- Board fields are not written to the forge; cards mirror the forge one way.
- The proposer uses no model; its accuracy is the line in Triage.
- An excerpt of a chat (level 3) is off until you choose Notes and excerpts in **Sharing from a chat**; `/knowledge forget` withdraws a piece only when the chat's work record was published (a piece shared from a chat whose record you did not publish names no chat: `/team withdraw <id>`).
- A withdrawn piece, like a withdrawn record, stays in the team repository's git history and in every clone already
  made. A teammate on an older Haecceity does not see pieces.
- `/team share --about` names files of the project folder; in a project that is a sub-folder of its repository the
  paths are the project's, not the repository's.
