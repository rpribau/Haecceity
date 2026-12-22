# Teams (experimental)

A team shares what its members' sessions **worked on**, not what was said in them: which repository, branch, files,
symbols and commits a session touched, the card it was about, and the labels the agent named. Everything travels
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

**Each person's config** (your own `~/.config/hae/hae.jsonc`; a project's `hae.jsonc` can never set `forge.*`, and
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
sent, with the sentence that names the key. With it, and only for `kind: "gitea"`, the host may be a reserved name,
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
never the answer. When git, not Haecceity, refuses the certificate, Haecceity says so and names `ca_file` (or
`git config --global http.https://<host>/.sslCAInfo <root.pem>`).

**Signing in.** `hae forge login <host>` opens your browser on the Gitea's own page
(`https://<host>/login/oauth/authorize?…`, also printed), you approve, and the browser comes back to a one-time
listener on `127.0.0.1` on a random port. On a machine without a browser (`--no-browser`, or over SSH) open the
printed address anywhere and paste the address the browser ends on back into the terminal. The token is stored as on
GitHub (`<data_dir>/forge-auth/<host>/<login>.json`, 0600, never printed); it lives one hour and is refreshed with the
refresh token as needed, also by the git of the team clone. Two processes never refresh at once (a lock file beside
it), so a Gitea that invalidates a used refresh token signs nobody out. Gitea has no device code flow in 0.3.1.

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

**Not supported on Gitea in 0.3.1:** a **Forgejo** with the browser sign-in (its OAuth tokens reach the whole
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

## Limits (0.3.1)

- One team per person; GitHub and Gitea (1.23 or newer); not Forgejo with the browser sign-in, not GitLab.
- The board reads issues and pull requests updated in the last 90 days on its first poll, then what changed since.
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
