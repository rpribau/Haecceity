# Teams (experimental)

A team shares what its members' sessions **worked on**, not what was said in them: which repository, branch, files,
symbols and commits a session touched, the card it was about, and the labels the agent named. Everything travels
through one git repository on the team's forge (GitHub in 0.3.0); there is no Haecceity server. Every member gets the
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
it would leave; `/team publish` (or **Publish it** in the web UI's Team place) sends it. A web chat ends when you start
a new chat or switch to another one (the last tab on it leaves).

**A work record holds exactly this:**

| Field | What it is |
|---|---|
| your account | `acct:github.com/<login>`, and the fingerprint of the key that signed it |
| the day | the session's date, and the hour the record was built; no start time, end time or duration |
| the session's title | up to 100 characters, scrubbed of secrets |
| a reference | 16 hex characters only you can match to your session; never the session id |
| the last verdict | `checked`, `verified`, … or nothing |
| the repository | its remote (`github.com/acme/billing`), the branch, its base and the head commit |
| touched files | up to 200 repository-relative paths, each with `edited`, `created`, `deleted` or `read`, and the names of the symbols touched |
| commits | the ids of this session's commits on the branch (up to 50) |
| cards | the issue or pull request the session is linked to, and how (branch name, confirmed by you, or proposed) |
| concepts and labels | the team's concepts the session matched, and the labels the agent named (topics, decisions) |
| note texts | **only** if you set `team.level: "notes"`: up to 300 characters per decision, scrubbed. The default level, `work`, sends labels only |

**Never, by construction** (the builder cannot read them): your prompts, the agent's answers, tool output, file
contents, absolute paths, paths outside the repository or ones the knowledge walk refuses, environment values, token
counts, usage, the number of turns, start or end times, machine or host names, the model, the provider, and the
session id. A record with anything that looks like a credential is **not published**: `/team publish` shows the line
that stopped it. Paths matching `team.redact` (by default `.env*`, `*secret*`, `*credential*`, `id_*`, `*.pem`,
`*.key`) are removed before it is built; `team.redact_labels` removes words from titles and labels.

**Also leaves**, when you act: a pin or a link you make on the board (a signed line in your own file), a concept you
propose, and, if you are a lead, the directives, vocabulary and roster you write. A `/card close` or `/card comment`
goes to the forge, as you typed it: only to the forge and repository the card belongs to (a card of a project on
`gitlab.com` is never written through your GitHub sign-in); a host Haecceity has no adapter for answers "unsupported"
and nothing is queued.

**Who reads it:** everyone the forge lets read the team repository, exactly as the forge grants it. A lead sees the
same records as anyone else. No conversation text is in the repository, so no role can read one.

**What cannot be taken back:**

- `/team withdraw <record>` makes every member's Haecceity forget it, but the file stays in the repository's git
  history, as any committed file does. You withdraw your own records; a lead withdraws any record, a directive
  included. Deleting a file from the repository by hand withdraws nothing: every Haecceity keeps reading its last
  version, and a withdrawn record stays withdrawn even if its old file is committed again.
- git stamps every commit with your clock. If the hour you publish matters to you, answer the ask later: a record
  waits (`/team` lists it) until you do.
- A person who leaves the team keeps their clone and everything in it. Removing their access on the forge stops what
  comes next, not what they already have.

**Settings only you can change** (your own `~/.config/hae/hae.jsonc`; a project's config cannot set any
`team.*` or `forge.*` key): `team.publish` (`ask`, `auto`, `off`; `auto` is shown in red in `/team` and the web UI),
`team.level`, `team.redact`, `team.redact_labels`. A lead cannot raise your level or change your redaction.

**Never published:** `hae run`, `--auto` runs and subagents build no record. `hae team publish --session
<id>` is the explicit way from a shell; it shows the record and asks unless `--yes`.

## Signing in and joining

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

3. Set the team in your own config (`~/.config/hae/hae.jsonc`; `init` prints the line):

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

## Roles

| Role | From GitHub's permission on the team repository | May |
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

`/kanban` (or the web UI's **Team › Board**) shows the issues and pull requests of the team's repositories in five
lanes. Cards move by themselves; the first rule that applies wins:

1. **Done** when the forge says the issue is closed or the pull request merged.
2. A **lead's pin** (`/card pin 42 next`, or drag on the web board), until the forge reaches a later stage.
3. A **member's pin**, the same way; a lead's pin beats a member's, the card's assignee beats other members.
4. **Review** when an open pull request is linked to the card.
5. **Doing** when a linked branch had a commit or a session in the last `team.stalled_days` (7), or a session is
   confirmed on it.
6. **Next** only by a pin.
7. **Backlog** otherwise.

A card in Doing or Review with nothing new for 7 days is marked **stalled**. A pin to Done is the team's view, not a
forge close: the card says "done by a pin, still open" until the forge agrees.

**How a session gets its card:** naming the card in the branch (`feat/42-…`, `fix-42`, `issue-42`) links it with no
question. Otherwise, after the first turn, Haecceity may ask once, with one key. In the terminal it is the line above
the editor, `On card #42 "Invoice export timeout"?  [Enter] yes · [n] no card · [Esc] later`, answered while the
editor is empty; in the web UI it is a card at the end of the chat with **Yes, link this chat**, **No card** and
**Later** (Tab from the composer reaches it, and there Enter, `n` and Esc answer). **Yes** links the session
(confirmed, by you); **No card** stops the proposals for this session and keeps them out of its work record; **Later**
leaves the proposal a "maybe". Send another message instead and the question goes, leaving the line `On card #42 …?
/card 42 links this session`. `/card 42` links the current session at any time. A proposal nobody confirms stays a
dashed **maybe**
chip; it never moves a card and never becomes confirmed by time. Sessions with no card are listed under
**Unplanned** for their repository. A lead's **Triage** shows the open proposals grouped by repository and branch:
**Confirm** links every session of that branch, **Another card…** picks a different one, **No card** marks them.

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
- Not in unattended runs (`yolo`, `--auto`) unless you set `team.directives_unattended: true`.
- `/team show <id>` prints one; `/team mute <id>` hides one for you only.
- The web UI shows every directive as plain text, never as formatted or clickable content.

## Privacy

- The team store keeps no timing, usage or request counts per person. A person's page shows what they published:
  repositories, cards, files, decisions, and the day of their last record. Haecceity does not measure people.
- What you see of the team is computed on your machine from the team repository, in
  `<data_dir>/team/<team hash>/`. The agent's tools cannot write in that folder without asking you, in every mode,
  and never in an unattended run.
- Forge data (issues, pull requests, roles) is cached in `<data_dir>/forge-cache/` (0600) and fetched with
  conditional requests; offline, the last sync is shown and marked.

## In the web UI

The sidebar's **Team** appears when a team is configured (bare `/team` or `/kanban` opens it too). Its head says the
team, your role, the last sync (**Sync now**), records waiting for your answer, and withheld files with their reason.
Five views:

- **Map**: the knowledge explorer with the team's five concepts (People, Repositories, Cards, Concepts, Directives).
  A person opens to their repositories and cards, a repository to its branches, cards and people, a card to its
  sessions, branches and pull requests. Search finds what is loaded; nothing here changes a store.
- **Board**: the lanes with their counts, the chips (`maybe N`, `stalled`, `pinned by …`, `PR #88`), the Unplanned
  sessions. Drag a card to a lane to pin it, or open the card and use **Move to** with the keyboard.
- **Triage**: the proposals with their reasons and the proposer's accuracy line.
- **Directives**: open one as text, mute it, allow a held one; a lead's **New directive** form.
- **Ontology**: the concepts with their status, lock and how many sessions name them; a lead approves proposals and
  topics, renames, merges, retires and locks; anyone proposes.

A person's name anywhere opens their page in place (Esc goes back).

## Limits (0.3.0)

- One team per person; GitHub only (Gitea, Forgejo and GitLab in 0.3.1).
- The board reads issues and pull requests updated in the last 90 days on its first poll, then what changed since.
- A team repository on a GitHub Enterprise host on a private network cannot be used in 0.3.0.
- A forge host you configure is trusted by its name: its address is checked as written (a private or loopback
  address, or a reserved name, is refused) but the name is not resolved and checked first. A GitHub Enterprise name
  whose DNS answers a private or loopback address is sent your token (T48-017). Resolving, checking and pinning the
  address for every forge host comes with private-host support in 0.3.1.
- Board fields are not written to the forge; cards mirror the forge one way.
- The proposer uses no model; its accuracy is the line in Triage.
