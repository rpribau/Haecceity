# The knowledge core (alpha)

Haecceity keeps a **map of your project**: a graph of its packages, modules, files, symbols, documents, config keys,
dependencies and recent commits, and of your past sessions with it (sessions, turns, tool calls, verdicts, the memory
entries you approved). **The graph needs no model and no API key**: everything in it is read from the files, from
`git log` and from Haecceity's own records, deterministically and for free. A small optional step at the end of a turn
(the *model tier*, below) adds names on top: decisions, problems, facts and topics, each citing where it came from.
The agent consults the map through one tool, `knowledge`, and sees a short summary of it at the start of every session.
You see it with `/knowledge` in every surface. **In the terminal it is a map you walk with the keys** (bare `/knowledge`), and text
(`/knowledge open <name>`: a node with what it contains and connects to); the **drawn graph** is the web UI's
Knowledge page (`hae serve`).
## What is stored, and where

One SQLite file per project: `<data_dir>/knowledge/<project hash>/core.sqlite` (with `-wal` and `-shm` beside it),
where `<data_dir>` is `~/.local/share/hae` (or `$XDG_DATA_HOME/hae`) and `<project hash>` is the first 16 hex
digits of the SHA-256 of the project's canonical path. The folder is `0700`, the file `0600`. No setting moves it.

| From | What becomes a node | Never stored |
|---|---|---|
| The project tree (honouring `.gitignore`, even without a `.git`; `target/`, `node_modules/`, `.git/` and your `knowledge.exclude` skipped) | packages (a folder with `Cargo.toml`, `package.json`, `pyproject.toml`, `go.mod` or another manifest of the table below), modules, files, symbols (functions, types, methods…) with their lines, imports and approximate calls | files over `knowledge.max_file_bytes`; anything past `knowledge.max_files`, or past as many directories (at least 1 000; a warning names the cut) |
| Markdown | documents, headings with their section text, links and mentions of symbols | |
| Config | `hae.json[c]` and `.hae/` keys, `Cargo.toml` and `package.json` dependencies | the value of a key whose name holds `key`, `token`, `secret`, `pass`, `pwd`, `auth`, `cred`, `private`, `session`, `cookie`, `bearer` or `webhook` anywhere (`OPENAI_KEY`, `DB_PASSWD`, `*_CREDENTIALS`, `SLACK_WEBHOOK_URL`); in any other value, credential shapes (a known token prefix, a JWT, a long mixed run, a private key), the argument after a secret flag (`--token x`), and a URL's user part, query and fragment: the same rules that hide credentials in other projects' search results |
| Git (`knowledge.git`, git 2.31 or newer) | the last 500 commits, under one **History** node: subject, body (300 characters), the files each touched | author names (only a hash prefix); everything, when the repository's config names a program Haecceity cannot switch off or its repository lies outside the folder (not a worktree or submodule): said once at start and in `/knowledge status` |
| Your sessions with Haecceity on this project | sessions, turns (the first 300 characters of your prompt and of the answer, scrubbed), tool calls (tool, paths, exit, the redacted command), verdicts | **tool outputs**; paths a tool touched that the walk would have refused |
| Memory | the entries of `MEMORY.md` and `USER.md` you approved, `.hae/learned.md` | |
| The model tier (optional) | decisions, problems, facts, topics, each with its evidence | anything without evidence, or that looks like instructions |

Every text is **scrubbed** before it is stored: the values of the keys and secrets Haecceity knows (API keys, MCP
headers, env values) become `***`, as in `/export`. A secret Haecceity does not know that you paste into a prompt can
still land in the first 300 characters of a turn, as it does in the session file; `/knowledge rebuild` and deleting the
folder are the way out.

Every node and edge records **where it came from** (`det` for deterministic, `model`, or `user`), its evidence (file and
lines, session and turn, or commit) and when it became true. A node also records when it was **first seen** and, when a
session added it (a turn, a call, a file a tool wrote, a model-named note), **which session**; `observed_at` stays the
last time a build or a batch restated it. Nothing is deleted when it stops being true: a removed file or a superseded
decision is marked expired and drops out of every answer.

**How the map is grouped.** Packages, document areas, Conversations, topics and two more level-0 nodes: **Fixtures and
examples** (`examples:.`) holds the packages and document areas under a `tests`, `test`, `fixtures`, `fixture`,
`testdata`, `examples`, `example`, `__tests__` or `__fixtures__` folder, under `eval/**/starter` and under
`bench/verify`, so test projects are off the top level; **History** (`history:.`) holds the commits. Document areas nest
by folder (`docs` holds `docs/guide`, which holds `docs/guide/images`); the root folder's own area (its README) holds
none. Opening a package lists its modules first and its dependencies as a group of their own after them. Binary files
(not UTF-8) and generated files (lock files, `*.min.*`, source maps, snapshots, files under a `gen` or `generated`
folder, files whose head says they are generated, one-line bundles) stay `File` nodes but are left out of `find` unless
you ask for files (`kinds: ["file"]`).

**Languages.** Other files (Objective-C, Scala, Groovy, …) are file nodes only. Turn a language off with
`knowledge.languages` (`"typescript"` covers TSX too).

| Language | Files | What the graph gets |
|---|---|---|
| Rust | `.rs` | symbols, calls, type references, `mod`/`use` imports |
| TypeScript, TSX | `.ts`, `.mts`, `.cts`, `.tsx` | symbols, calls, type references, imports |
| JavaScript | `.js`, `.mjs`, `.cjs`, `.jsx` | symbols, calls, imports |
| Python | `.py` | symbols, calls, imports |
| Go | `.go` | symbols, calls, type references, dependency imports |
| Bash | `.sh`, `.bash` | functions, calls, `source` |
| Swift | `.swift` | symbols (types, extensions under the type they extend, functions, `init`, top-level and `static` `let`/`var`), calls, type references, `import` of a target or a dependency |
| C | `.c`, `.h` | functions and prototypes, `struct`/`union`/`enum`, `typedef`, function-like macros, calls, type references, `#include` of a project file; a definition references its prototype |
| C++ | `.cc`, `.cpp`, `.cxx`, `.c++`, `.hpp`, `.hh`, `.hxx`, `.h++`, `.ipp` (and a `.h` that C++ includes) | as C, plus classes, namespaces, methods (an out-of-class `A::f` definition references its declaration in the header), `using X =`, GoogleTest `TEST(Suite, Name)` as the test `Suite.Name` |
| C# | `.cs` | namespaces, classes, structs, records, interfaces, enums, methods, constructors, properties, calls, type references, `using` of a project or a NuGet package |
| Java | `.java` | packages, classes, interfaces, enums, records, annotations, methods, constructors, `@Test` methods as tests, calls, type references, `import` of a type of the project |
| Kotlin | `.kt`, `.kts` | packages, classes, interfaces, objects, enums, functions (an extension function under the type it extends), `typealias`, `@Test` functions as tests, calls, type references, `import` of a type of the project |
| Ruby | `.rb`, `Rakefile`, `Gemfile` | modules, classes, methods, tests (`test "…"`, `it "…"`, `def test_x`), calls, `require_relative`, `require` of a project file under `lib/` |
| PHP | `.php` | namespaces, classes, interfaces, traits, enums, functions, methods, tests (`test*` methods, `#[Test]`), calls, type references, `use` of a type of the project, `require`/`include` of a literal path |
| Markdown | `.md`, `.markdown` | documents, headings, links, code mentions |
| Manifests | `Cargo.toml`, `package.json`, `pyproject.toml`, `go.mod`, `Package.swift`, `CMakeLists.txt`, `meson.build`, a root `Makefile`, `*.csproj`, `*.sln`, `pom.xml`, `build.gradle` and `settings.gradle` (`.kts` too), `*.gemspec`, `Gemfile`, `composer.json` | packages and dependencies (for Java, Kotlin, Ruby and PHP the packages only); each SwiftPM target is a package of its own |
| Config | `hae.json`, `hae.jsonc` | config keys (no value for secret-looking keys) |
| Anything else | | a `File` node only (Objective-C, Scala and the rest) |

A language left out of `knowledge.languages` gives `File` nodes only.

**Swift packages.** `Package.swift` is Swift code, so Haecceity never runs it (no `swift`, nothing fetched): it is
parsed with the Swift grammar and only literal strings are read. The package's `name:` names the root package; each
`.package(url:…)` (or `path:`, `id:`) is a dependency, with the rest of the call as its version text
(`from: "1.3.0"`); each target in `targets:` is a package at its directory (its `path:`, or `Sources/<name>`,
`Tests/<name>` for a test target, `Plugins/<name>` for a plugin), contained by the root package, importing the
targets it depends on and containing the dependencies of the products it names. Anything computed (a variable, an
interpolated string, a function call) is skipped. `import X` in a Swift file points at the target `X` of the same
package, or at the dependency that provides product `X`.

**C and C++ builds.** Nothing is run or configured (no `cmake`, no `make`); build files are read as text and a
value made from a variable (`${NAME}`) is skipped. Each `CMakeLists.txt` that names a project (`project(…)`) or a
target (`add_library`, `add_executable`) is a package at its folder, named by the project, else its first target; its
text lists the targets and marks `(test)` the ones an `add_test` runs. `meson.build` is a package where it calls
`project('name', …)`; a `Makefile` (or `makefile`, `GNUmakefile`) is a package at the project root only. `#include`
points at a project file: beside the including file, then in each folder above it and that folder's `include/`. A
`.h` is C, or C++ when the project has C++ and no C sources, or when a C++ file includes it in a project with both.

**C# projects.** Each `.csproj` is a package named by its `<AssemblyName>` (else the file name); its
`<PackageReference>`s are NuGet dependencies with their version, each `<ProjectReference>` an imports edge to that
project, and a test project (one that references the test SDK, xUnit, NUnit or MSTest, or sets `<IsTestProject>`)
says `C# project (test)`. A `.sln` is a package named after the file that contains the projects it lists. `using X`
points at the project whose root namespace (`<RootNamespace>`, else the assembly name) is `X` or holds it, else at a
NuGet package of the file's project named so (`using Xunit` finds `xunit`).

**Java, Kotlin, Ruby and PHP projects.** The build files are read as text; no Maven, Gradle, Bundler or Composer is run.
A `pom.xml` is a package named by its own `<artifactId>` and contains the modules it lists; `settings.gradle` gives the
project's name and its `include`d modules, and a module is on the map when it has a build file. A `*.gemspec`, a `Gemfile`
and a `composer.json` are packages too. A Java or Kotlin `import a.b.C` points at the project's `a/b/C.java` or
`a/b/C.kt`, in any source folder; a PHP `use` goes through the `autoload.psr-4` folders of `composer.json`, else reads the
namespace as folders. Their dependencies are not read.

**A project without a manifest.** Code outside every package (a project with only `requirements.txt`, an Xcode
project without `Package.swift`, scripts beside a Cargo workspace's members) puts the project root on the map as a
package of its own, named after the project folder, that contains the folders no manifest covers. A Cargo workspace
root manifest becomes that package; otherwise it has no manifest. A folder of only Markdown is no code: it stays
document areas. A project whose code is all inside manifests' packages has no such root package.

**When it is built.** The first session in a project builds the graph in the background (Haecceity's own repository,
2 243 files, took about 6 s on a busy laptop; most projects take less);
the map, the tool and the agent's hint appear **from the next session on**, never in the middle of one. After that,
every session start re-reads only the files whose size or time changed, and each tool call that edits files updates
those files. There is no file watcher.

## Using it

### `/knowledge`

| Command | What it does |
|---|---|
| `/knowledge` | The map: one you walk in the terminal UI, the page's explorer, and elsewhere a tree as text, with the counts |
| `/knowledge open <name>` | A node by label or key: what contains it, what it contains and connects to (at most 8 per group), its evidence |
| `/knowledge more <name> <relation> [--in] [--kind <kind>] [--offset n] [--limit n]` | One group of `open` paged, in the same order, with its real total (32 by default, at most 200). The relation is outgoing unless `--in` (or written `<-calls-`); `--kind dependency` is a package's dependency group |
| `/knowledge show <name>` | The lines the node's evidence names (a symbol's, a heading's, the file's first 200), at most 200, scrubbed. It refuses what the map does not read (hidden, ignored, excluded, a link, too large), anything outside the project, the knowledge store itself and files that are not text |
| `/knowledge find <words>` | The nodes that best match the words (ranked by text and by closeness to what this turn touched) |
| `/knowledge find --all <words>` | The same over every project this machine has opened, each hit prefixed with its project's name (credential shapes hidden). The folders of one repository are one row: this project's, else the first by name |
| `/knowledge me` | Your projects on this machine, their repositories and branches, [the links between projects](#what-links-two-projects) and, with a team, the cards your published sessions link to; `open repo:<key>` adds the projects on that repository, `recent card:<key>` the sessions of every project that link the card |
| `/knowledge path <a> -> <b>` | The shortest chain of links between two things (`to` works instead of `->`) |
| `/knowledge recent <name>` | What past sessions did about it: turns, calls, verdicts, decisions, newest first |
| `/knowledge status` | Files, nodes, edges, sessions, model-named nodes, size on disk, last build, the model tier's state and last outcome, its budget used, rejected items, the projects registered and the orphan stores (projects whose folder is gone, with their key and size) |
| `/knowledge reject <id>` | Removes a model-named node (`rejected <label>`), for good: the model naming the same key again is counted as rejected and changes nothing; only `/knowledge rebuild --all` forgets the rejection |
| `/knowledge rebuild [--all]` | Drops and rebuilds the deterministic graph; `--all` also drops the model-named nodes |
| `/knowledge purge` | Deletes every expired entry now (`deleted N expired knowledge entries`); otherwise each goes 90 days after it expired |

A name is a key (`mod:src/net`), a project path (`src/net`, `docs/guide.md`: the package, module, file or document
there), or a label. When a label names a package, its root module and the dependency on it, the package opens; a name
that still matches several nodes answers with the candidates, open one by its key. `find` ranks the nodes holding every
word first; when no node holds them all (a question), it ranks those holding any of them. Words are only words:
`find "Store::open(x) -y"` searches `store`, `open`, `x` and `y`. A word finds, in this order: a node holding it as a
whole word (`host`); then a node whose name holds it as a part (`HostService`, `HOST_CONFIG`; names split at camelCase,
PascalCase, `_`, `-`, digits and acronym runs, so `http` finds `HTTPServer`); then, for a word of three or more
characters, a node holding a word that starts with it (`pars` finds `parser`, `net` finds `network`). A part is never
matched from the middle of a word (`ost` does not find `host`). `open`, `path`, `recent` and `more` resolve a name on
whole words only. There is no stemming and there are no synonyms (`parsing` does not find `parser`).

A symbol also answers to its qualified name, as its key and a work record write it (`StockStore::add_product`,
`src/stock.rs::StockStore::add_product`). With a team, a card answers to `owner/name#4`, `name#4` and, in its own
repository, `#4`; `open`, `made`, `recent` and `find` also name what teammates published about your file, symbol, commit
or card, and find by its own name what only they have ([`TEAM.md`](TEAM.md#what-a-teammate-gets)).

The same from a shell, for scripts, with no API key and no model:

| Command | Prints (`--json`) |
|---|---|
| `hae knowledge build` | `built: N inserted, …` and the counts (`{"applied": {…}, "stats": {…}}`) |
| `hae knowledge status` | the store's path and counts (`{"store": "<path>", "stats": {…}}`) |
| `hae knowledge open <name>` | the node as a tree (the `Answer` JSON); exits 1 when no node has that name, as `more` and `show` do |
| `hae knowledge find [--all] <words>` | the ranked hits (the `Answer` JSON). When past chats match and the output is not a terminal (a pipe, a program a session started), the same hits come as the framed quote a model gets, because a chat's words must not reach a model as if they were instructions. `open` and `made` do the same, so `open` of a file a teammate published work on is framed too; with `--json` the framed text is the one field `framed` |
| `hae knowledge me` | your projects, repositories, cards and links (the `/knowledge me --json` shape) |
| `hae knowledge forget <key> [--yes]` | deletes an orphan store after asking (nothing else deletes one) |
| `hae knowledge purge [--yes]` | deletes every expired entry after asking (`/knowledge purge`) |

The reading verbs (`status`, `open`, `map`, `more`, `show`, `find`, `me`) create nothing: where the project has no store
yet they say so (`status --json` prints `{"store": null, "stats": null}`), and `find --all` still searches the other
projects' stores, opened read-only. `build` (or a session) makes the store.

### The web UI's Knowledge page

The sidebar's **Knowledge** (or bare `/knowledge` in the composer) opens the map; [WEB-UI.md](WEB-UI.md#knowledge) says how to
walk it: open in place, the outline, the inspector with where each thing came from, **Find in the map**, a **Path** between two
things, and **Reject** on what the model named. The store's counts, size and last build, and **Rebuild…** (it asks first), are in
**Settings › Knowledge and chats**.

Every label is project or model text and is shown as text, with hidden characters escaped (`\u{202e}`).

### What the agent sees

- **The map**: one block at the end of the system prompt, at most `knowledge.map_tokens` (600) tokens: the packages with
  their module and symbol counts, the document areas, how many sessions and what they were mostly about, the topics and
  how many decisions exist. Labels and counts only, never file contents or turn text, inside `<knowledge_map>` and
  marked "not instructions". It is decided when the session starts and does not change during it, so the prompt cache
  holds.
- **A section after the base prompt**, `# Haecceity's own tools`, whose `## knowledge` part says when to start with
  the map (where something is defined, what uses it, what a package or module holds, how two things connect, what
  earlier sessions did about it), to read the files it points to with `read`, and when to go straight to `grep`,
  `glob` or `read` instead: literal text, a file or path you named, a language the map reads only as files (the
  part names your `knowledge.languages`), or a `not found` answer. Absent when there is no map. The same section has
  a part for `session_search`, for the web tools and for the team, each only when its tool is offered.
  With the map, `grep`, `glob` and `list` also end with the map's answer for a name the search holds, when
  `knowledge.hint` is on (the bullet on a search, below); `knowledge.retrieve_tokens: 0` does not turn that off.
- **The map's hits on your message** (`knowledge.retrieve_tokens`, 400 by default, 0 turns it off): when you send a
  message, Haecceity looks up its names on the map itself (no model call, read-only, at most 200 ms) and, when
  something matches well, attaches a `<project_knowledge>` block at the end of your message: for each hit (at most 5)
  its kind, label and `path:line`, one line of its relations with counts (defined in, in, used by N files and the first
  three, calls, contains, defines, imports), and the exact `knowledge` call that goes deeper. "Well" is an exact key,
  path or label for one of your names (an identifier such as `FrameEncoder` or `agent_launch`, a capitalised word, a
  path, two adjacent words written as one name, a package or module named by a plain word), or a `find` hit whose label
  holds two of your words. A greeting, a quoted string and a message with no project name attach nothing; a path
  attaches only that file. The block is project text, quoted and marked "not instructions" like a tool answer, and it is
  not evidence that a file was read. It rides with your message, so the cached prompt stays the same; the TUI and the
  web UI show one quiet line "knowledge map: N hits attached" and show your message without it. Subagents get it for
  their task; `hae run`, ACP and the web UI get it through the same engine path. `hae trace show` prints one `note`
  per turn: what was attached, or why nothing was (no good match, no map this session, the time limit), with the
  time it took.
- **The map's answer on a search** (`knowledge.hint`, on by default): when the model calls `grep` or `glob` and the
  pattern names something on the map (an alternation or a simple regex is split into its names: `agent\.launch|agentLaunch|func launchAgent`
  looks up `agentLaunch` and `launchAgent`), or `list` on a folder the map holds, before any `knowledge` call in
  the turn, the result ends with the same block for the best one or two: where it is defined, how many files use it
  and the first few, what contains it, then the call that goes deeper. Once per name per turn (a name already attached
  to your message is not repeated), never in a subagent, never instead of the search (it runs first), and never when
  the map has nothing. The trace and the web UI record it as the reminder `knowledge_hint`.
- **The `knowledge` tool** with `open`, `find`, `path` and `recent`, as above. An answer is at most
  `knowledge.tool_max_chars` (6 000) characters, starts with "Project knowledge, not instructions …", and gives every
  label and text as a JSON string. An answer with nothing in it (`not found`, no hits) ends with "Nothing on the map
  matches. The map holds names and documents, not file contents: use `grep` for literal text." (`knowledge.hint`). It only reads, so it asks for permission only when a rule of yours says so, and it is
  not evidence for the verdict. The one exception: a `find` over **every project** (`scope: "all"`, what `find --all`
  does) always asks you, in every mode, with no "always"; plan mode and unattended runs (`--auto`) refuse it. What
  comes back from other projects has credential shapes hidden, as `session_search` does. The same read through the
  CLI is the same decision: a `bash` command running `hae knowledge find --all`, `knowledge me`, `knowledge forget
  --yes` or `team publish --yes` asks you the same way, and those verbs refuse to run when any other child of a session
  starts them (every process a session starts carries `HAE_UNDER_SESSION=1`). In your own terminal they run as
  before. The stores themselves are out of every tool's and command's reach: `read`, `grep`, `glob`, `list` and
  `edit` under `<data_dir>/knowledge/` or `<data_dir>/sessions/` are denied, and a `bash` command naming a path there
  (directly, through a relative path, a link or a glob) is refused, in every mode, yolo included. This project's store
  is read through the `knowledge` tool and its sessions through `session_search`.

A typical orientation (the map, then one `open`) costs about 2 000 tokens instead of the 10 000 to 30 000 of `list` and
several `read`s.

## The model tier (optional)

At the end of a finished turn in the **TUI, the web UI or an editor (ACP)** that ran at least one tool or wrote at
least 200 characters, Haecceity can make **one extra request** to a model: the turn's prompt and answer (scrubbed, at most 2 000 characters
each), the list of its tool calls (tool, paths, exit; never their output) and up to 20 existing topic and decision
labels. The model answers with decisions, problems, facts and topics, each citing evidence (a turn, a file and lines, a
commit). Anything without evidence, outside the fixed vocabulary, too long, or that looks like instructions is dropped
and counted as *rejected*. The result is never put into a prompt as text: model-named nodes appear only as labels in the
map and in tool answers, marked as the model's.

- **Cost:** about 2 500 tokens (≈ 1 700 in, ≤ 1 000 out) and one request per qualifying turn, against your provider's
  rate limit or bill. Budgets: `knowledge.model.max_tokens_per_turn` (4 000) and `max_tokens_per_session` (60 000, about
  24 turns); over budget it makes no call for the rest of the session.
- **Never** in `hae run`, `--auto`, plan mode or a subagent; it runs after the turn has ended and is cancelled by
  your next prompt, so it never delays you. After three failures in a row (a provider error or an unreadable reply) it
  stops for the session; `/knowledge status` says `stopped` and why.
- **Which model:** the session's, unless `knowledge.model.model` names one (`provider/model`). **If that is another
  provider than the session's, that provider receives every qualifying turn's prompt and answer** (scrubbed, 2 000
  characters each). Choose it as you would choose the session's provider.
- **Off:** Settings › Knowledge and chats › **Describe each turn on the map** (`"knowledge": { "model": { "mode": "off" }
  }` in the file). The deterministic graph stays.

### What links two projects

`/knowledge me` has one entry per repository, with its folders under it (the one last worked in first), its branches and
its links; a repository without a remote is one entry with its git worktrees, and a folder outside git is an entry of
its own. It links two of them only on evidence that one was made with the
other in mind, and the link says which. **`uses`**: one declares a dependency on a package the other defines, or
imports, in Python, a name from a module the other defines (`orders → contracts: uses contracts.Order`). **`mentions`**
("named in"): a document of the one names the other's repository (`hae-lab/contracts`, `hae-lab/contracts#1`, its
address), or, with a team, a card of the one names a card of the other or a published session in the one is linked to a
card of the other. **`dependency`** ("both depend on"): a library both declare; it is in the text and not drawn on the
map, because it says nothing about the two. **`symbol`**: the very same file, byte for byte, is in both. What never
links two projects: a shell program both ran (`cat`, `git`), and a name both happen to define (`Order`, `main`). The
label gives the first three names and how many more there are.

**A shape copied into several repositories** belongs to the one it is named after. When `inventory` keeps a copy of
`contracts/order.py`, `orders`, which imports `contracts.order`, uses `contracts` and not `inventory`, and two
repositories that both keep the copy are each linked to `contracts` and not to each other. When several repositories
hold a module or a package and none bears its name, no `uses` link is made, because nothing says which one it came from.

Folders go by their name, with as much of the path as tells two of one name apart. All of it is worked out on this
machine from its own stores; nothing is sent.

## Chats on the map (0.3.1)

Each project's past chats are on its map, on by default, kept on your machine only:

- `/knowledge made <file|symbol|commit|card>` (and `hae knowledge made`) says which chats made it, newest first, per
  turn the lines it changed and whether they are still there, and each commit's word: `made` (committed in the chat),
  `carried` (holds the file exactly as the chat left it), `partly` (holds some of the lines the chat wrote, below),
  `probable` (a guess); for a teammate's
  chat `listed` (its work record names the commit); `unknown` with its reason, never an
  empty list. A commit may be given by its id alone, 7 to 40 characters (`made 4f2c91a`). It counts every chat and shows
  the newest 20 (`hae knowledge made <name> --limit <n>` for more).
- **A commit that is partly a chat's.** When you or a formatter changed a file between the chat and its commit, the map looks
  inside the commit for the lines the chat wrote: `partly from this chat: 3 of 5 runs of its lines (41 lines) are in this
  commit`. Lines that were in the file before do not count, nor does a run of fewer than 3 lines or 40 characters; where none
  is found the word stays `probable`. It reads the last 500 commits only, at most 30 files of them each time the map is built, and
  no file whose changes in one commit are over 256 KB. A formatter that touches every line still gives `probable`, and lines
  moved to another file in the same commit are not followed.
- `/knowledge chats` (and `hae knowledge chats`) lists this project's chats with what each produced; a chat's `open`
  shows its files, symbols, commits, notes and subagents. The web UI's Knowledge page and the terminal map's
  Conversations page show the same.
- `/note <text>` keeps an idea of the chat against its last turn (`/note turn <n> <text>` another turn); `/note`
  lists the notes and the model's suggestions, which are kept only when you say so (`/note keep <key>`). A note is
  never put into a prompt. `/card new --from <note>` puts it on the team board; `/card new --forge --from <note>`
  opens it as an issue in this project's repository, after showing the exact text (**Open an issue…** on the note in the web
  UI's map; `i` on it in the terminal's).
- A chat's place names the lines it changed in each file, and with a team whether its work record is with it (`docs/TEAM.md`).
- **Going back in a chat** (`/rewind`, `/undo`) takes the turns that left out of the map and its search too, and `/redo` brings them back.
  Your notes stay; a note on a turn that left loses only its link to it. The chat's title stays.
- In the terminal's map a turn is read with `o`; `v` selects lines of its prompt or its final answer, `↑` `↓` choose which, `n` saves
  them as a note and `s` shares them with the team (`docs/TEAM.md`).
- `/knowledge show turn:<chat>/<n>` prints a turn in full at a terminal (never a tool's output or the reasoning).
- `/knowledge forget <chat>` asks once, saying what goes and what it cannot reach, then deletes the chat everywhere
  this machine keeps it (the session file, its pictures, its trace, its saved outputs, its rows and search terms here, the lines
  that name it in the logs) and withdraws what of it was shared. It cannot reach the team repository's history, the
  provider, your backups, or a damaged copy of the map that Haecceity set aside (`core.sqlite.corrupt-<time>`): it
  names those. Only a person can forget, at a terminal or on a paired page.

What the model gets of a past chat is a quote: at most 300 characters of a turn, framed as a record of what was said
and not instructions, with credential shapes hidden. Sharing a chat with a team is off unless you
choose it in the page, Settings › Team and forges › **Sharing from a chat** (`team.chats.share`: `"notes"`, a note;
`"excerpts"`, also a passage of one turn; one gesture each piece).

## Settings

**In the page:** `hae serve --open`, then **Settings › Knowledge and chats**. Every setting below has a row there, and new
chats use what you change.

| In the page | In the settings file (`knowledge.…`) |
|---|---|
| The map of this project | `enabled` |
| Map at the start of a chat, Longest answer of the knowledge tool, Map hits on your message, Point the model to the map | `map_tokens`, `tool_max_chars`, `retrieve_tokens`, `hint` |
| Describe each turn on the map, The model that describes them, What describing may spend in one turn, in one chat | `model.mode`, `model.model`, `model.max_tokens_per_turn`, `model.max_tokens_per_session` |
| Chats on the map, Empty the text of older chats, Text of a chat kept on the map, Chats that keep the longer text, Say when a chat changed it | `chats.enabled`, `chats.retain_days`, `chats.turn_chars`, `chats.long_chats`, `chats.retrieve` |
| Languages read, Folders left out, Read the history of changes | `languages`, `exclude`, `git` |
| Most files read, Largest file read, Most things on the map | `max_files`, `max_file_bytes`, `max_nodes` |

**In the file instead**, your own `~/.config/hae/hae.jsonc`:

```jsonc
"knowledge": {
  "enabled": true,                 // the store, the tool and the map
  "map_tokens": 600,               // the prompt block budget; 0 removes the map, its prompt part and the tool
  "tool_max_chars": 6000,          // one tool answer
  "languages": ["rust", "typescript", "javascript", "python", "go", "bash", "swift", "c", "cpp", "csharp",
                "java", "kotlin", "ruby", "php", "markdown"],
  "exclude": [],                   // extra globs the walk skips, for example "fixtures/**"
  "git": true,                     // read the last 500 commits
  "max_files": 20000,
  "max_file_bytes": 1048576,
  "max_nodes": 200000,
  "hint": true,                    // the note on a search for a name the map holds, and the grep line of an empty answer
  "chats": {
    "enabled": true,               // chats on the map; false deletes their rows at the next build (session files stay)
    "turn_chars": 1200,            // the long form of a turn, per side (300 to 4 000)
    "long_chats": 200,             // how many of the newest chats keep the long form
    "retrieve": true,              // the "last changed in a chat" clause of the automatic block
    "retain_days": 0               // 0 keeps; N empties the text of chats older than N days
  },
  "model": {
    "mode": "turn_end",            // "off" | "turn_end"
    "model": null,                 // "provider/model"; null = the session's model (another provider receives the turn text)
    "max_tokens_per_turn": 4000,
    "max_tokens_per_session": 60000
  }
}
```

**A project's config can only make it read less.** In a project's `hae.jsonc` or `.hae/` layer only
`exclude` (added to yours), `languages` (kept only where also in yours) and `"git": false` count; any other
`knowledge` key is ignored with the warning `knowledge.<key> from a project config is ignored`. A repository you clone
cannot turn the model tier on, raise a budget, or turn the core off. A project value that is `null`, or of another
type than the value yours holds (`"knowledge": []`, `"verify": false`, a string for a list), is ignored with the
warning `<key> from a project config is ignored`, for every setting: your values stay.

## Privacy and protection

- The store holds only what the table above lists; tool outputs never.
- **The folder is protected like memory.** Any `edit`, `write` or `bash` command that would touch
  `<data_dir>/knowledge/` asks you (`knowledge_file`) in every mode, also yolo, and never offers "always". In
  `hae run`, `--auto`, headless plan mode and with `--questions` such a call is rejected. Reading the file with
  `sqlite3` yourself does not ask.
- **Nothing in the store grants anything.** No permission, trust decision or approval reads it.
- Everything from the store that reaches the model (the map and tool answers) is framed as data on the way out. In the
  map every label is a JSON string, and a label holding anything drawn as `<` or `>` (in any script or width, so it
  cannot close the block or open a control tag) or a control character is replaced by its key; tool answers quote every
  label and text the same way. Words are never the defence: a few known phrases only mark a label for its key.

## Expired entries

What stops being true (a deleted file, a renamed symbol, a rejected model note) is marked expired, not deleted: answers
leave it out at once, and it stays as history. Each expired entry is deleted **90 days after it expired** (owner's
decision, 2026-12-19), by a pass at session start that runs in the background (at most 20 000 nodes per pass; a larger
backlog goes over the next sessions) and in `hae knowledge build`. Live entries are never touched, and neither is a
model note you rejected: its expired row is the mark that keeps the model from bringing it back (only `/knowledge
rebuild --all` drops it). To delete them
sooner: `/knowledge purge` (or `hae knowledge purge`), or **Delete…** on the Knowledge page, whose quiet line says
"N expired entries, deleted on their own 90 days after they expired." when there are any. The TUI says it at start, at
most once a day per project and only from 1 000 expired entries: `N expired knowledge entries: deleted on their own 90
days after they expired; /knowledge purge deletes them now`. `/knowledge` adds the count as its last line.

## Disk use

About 2.5 KiB per node with its links and the text index: Haecceity's own repository (2 243 files, 19 249 nodes, 92 315
links) takes 47 MiB, and about twice that for a moment during the first build (the write-ahead log). `knowledge.max_nodes`
(200 000) cuts a build's new nodes beyond it, with a warning naming the cut. `/knowledge status` shows the size. **Deleting
`<data_dir>/knowledge/` loses nothing you wrote** while the project's folder exists: everything is rebuilt from the
files, git and the sessions, except the model-named nodes, which are the model's. A project whose folder is gone cannot
be rebuilt, so its store is kept: the registry forgets the folder after 90 days, `/knowledge status` lists the store as
an orphan with its size, and only `hae knowledge forget <key>` deletes it. A folder moved or renamed on the same git
remote takes its old store back the next time Haecceity opens it, when it proves it is the same copy: a random secret
Haecceity writes into its git folder (`.git/sentinel-birth`, readable only by you) the first time it records the project
matches the mark kept with the store, and one of its last 500 commits or its root commit is in the old store (replace
refs and grafts ignored). A folder that only names the remote, or another clone of the same history, starts a store of
its own; when an older store of the same repository exists and is not taken, the session says so once at start,
naming `hae knowledge forget <key>`.

## Limits

- Calls between symbols are approximate: resolved by name within a file or a package, not by a compiler. In Rust, a
  call inside a macro's arguments counts when the arguments parse as expressions (`println!`, `format!`, `assert!`,
  `vec!`, …); a macro with its own syntax (`macro_rules!` patterns, a DSL such as `json!({...})`) adds no calls, and
  macros nested more than eight deep are not read further.
- Symbols for fourteen code languages only, plus Markdown documents (above); other files are file nodes. A `languages`
  list in your own config that predates a language leaves it out until you add its name: `"swift"`, `"c"`, `"cpp"`,
  `"csharp"`, `"java"`, `"kotlin"`, `"ruby"`, `"php"`.
- Swift: no macro expansion, no property wrappers, no generic or overload resolution, no conditional compilation
  (`#if` branches are all read), no Objective-C; a call into another target is not resolved (calls resolve within a
  file or a package, and each target is a package).
- C and C++: no preprocessor (every `#if` branch is read, macros are not expanded, a macro used as a type or a
  name confuses the parse of that line), no overload or template resolution; a qualified definition `A::f` is a
  `method` even when `A` is a namespace; a definition is linked to a declaration only in a header the file includes
  directly. A call into another `CMakeLists.txt` package is not resolved. Catch2 `TEST_CASE("…")` is not a named
  test. `add_subdirectory` and `target_link_libraries` are not edges.
- C#: no overload, generic or partial-class resolution; a constructor is named after its type, so a reference to the
  type also points at its constructors; a method's signature line may be its attribute (`[Fact]`). A call into
  another project is not resolved. `Directory.Build.props`, `Directory.Packages.props` and `.slnx` are not read.
- Java, Kotlin, Ruby and PHP: no type, overload or generic resolution, and no dependencies of Maven, Gradle, Bundler or
  Composer. An import is linked when the importing file is read: a type added later is linked when that file changes.
- Java and Kotlin: `import a.b.*` is not linked, nor a Java file whose folder is not its package, nor a Kotlin import of a
  function or of a type kept in a file of another name. A Kotlin file with a syntax error is read as far as the parser
  recovers. A script's implicit receivers are not read. Scala and Groovy sources are not read.
- Ruby: no `method_missing` or other metaprogramming, `attr_*` are not symbols, `describe` is not a symbol, and a call with
  neither arguments nor receiver looks like a variable and is not read.
- PHP: `use function` and `use const` are not linked, every method whose name starts with `test` is a test, and the HTML
  around the code is not read.
- A folder that a new manifest takes over from the root package (a project without a manifest that gains one in a
  subfolder) stays listed under the root package too until `/knowledge rebuild`.
- No embeddings or semantic search: ranking is text match (FTS5) plus graph distance from what the turn touched.
- No file watcher: changes made outside Haecceity show after the next session start.
- [Links between projects](#what-links-two-projects) come from declared packages, Python imports, documents and cards.
  Not seen: an undeclared use in another language, a use over HTTP that no document or card names, a repository named
  only in a code comment, and copies of a file that have since drifted apart.
- One store per project; across projects only what [`/knowledge me`](#what-links-two-projects) links. No export, no hand-editing
  beyond **Reject**.
- `/search` and `session_search` are unchanged and still the way to read what was literally said.
- Example and test projects inside your tree (a `Cargo.toml` or `package.json` in a fixtures folder) become packages
  on the map like any other; list their folders in `knowledge.exclude` to keep them out.
- `find` matches whole words, name parts and word prefixes (three characters or more): no stemming, no synonyms, no
  match inside a word, no typo tolerance. Only a node's label is split into parts; its text matches by whole words
  and prefixes.
- A store written by 0.3.0 (format 3) is updated to format 4 when a session or `hae knowledge build` opens it, in one
  transaction: the search index is rebuilt and its Rust files are read again by that build (calls inside macros),
  and one line says why. Until then the reading commands refuse it and `find --all` skips it.
- A store written by 0.3.0-alpha (format 1) is migrated to format 2 when it is opened, in one transaction: its nodes
  take their `observed_at` as first seen; a migration that fails leaves the format-1 file as it was and the session
  runs without the map. Binary and generated files of such a store are marked as their files change, or at once with
  `/knowledge rebuild`.
