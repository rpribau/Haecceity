# Haecceity Architecture

Haecceity, an agent harness in Rust (binary `hae`: TUI, headless `hae run`, MCP client, layered JSONC
config). It runs any model on any configured provider (PV0, PV1): built-ins `nvidia` (the default, NVIDIA API
`https://integrate.api.nvidia.com/v1`, `DEFAULT_BASE_URL` in `crates/hae-config/src/schema.rs`), `openrouter`,
`openai`, `ollama`, `lmstudio`, `vllm`, `llamacpp`, `custom` (OpenAI chat dialect) and `anthropic` (Messages dialect),
plus any `providers.<id>` you define; a model is named `provider/model` (§6 keys). Its baseline
behaviour is OpenCode 1.x (V1 tool names and parameters, permission semantics, config shape), with Nemotron-specific
changes made since from evals (`docs/eval/`) and benchmark runs.

Status: this document describes the code at commit `d8239b2` (2026-11-13). Every statement was checked against the
code at that commit; the original design text (commit `79d54ac`) is in git history. Section 9 lists what changed
since the original design. For a file-by-file map, see [`CODEBASE-MAP.md`](CODEBASE-MAP.md).

The research done before the code (OpenCode's behaviour, the Nemotron API, the Rust dependencies) is not published.

---

## 1. Crates and dependency graph

```
                 hae-protocol            (serde types only; no logic)
                /      |
     hae-config       |
        |   \          |
        |  hae-provider                  (protocol + config)
        |      |
        |  hae-tools                     (protocol + provider, for build_client)
        |      |
        |  hae-mcp                       (protocol + config + provider + tools)
         \     |
          hae-core                       (protocol, config, provider, tools, mcp, lsp, skills, knowledge)
               |
   hae-tui    |                          (protocol + config only; never depends on core)
        \      |
          hae  (binary)                  (all but hae-mcp and hae-lsp)

   hae-host                              (protocol, config, provider, tools, core: what every front end shares)
     ↑      ↑
   hae-serve  hae-acp               (host + protocol: the web UI and the wire; the ACP adapter)

   hae-app                               (protocol + config: the desktop window, a program of its own; starts `hae serve --app`)
   hae-isolation                         (config: the policy's judge and the Linux supervisor; used by the binary)

   hae-lsp                               (config; used by hae-core)
   hae-knowledge                         (protocol; used by hae-core and the binary; KC0b base, KC1-KC6 fill it)
   hae-skills                            (protocol + config + provider + net; used by core (scan) and the binary)

   hae-net  ←  hae-web  ←  hae-index  ←  hae-search (binary)
                                              (the web engine, WE0-WE14; core builds it at start: `web.rs`, WE9)
   hae-team  hae-forge              (the team core and its forges, TK0-TK6; used by core and the binary)
```

Edges (`A → B` = A depends on B), from each crate's `Cargo.toml` `[dependencies]`:

| Crate | Depends on | Reason |
|---|---|---|
| `hae-protocol` | – | Shared vocabulary. Stays at the bottom. |
| `hae-config` | protocol | `PermissionConfig` wraps `Ruleset`. |
| `hae-provider` | protocol, config | Takes `ProviderConfig` directly. |
| `hae-tools` | protocol, provider | `ToolDefinition`, `Todo`, permission keys; `hae_provider::build_client` for `webfetch` (B1). Also `tree-sitter` + `tree-sitter-bash` for the bash check. |
| `hae-mcp` | protocol, config, provider, tools | Reads `McpServerConfig`; MCP tools implement `hae_tools::Tool`; `build_client` for the HTTP transport (B1). |
| `hae-lsp` | config | LSP client (F9). Re-exports `hae_config::LspServerConfig` (F10); its own `LspConfig` adds `hidden_env`. |
| `hae-skills` | protocol, config, provider, net | The skills store (SK5): `hae skills …`; the loader rules (`read_skill_dir`) for its quarantine check; `build_client` for its fetches; the scanner (SK6, `scan.rs`, `visible` from protocol for its quotes). Core uses only `scan_dir` (the trust screen's findings). |
| `hae-net` | provider, protocol | The web engine's one fetcher; `build_client` for TLS roots, `visible` for the request log. WE1: SSRF, pinning, redirects, identity, body rules, block detection, request log. WE2: `robots.txt` (RFC 9309 through `texting_robots`), Content Signals, one politeness bucket per host, retry rules and penalty box, the HTTP cache. Also used by `hae-skills` for `ssrf::private` and the user agent. |
| `hae-web` | net, protocol | Extraction (WE3: `extract/`, `passages`; `dom_smoothie` for main content, PDFs in a child process), the source registry and its adapters (WE5, `sources/*.toml` compiled in; `remote-index`, WE11), discovery (WE6), the rule-based planner (WE7), ranking, passages, framing and the S-rules (secrets, injection markers), the `Index` trait, `Web` (`search`, `fetch`). |
| `hae-index` | web, net | The local tantivy index of pages the person's sessions read (WE8, `LocalIndex`) and the opt-in crawler (WE10, `crawl/`: SQLite frontier, robots, budgets, PDFs through the child; `without_pdfs` for a server, WE14). |
| `hae-search` | index, web, net | The self-hosted search server (WE11): `serve` (`/v1/search` passages only, `/v1/stats`, `/v1/seed`; keys, limits, loopback-only without keys) and `remove`; its crawler queues no PDF (WE14). |
| `hae-team` | protocol, config, knowledge, skills | The team core: packets, roster, identity, vocabulary, directives, card lines, their signatures, the team repository's `git` commands (one writer per process on a clone, WE14), sync, the proposer and the kanban. |
| `hae-forge` | protocol, config, provider, net | Forge adapters (§9): the `Forge` trait and GitHub (TK3: device-flow sign-in, issues, pull requests, signing keys). |
| `hae-fixture-forge` | – | Dev-only: a loopback fake GitHub for the team tests and the `real-team` e2e (`hae-fake-forge`). |
| `hae-fixture-web` | net (`test-support`) | Dev-only (`publish = false`, only ever a dev-dependency): the fixture web of the web engine tests (§5.1), virtual hosts on one loopback listener (TLS and plain), `FixtureResolver`, request recorder. WE4. |
| `hae-serve` | protocol, host | `hae serve` (UI4a shell, UI4b wiring): HTTP on 127.0.0.1 with one canonical origin, pairing and bearer tokens (no cookie), the embedded web app under a strict CSP (its look, the Inter font and the Lucide icons are same-origin files of the bundle, UI7v; approval cards and the Capabilities pages, UI7d: the page sends `TrustDecide` only after `trust/list` on its connection, a still detail drawn to its end and a person's own gesture, and the host's gates of WIRE §4.2 decide), the wire over WebSocket and stdio; every WIRE §4 method on the host's slots (`methods.rs`), the web commands, the command itself (`run.rs`: banner, `--open`, `p`+Enter, Ctrl+C). |
| `hae-app` | protocol, config | The desktop app (DA1 to DA6): the program `hae-app`, installed beside `hae`. On macOS a window of the system's web view (`wry`, `tao`) with the page's own files; on Linux behind the feature `window`, released as a preview from 0.3.2 (X11 only on CI, not tried by a person). It starts the engines itself, one a place (a project, or the chats with no folder; `hae serve --app --parent`) and speaks the wire over a private socket: no port, no pairing, no token (§5 "The desktop app"). |
| `hae-isolation` | config | The isolation's `Judge`, one policy for both systems, and on Linux the supervisor behind a seccomp filter (§7). |
| `hae-acp` | protocol, host | `hae acp` (UI6): the Agent Client Protocol v1 on stdio through `agent-client-protocol` (=5.9.0), one host connection on the slots (interactive, never paired): sessions, prompts, tool calls, permission round trips, plan and question asks, modes and config options. |
| `hae-knowledge` | protocol | The knowledge core: graph types, the `Store` trait and `MemStore`, the map renderer, query and model-tier contracts; `scrub`/`suspicious` from `hae_protocol::text`. Also `rusqlite` (bundled, FTS5), `petgraph`, `tree-sitter` with one grammar per code language, `ignore`, `pulldown-cmark`, `jsonc-parser`, `toml_edit`. KC1 `SqliteStore` (`sqlite/`, FTS5 + personalised PageRank ranking), KC2 extractors (`extract/`), KC3 `observe` and the model tier's prompt and parser; KC4's `hae-core/src/knowledge.rs` (`KnowledgeCore`) drives it from the engine (§4 "Knowledge core"), KC1's `crates/hae/src/knowledge_cmd.rs` from the CLI. |
| `hae-core` | protocol, config, provider, tools, mcp, lsp, skills, knowledge, team, forge, net, web, index | Runs the loop and owns the `McpManager`s, the `LspManager`, the knowledge and team cores and the web stack. |
| `hae-tui` | protocol, config | Pure client: renders `AgentEvent`, sends `Op`. No dependency on core. |
| `hae-host` | protocol, config, provider, tools, core | The wiring every front end shares (UI1b): config with CLI overrides, providers, catalogs, session store, `spawn`. No dependency on a front end. |
| `hae` | protocol, config, provider, tools, core, host, serve, acp, tui, skills, knowledge, team, forge, isolation, web | CLI: clap, subcommands, the headless printer; starts engines through `hae-host`; the hidden `__pdf-extract` child runs `hae_web::extract::pdf::child_main` (WE3). It does not depend on `hae-mcp` directly (core starts MCP). |

There are no cycles.

Decisions from the original design that still hold:

1. **`hae-protocol` exists** so provider, tools, core and TUI share types without depending on core.
2. **The binary crate is `hae`.**
3. **JSONC only, no TOML config.** `toml` is not a workspace dependency.
4. **Session storage is one JSON file per session**, not SQLite (marked `shortcut:` in
   `crates/hae-core/src/session.rs`).
5. **Model profiles** (PV2, `crates/hae-provider/src/profile.rs`) decide window, output limit, sampling, thinking
   field, rejected fields and first-byte wait per `(provider, model)`, merged lowest first: the models.dev snapshot
   (`data/models-dev.json`, refreshed by `scripts/refresh-models.py --keep-missing`, never fetched at runtime) → built-in measured
   profiles (the Nemotron table `KNOWN_MODELS` in `models.rs`: 262 144 tokens for the four large models, 65 536 for
   `nvidia/nemotron-3.5-bolt-e4b`; and seven other NVIDIA models measured 2026-12-07; only on `nvidia`; and the pinned
   Claude routes of `claude-subscription`, `claude_code/catalog.rs`, CS1) → what Ollama,
   LM Studio or OpenRouter report (`Provider::discover`, once per model) → `models.<key>`. Nothing known: 128 000
   tokens (`DEFAULT_CONTEXT_WINDOW`, `run.rs`), output 16 384 but at most a quarter of the window, and no thinking,
   sampling or `parallel_tool_calls` field (PV0). A context-overflow error teaches the real window (the number in the
   message, else half), kept in `<data_dir>/learned-limits.json`.
   **Thinking** (PV3): `ChatRequest::reasoning` (`ReasoningRequest`: kind, on, effort, budget, think_tags) is rendered
   per dialect and profile kind: Nemotron `chat_template_kwargs.enable_thinking` + `reasoning_budget`, toggle,
   `reasoning_effort` (OpenAI and other effort APIs), OpenRouter `reasoning.effort`, Anthropic `thinking`
   (`adaptive`/`disabled`, a budget → `enabled`). The level words off/low/medium/high keep the session's
   `(thinking, budget)` encoding (1024 = low, 4096 = medium). `reasoning`, `reasoning_content` and (with
   `models.<id>.think_tags`) `<think>…</think>` are read as reasoning.
   **Pictures** (0.3.2, AT9): `ModelProfile::images` is `models.<key>.images`, else the snapshot's `images`, else true
   for Claude only (`anthropic`, `claude-subscription`); discovery does not set it. `Blobs::fill` puts the bytes in the request's copy only for such
   a model; `anthropic.rs` writes `image` blocks and `wire.rs` `image_url` parts (a tool result's in a `user` message
   after the step's last result).

---

## 2. Crate responsibilities

| Crate | Owns | Must not |
|---|---|---|
| `hae-protocol` | `Message`, `ToolCall`, `ToolDefinition`, `Usage`, `FinishReason`, `Todo`, permission types and `keys`, `AgentEvent`, `ReminderKind`, `Op`, `TurnEnd`, `McpStatus` (`failed` with `cause` and escaped `stderr`, `needs_auth`; MC1), `McpFailure`, `text::visible` (the display rule for untrusted text, moved from the TUI in MC1), `text::{scrub, safe_url, suspicious, NOT_INSTRUCTIONS}` (moved from core in KC0b so `hae-knowledge` shares them; core re-exports them at their old paths), verdict types (`Verdict`, `Evidence`, `Flag`, `Gap`, `CallRef`, `CheckRef`, `CallClass`, `ExitStatus`), catalog types (`ModelChoice`, wire `CommandInfo`, `AgentInfo`, `SessionSummary`; UI1a), the wire v1 types (`wire.rs`: JSON-RPC envelope, `METHODS`/`NOTIFICATIONS`, params, results, `Snapshot`, error `codes`; UI2); every wire type derives `JsonSchema` and, under the `ts` feature, `ts_rs::TS` | contain logic or depend on anything except serde/serde_json/schemars |
| `hae-config` | layer discovery, JSONC parsing, deep merge, `{env:}`/`{file:}` substitution, typed `Config`, XDG paths, OpenCode permission-config parsing, tracking which MCP servers come from a project layer | read `.env` files (the provider reads `provider.env_file`), do network I/O |
| `hae-provider` | API-key resolution, HTTP client with TLS-root fallback (`build_client`), request serialisation, SSE parsing (including Bolt's thought blocks), tool-call accumulation by `index`, idle watchdog, client-side RPM limiter (halved for 60 s after 3 rate limits in a row, noted in the error message), error-body decoding into `ProviderError` (with `Retry-After`), model allowlist; the Anthropic Messages dialect (`anthropic.rs`, PV5a, not wired until PV1) | retry (retries are in core), log the key or the `Authorization` header |
| `hae-tools` | `Tool` trait, `ToolContext`, `PermissionGate` trait, registry (case-insensitive lookup, argument coercion, schema validation, sorted definitions), output truncation with spill files, the 9 built-ins, the tree-sitter bash permission check, background-job cleanup | decide permissions (it only *asks*), block the runtime |
| `hae-mcp` | `McpManager`: one background task per server (stdio via `TokioChildProcess`, streamable HTTP), status reporting with a failure cause (not found, exited, timeout, unauthorized/`needs_auth`, network, config; MC1), a 20-line stderr ring per local server (escaped with `visible`, 300 chars a line, never logged or sent to the model), `<server>_<tool>` naming, `include`/`exclude`, tool annotations kept (`tool_hints`, ask and result metadata `mcp.annotations`), flattening results to text, the first picture of a result checked and handed to the engine (`first_picture`, AT8), `max_output_chars`, `list_changed` refresh, startup and tool timeouts, `required_failures`, `set_enabled`, reconnect after a crash (remote: by itself, 1 s doubling, 5 in a row; local: lazily at the next `tools()` call after the backoff, once; a connection of 60 s ends a streak; MC3), child kill on shutdown; OAuth sign-in (`auth.rs`, MC6: `authenticate`, the token files under `<data_dir>/mcp-auth/` keyed by issuer, owner and URL, a fresh token per request through `AuthedClient`, 401 → `NeedsAuth`, `insufficient_scope` → step-up) | block startup on a slow server |
| `hae-lsp` | `LspManager`: built-in server table (`rust-analyzer`, `clangd`, `pyright`, `typescript`, `gopls`, used only when on `PATH`), lazy start per id, `Content-Length` JSON-RPC, answers to server requests, `didOpen`/`didChange`/`didSave`, waiting for `publishDiagnostics` (150 ms debounce, `wait_ms` cap), the error block, `shutdown`/`exit`/kill after 1 s | block the loop longer than `wait_ms`, wait for a server still initialising, download servers |
| `hae-core` | agent loop, retries/backoff, rate-limit waits, fallback models, reminders, doom-loop guard, step limit, permission evaluation + `PermissionManager`, agent resolution, system prompt + `AGENTS.md`, custom command expansion, compaction/pruning, sessions, project-MCP trust prompt, LSP wiring (`lsp.rs`) | depend on ratatui or any terminal |
| `hae-tui` | ratatui app: transcript, streaming markdown, collapsible reasoning, tool rows and diffs, prompt editor with queueing, permission dialog, status line, retry banner, keybinds | await network/tool I/O, write to stdout/stderr while in the alt screen |
| `hae-host` | slots (UI3: engines as slots, `seq`, ring, snapshot, fan-out without waiting, the `session/op` gates for asks and trust), `load_config` (CLI overrides), `providers`, `Host::new` (main model's provider check, agents, `Catalogs`, data dir, `SessionStore`), `resolve_resume`, `history`, `spawn(SpawnOptions)`, `model_choices`, `slash_commands`, `ledger_path` | print, exit, parse arguments, depend on a front end |
| `hae` | clap CLI, file logging, headless `run` printer and its permission policy (`--auto`, doom stop), `models`, `learn` and `extensions` commands, stopping bash background jobs at exit | contain loop logic |

---

## 3. Public contracts

The original text called these "frozen". Several have changed (column "Changed"); the v0.1 decision on freezing them
was made at v0.1. The doc comments in code are the normative spec; this table is an
index.

**Versions (0.1).** Three contracts carry a version number, printed by `hae --version` (second line; `hae -V`
prints the crate version only; from 0.3.0 a further line `web UI <first 12 of BUILD.json's sources_sha256> (alpha),
wire 1` names the embedded web bundle, UI10). Each is a constant, and a change to the contract without touching it fails a test:

| Contract | Constant | Where it is carried | Older / newer data |
|---|---|---|---|
| Event protocol | `hae_protocol::PROTOCOL_VERSION` (5; CMD-P0), `hae-protocol/src/event.rs` | `protocol_version` of `AgentEvent::SessionStarted`, the first event of `hae run --format json` | Missing reads as 0. Pinned by the generated `schema/wire-v1.schema.json` (UI2: JSON Schema of every protocol and wire type, `x-protocol` = this constant); `tests/wire_contract.rs` fails while it is stale (`HAE_UPDATE_SCHEMA=1` regenerates it and `ui/src/gen/`), `tests/serde_contract.rs::event_protocol_is_versioned` validates one value of every variant against it, and its exhaustive matches stop compiling when a variant is added. Added variants and fields are additive under 5 (WIRE-V1 §9) |
| Config schema | `hae_config::CONFIG_SCHEMA_VERSION` (1), `hae-config/src/schema.rs` | optional top-level `version` key | Missing means current; newer gets a warning naming the key, never a failure |
| Session file | `hae_core::SESSION_FORMAT_VERSION` (2), `hae-core/src/session.rs` | top-level `format_version` of each session file | 2 (PV1) adds `provider`, `model` being the id on it; a version-1 file loads with provider `nvidia`. Missing means 1 (files from before the key resume, fixture `tests/fixtures/ses_v1.json`); newer is refused whole (`CoreError::SessionFormat`) and skipped by `--continue`. The optional `project` key (T29-001) is ignored by older `hae`, so it needs no bump; sessions without it, or without a prompt, are not eligible for `--continue` |

Frozen without a number (a change is a deliberate edit of a pinning test): the permission model (`default_ruleset`
pinned by `permission.rs::default_ruleset_is_pinned`, whose `edit <state_dir>/trust/* ask` is the trust store (TR1; held in yolo and in any case spelling), followed by the MC6 `deny` rules of `read`/`edit`/`grep`/`glob`/`list` for every credential place (`permission.rs::credentials`: `<data_dir>/mcp-auth`, `<data_dir>/forge-auth`, `<data_dir>/team/*/publish.key`; T48-016; and every project's knowledge store, the registry and the sessions, `<data_dir>/knowledge`, `<data_dir>/sessions`; T49-019; and the chats' pictures, `<data_dir>/blobs`; AT1; the saved tool outputs `<data_dir>/tool-output` are a `no_read` row of the isolation policies alone, T146-004, because `read` opens a chat's own), which `run.rs::credentials` holds whatever a later rule allows and also applies to a `bash` naming one; contract in the doc comments of `evaluate` and
`default_ruleset`) and the tool trait and built-in tool definitions (contract in the module docs of `tool.rs` and
`registry.rs`; names and argument names pinned by `hae-tools/tests/snapshots/registry__builtin_definitions.snap`).

A fourth versioned artefact has no constant: the failure ledger `<state_dir>/learn/ledger.jsonl` (F11), one JSON object
per finished turn whose `v` field (2 since 0.2 V3; `hae_core::LEDGER_VERSION`) carries the format; fields in `hae-core/src/ledger.rs::TurnRecord`
(`ts`, `mode` `tui`/`run`, `session`, `parent`, `model`, `agent`, `end`, `steps`, `tool_calls`, `tool_errors`,
`reminders`, `doom_asks`, `unknown_tools` (≤ 10 names of ≤ 64 chars), `rejections`, `hook_blocks`, `retries`,
`backoff_ms`, `prompt_tokens`, `completion_tokens`, `duration_ms`; `v` 2 adds `verdict` (evidence tag or null),
`verdict_flags`, `check` (`hook:<id>`, `verify.command` or null), `changed_files`, `tool_timeout_ms`, read as empty
from a `v` 1 line). Counts only: no prompt, answer, argument, path or
error text. Rotated to `ledger.1.jsonl` at 5 MiB. `hae learn` skips lines it cannot parse.

The evidence trace (0.2, package V1 §B1) is versioned by
`hae_core::TRACE_FORMAT_VERSION` (1), carried as `v` in the header line of `<data_dir>/traces/<session>.jsonl`
(`hae-core/src/trace.rs::{TraceHeader, TraceRecord}`). One file per top-level session, next to `sessions/` (the
directory is `SessionStore.dir`'s parent joined with `traces`), append-only; a subagent's records go into its parent's
file with `child` set. Records: `turn`, `call` (class, project-relative paths, programs, redacted command, exit
status, error text, truncation, duration, the working-tree delta of a `bash` call, LSP errors), `hook`, `reminder`,
`compaction`, `subagent` (with the child's `evidence`, V3), `check` (written by V6), `verdict` (V3), `note` (also RETR's
per-turn retrieval outcome). The header is written with the first record and names the model of the first turn
(`Trace::set_model` at each top-level `TurnStarted`; before RETR it named the configured default the engine started
with, so a model picked afterwards never reached it). A `call`
record has `outside: true` for `task` and MCP tools without `readOnlyHint` (VD1; absent otherwise, so trace format 1
is unchanged). No tool output, model text, prompt or diff. `call`/`hook`/`reminder` records stop at
4 MiB (the verdict reads the turn's records from memory, so it is still computed, with gap `trace_capped`). Printed by `hae --version` as `trace format 1` (V4). `hae trace show` prints a file as a table; `hae trace replay` recomputes each turn's verdict from a trace file (`Trace::turns`) or from a `--format json` event stream (`Trace::from_events`: no tree delta, shell writes read from the command, gap `tree_unobserved`).

| Contract | Location | Summary | Changed since `79d54ac` |
|---|---|---|---|
| History | `hae-protocol/src/message.rs` | `Message::{System, User, Assistant{content, reasoning, tool_calls}, Tool{tool_call_id, content}}`. `ToolCall.arguments` is the **raw string**. | No |
| Permissions | `hae-protocol/src/permission.rs` | `PermissionAction`, `PermissionRule`, `Ruleset` (ordered, last match wins), `PermissionRequest`, `PermissionReply::{Once, Always, Reject{feedback}}`, `keys::*`, `PermissionMode` | **Yes**: `keys::ASK_USER` (T39-001); `PermissionMode`, `keys::EXIT_PLAN` and `Op::SetMode` (v0.2.1 W2); `keys::PROJECT_CODE` (F1), `keys::TASK` (F7a), `keys::SKILL` (F5); `PermissionAction` derives `PartialOrd`/`Ord` (`Allow < Ask < Deny`, T25-003), serde shape unchanged |
| Trust items | `hae-protocol/src/trust.rs` | `TrustItem` (`id`, `sources`, `env_reads`, `files`, `cwd_resolved`, flattened `TrustDefinition` tagged `kind`), `TrustKind`, `McpTrust` (tagged `type`), `TrustDecision::{Reject, Session, Remember, Forget}` | **New** (TR1; carried since TR2 by `AgentEvent::TrustPending`/`TrustResolved` and `Op::TrustDecide`, protocol 5) |
| Engine channel | `hae-protocol/src/event.rs` | `AgentEvent` (core→UI), `Op` (UI→core), `TurnEnd`, `McpStatus`, `ReminderKind`, `PROTOCOL_VERSION`. Serde-tagged (`"type"`, snake_case). | **Yes**: `AgentEvent::ToolCallFinished.metadata` (during integration), `AgentEvent::Reminder{kind}` and `ReminderKind` (T6-001, `fb8c08b`; kinds added in `29ce027`), `SessionStarted.protocol_version` (v0.1, C1); `ReminderKind::CutOff` and version 2 (T21-003); `AgentEvent::Subagent`, `AgentEvent::HookFinished`, `ReminderKind::Hook` and version 3 (extensions F4); `Subagent` emitted since F7a, `HookFinished`/`Hook` by F6; `AgentEvent::TurnVerdict`, `ReminderKind::Verdict`, `hae-protocol/src/verdict.rs` and version 4 (v0.2 V2; nothing emits them until V3); `SessionStarted.{thinking, reasoning_budget}`, `SettingsChanged.reasoning_budget`, `Op::SetModel.{thinking, reasoning_budget}` (v0.2 U3, `serde(default)`, ride version 4); `Op::Command`, `AgentEvent::CommandReply`, `commands::ReplyFormat` and version 5 (CMD-P0); `Flag::OutsideEffect`, `Verdict.{looked_at, outside_calls}` (VD1, `serde(default)`, skipped when empty, ride version 5); `AgentEvent::TrustPending{item, hash, changed, content_not_bound, request}`, `AgentEvent::TrustResolved{kind, id, decision}`, `AgentEvent::TrustState{items: Vec<TrustEntry>}`, `Op::TrustDecide{kind, id, hash, decision}`, `McpStatus::Pending` (TR2/TR3, ride version 5); `Op::McpRestart{server, enabled}` (MC3, additive under 5); `AgentEvent::KnowledgeUpdated{nodes, edges, model_nodes, building, rejected_items}` and `Op::KnowledgeRebuild{all}` (KC0b, additive under 5; KC4 emits the event and runs the op: §4 "Knowledge core"); `ReminderKind::KnowledgeHint` (SOUL, `knowledge_hint`, additive under 5; the web UI names it, the TUI ignores every `Reminder`); `AgentEvent::KnowledgeAttached{hits, paths}` (RETR, additive under 5: the protocol number does not change; the TUI and the web UI draw one quiet line, other readers ignore it) |
| Slash-command registry | `hae-protocol/src/commands.rs`; entries in `hae-core/src/commands/` and `hae-tui/src/commands/` | `CommandDef{name, aliases, summary, group, args, takes_args, class, run, surfaces, busy, hidden}` and `CommandDef::DEFAULT`, `Group`, `Class` (`Control`, `Prompt`), `Run` (`Engine`, `Frontend`, `Turn`), `Surfaces`, `Busy` (`Now`, `Wait`), `normalize`, `parse_slash`, `find`, `suggest`, `unknown_message`; `hae_core::commands::{builtin_commands, version_lines}`, `hae_tui::builtin_commands`; `EngineDeps::commands` (the front end's own defs, for `/help` and the reserved names) | **New** (CMD-P0): one file per command plus one line in `BUILTINS`/`COMMANDS`. CM3 adds `/agents`, `/hooks`, `/plugins`, `/tools` (`Busy::Now`, project items marked); CM5 adds `/diff` and the prompt turns `/init`, `/review`, `/security-review` (hidden agents `hae-init`, `hae-review`). CM4: `/config`, `/memory` (AG3: `pending | approve <n> | reject <n>`), `/doctor`, `/trace` (whitelisted fields, every reply through `commands::config::scrub`) |
| Config | `hae-config/src/schema.rs`, `providers.rs` | `Config`, `ProviderConfig`, `ProviderEntry`, `Dialect`, `BUILTIN_PROVIDERS`, `DEFAULT_PROVIDER`, `Config::{provider_ids, provider_config, parse_model_ref, model_ref, provider_key_names}`, `VerifyConfig` (V1), `ModelOverride`, `AgentConfig`, `AgentMode`, `CommandConfig`, `McpServerConfig::{Local, Remote}` (+ `McpServerOptions`, flattened, and `enabled()`/`timeout_ms()`/`options()`; MC2), `PermissionConfig`, `CompactionConfig`, `ToolOutputConfig`, `TuiConfig`, `DEFAULT_MODEL`, `DEFAULT_BASE_URL`, `CONFIG_SCHEMA_VERSION` | **Yes**: `providers`, `ProviderEntry`, `Dialect`, `ProviderConfig.dialect` and the reference functions (PV1); `version` added and `small_model` removed (v0.1, C3/B15); `PermissionConfig::deserialize` implemented (was a stub); `timeout_ms` doc now covers each tool call |
| Config loading | `hae-config/src/load.rs`, `paths.rs` | `load(&LoadOptions) -> Result<LoadedConfig, ConfigError>`, `parse_jsonc`, `merge_values`, `substitute`, `config_dir/data_dir/state_dir`, `frontmatter::{parse, FrontmatterError}` | **Yes**: `LoadedConfig.warnings` (v0.1, C3); `frontmatter` added (extensions F2); `LoadedConfig.{trusted_permission, project_commands}` and `Default` (F1, T24-001); markdown agent/command layers, `LoadedConfig.sources` (`ItemSource`), `display_path`, `BUILTIN_AGENTS` (F3); `LoadedConfig.skills`, `SkillInfo`, `discover_skills`, `MAX_SKILLS`, `skill` rows in `sources` (F5); `LoadedConfig.{trusted_agent_permission, project_env_reads}`, `escapes_root`, `within` (T25-001…004); `LoadedConfig.plugins`, `PluginInfo`, `PluginsConfig`, `ItemSource.plugin`, `plugin` rows, `HookConfig.plugin_dir` (F8) |
| Provider | `hae-provider/src/{request,registry}.rs` | `trait Provider { stream_chat(ChatRequest) -> BoxFuture<Result<EventStream>>; list_models() }`, `ProviderEvent::{ReasoningDelta, TextDelta, ToolCall, ContextWindow, Usage, Finish}`, `ToolChoice`, `ProviderSet` (routes by `ChatRequest::provider`, builds each provider on first use with its own key) | Signature no; `ChatRequest.provider` and `ProviderSet` (PV1); the doc comment now says core retries a stream that fails after output (`StreamIdle`, `Transport`) |
| Provider impl | `hae-provider/src/{client,error,models,http}.rs` | `ApiKey::resolve(config, env, project_root)`, `NvidiaProvider::new(config, key)`, `ProviderError` + `is_retryable`, `KNOWN_MODELS`, `model_info`, `looks_like_chat`, `build_client`, `ChatRequest::without_param` | **Yes**: `ProviderError::Config`, a provider with no key variables sends no auth header, `anthropic.rs` (PV5a) wired behind `Dialect::AnthropicMessages` (PV1); `claude_code/` (`ClaudeCodeProvider`, CS1) behind `Dialect::ClaudeCode`: the official Claude Code CLI on the user's subscription through a loopback single-admission relay; `check_model_id` and `UnsupportedModel` removed, `UnsupportedParam` and `FirstByteTimeout` added, an in-stream `error` event is a `ProviderError` (PV0); `RateLimited` carries `retry_after` and is also produced by 503 with `Retry-After` (T17-001); `build_client` added (T15-001), now also used by `webfetch` and MCP HTTP and adds `SSL_CERT_FILE` roots on every platform (B1) |
| Tools | `hae-tools/src/tool.rs` | `trait Tool { name; definition; execute(args, ToolContext) -> BoxFuture<Result<ToolOutput, ToolError>> }`, `trait PermissionGate { ask(PermissionAsk) }`, `ToolContext`, `ToolError` | No |
| Registry | `hae-tools/src/{registry,truncate}.rs` | `ToolRegistry::{with_builtins, register, get, parse_arguments, definitions(visible)}`, `truncate_output` | Signatures no; `parse_arguments` now coerces string scalars and returns plainer errors |
| Built-in args | `hae-tools/src/builtin/*.rs` | `ReadArgs{filePath, offset, limit}`, `WriteArgs{content, filePath}`, `EditArgs{filePath, oldString, newString, replaceAll, edits}`, `BashArgs{command, timeout, workdir, description}`, `GlobArgs{pattern, path}`, `GrepArgs{pattern, path, include}`, `ListArgs{path, ignore}`, `TodoWriteArgs{todos}`, `WebFetchArgs{url, format, timeout}` | **Yes**: `EditArgs.edits` (batch) added and `oldString`/`newString` made optional (`df13dba`) |
| Bash markers | `hae-tools/src/builtin/bash/permission.rs` | `UNPARSED`, `INTERPRETER_INPUT` (re-exported as `BASH_UNPARSED`, `BASH_INTERPRETER_INPUT`), `stop_background_jobs` | **New** (tree-sitter check, T3-008) |
| MCP | `hae-mcp/src/lib.rs` | `McpManager::{start, start_with_auth, statuses, tools, tool_names, instructions, tool_hints, required_failures, restart, set_enabled, authenticate, has, shutdown}`, `auth::{Auth, login, logout, access_token, discover}`, `tool_name`, `timeouts`, `ToolHints`, `StatusUpdate`, `McpError` | Added `tool_hints`, `required_failures`, `timeouts`, `ToolHints` (MC1+MC2); `set_enabled`, `has`, `tool_names`, `restart` wired to `/mcp reconnect`, reconnect with backoff (MC3); `start_with_auth`, `authenticate`, module `auth` (MC6; `start_approved` keeps OAuth off) |
| LSP | `hae-lsp/src/lib.rs` | `LspManager::{new(LspConfig, project_root, Approve), diagnostics_after_write(path, cancel) -> Option<String>, statuses(), shutdown()}`, `LspConfig`, `LspServerConfig`, `LspStatus`, `Approve`, `path_to_uri`, `uri_to_path` | **New** (F9); used by `hae-core/src/lsp.rs` (F10); `LspServerConfig` now re-exported from hae-config |
| Engine | `hae-core/src/engine.rs` | `spawn(EngineDeps) -> EngineHandle { ops: Sender<Op>, events: Receiver<AgentEvent>, task }` | **Yes**: `EngineDeps::questions: bool` (v0.2.1 ASK-USER A1; `false` keeps the F2 request); `EngineDeps::ledger: Option<Ledger { path, mode }>` (F11); `Ledger`, `TurnRecord`, `Report`, `ModelReport`, `summarize`, `rotated` re-exported; `EngineDeps` unchanged by the trace (V1: its directory comes from `store`); `TRACE_FORMAT_VERSION`, `Trace`, `TraceHeader`, `TraceRecord`, `TreeDelta`, `CallClass`, `ExitStatus` (V2's protocol types since V3), `judge`, `summary`, `LEDGER_VERSION` (V3), `LOOK_ONLY`, `MAX_TRACE_BYTES`, `redact_command`, `scan_tree` re-exported (V1); `Trace::from_events`, `Trace::turns` (V4) |
| Team in the engine | `hae-core/src/team.rs` | `trait TeamStore { store; paths; me; roster; vocabulary; build; sync; publish; run_verb; forge }` (`EngineDeps.team`; `RepoTeam` is the clone and its `SqliteStore`), `TeamCore`, `TeamKnowledgeTool`, `TEAM_OFF`, `TEAM_FRAME`, `TEAM_PREFIXES`, `ForgeWrite` (TK4) | **New** (TK0 the trait with `store`; TK4 the rest) |
| Proposer and kanban | `hae-team/src/{proposer,kanban}.rs` | `propose(project, team, session)`, `evaluate`, `triage`, the weights and thresholds as `pub const`; `status`, `board`, `record`, `nodes_of`, `neighbours` (TK4) | **New** |
| Core helpers | `hae-core/src/lib.rs` re-exports | `wildcard_match`, `evaluate`, `default_ruleset`, `PermissionManager`, `resolve_agents`, `builtin_agents`, `build_system_prompt`, `load_instructions`, `read_learned`, `LEARNED_FILE`, `LEARNED_CAP`, `expand_command`, `is_overflow`, `prune`, `estimate_tokens`, `backoff_delay`, `Session`, `SessionStore`, `SessionSummary`, `SESSION_FORMAT_VERSION`; trust (TR1): `TrustContext` (builds a `TrustItem` per kind from the loaded config), `item_hash`/`hashed_text` (SHA-256 of `hae-trust-v1\n` + sorted-key compact JSON), `plugin_item`, `skill_item`/`skill_content_hash`, `content_not_bound`, `TrustStore` (`open` reads `<state_dir>/trust/<sha256 of canonical root>/` once; `approves`, `remember` tmp+rename 0600 in 0700 dirs, `forget`, `problems`), `StoredApproval`, `ApprovalFields`, `entry_name`, `store_root`, `default_store_root`, `TRUST_STORE_VERSION` | `SESSION_FORMAT_VERSION` and `CoreError::SessionFormat` added (v0.1, C6); `PermissionManager::reply` returns `bool` (found) and request ids are unique per process (F1); `resolve_agents` returns `(agents, warnings)` (F3; since PV0 every agent or command `model` is kept); `PermissionManager::set_floor` (T25-003); `builtin_agents()` gains the hidden `learn` and loses `plan` (v0.2.1 W2, which adds `spawn_with_mode`), then the hidden `hae-init` and `hae-review` (CM5), `load_instructions` takes `warnings: &mut Vec<String>` and loads `.hae/learned.md`, `read_learned`/`LEARNED_FILE`/`LEARNED_CAP` added (F12) |
| TUI | `hae-tui/src/lib.rs` | `run(TuiConfig, Sender<Op>, Receiver<AgentEvent>)`, `run_with_state(AppState, …)`, `AppState::{new, apply, set_agents, set_commands, set_builtins, set_models, set_pinned_models, set_mode, allow_yolo, handle_key, handle_paste, should_quit}`, `CommandInfo`, `ModelChoice` | `run_with_state` added during integration; `set_mode`, `allow_yolo` (v0.2.1 W4); `set_builtins`, `builtin_commands` (CMD-P0) |
| CLI | `hae/src/main.rs` | `hae [--model] [--agent] [--continue \| --session ID] [--permission-mode manual\|accept-edits\|plan\|auto \| --yolo]`, `hae run [--format text\|json] [--auto] [--check CMD] PROMPT…`, `hae models`, `hae doctor`, `hae learn [--days N] [--mode tui\|run\|all] [--json]`, `hae extensions`, `hae commands [--json]`, `hae update [--check]`, `hae trace show SESSION`, `hae trace replay FILE… [--json] [--root DIR] [--protected GLOB]…`, `hae --version`; exit codes in §5 | **Yes**: exit code 3 (doom stop, `8480f04`); `--check` and exit code 4 (V6; `verify.strict`, V5); `--version` prints the contract versions (v0.1), plus `trace format` (V4); `hae trace` (V4, needs no config or API key); `hae learn` (F11, needs no config or API key); `hae extensions` (F3, needs no API key; exit 1 when the config fails to load); `--permission-mode` (global) and `hae --yolo` (TUI only, exit 2 as root without `IS_SANDBOX=1`, outside a git repository, or with a subcommand), v0.2.1 W3; `hae commands [--json]` (no API key) and `hae run "/x"` exit 2 for an unknown or TUI-only command (CMD-P0) |
| Session file | `hae-core/src/session.rs` | `Session` serialised as JSON to `<data_dir>/sessions/<id>.json`, plus `format_version` | **Yes**: `format_version` key (v0.1, C6); optional `project` key and the write from the first prompt (T29-001, no version bump); optional `reasoning_budget` key (v0.2 U3, no bump: an older `hae` ignores it and runs at `high`). A picture is a reference (`metadata.image`: kind, size, `sha256`; 0.3.2 AT2, no bump), its bytes in `<data_dir>/blobs/<id>/<sha256>`; one inline in an older file moves out when the chat is opened, or stays inline when it cannot |

Change rule (unchanged): adding private items and new `pub` items inside a crate is free. Changing or removing an
existing `pub` signature, or touching `hae-protocol`, is a contract change; raise it with the coordinator first.

---

## 4. Agent-loop data flow

Code: `crates/hae-core/src/run.rs` (`run`, `route`, `Engine::{handle, turn, turn_loop, call_model, stream_once,
run_tools, run_tool, compact}`).

```
 TUI / headless ──Op──▶ route() ──▶ work queue ──▶ Engine::handle
   Interrupt / PermissionReply / Steer are applied at once by route(); Shutdown cancels everything.
                                     │ UserInput: attach::resolve (@path, files), push Message::User
                                     │ RunCommand: expand_command ($ARGUMENTS, $1.., !`sh`, @file); turn agent/model override
                                     ▼
 run: start_mcp + announce_items (pending trust items announced, nothing waits; TR2)
 run: session_start hooks (approved ones only; stdout → instruction entries)
 turn_loop: wait_mcp (approved servers still Connecting; a pending server is never waited for)
   ┌──────────────── step loop (step = 1..) ──────────────────────────────────────────┐
   │ 1. last_step = agent.steps reached                                               │
   │ 2. is_overflow(last usage, window, max_output)? → compact(auto)                  │
   │ 3. build_request: system prompt (+AGENTS.md, MCP instructions) + history since    │
   │    summary (reasoning stripped unless preserve_reasoning_in_history), tool defs   │
   │    (built-ins + MCP; tools whose key evaluates to deny for "*" are hidden),       │
   │    sampling from agent → model override → KNOWN_MODELS, enable_thinking,          │
   │    reasoning_budget, tool_choice Auto; on the last step MAX_STEPS_PROMPT is       │
   │    appended as a User message                                                     │
   │ 4. call_model → stream_once → provider.stream_chat                                │
   │    deltas → AgentEvent::{ReasoningDelta, TextDelta} (text held back on last step) │
   │    errors: see "Retries" below                                                    │
   │    Finish(Length) + empty + no calls → once more with enable_thinking=false       │
   │    Finish(Length) else: text kept, calls not run, continue; 3 in a row: Failed    │
   │    Overflow → compact, retry once · Unavailable (404/410) → fall_back             │
   │ 5. no finish_reason (None/Unknown) → TurnFinished{Failed "stream ended…"}         │
   │ 6. push Message::Assistant{content, reasoning, tool_calls}                         │
   │ 7. last step: every tool call gets "Tools are disabled…" → TurnFinished{MaxSteps}  │
   │ 8. tool calls → run_tools (looks together, the rest one by one; results in order):│
   │      doom-loop guard → parse_arguments (coerce + validate) → pre_tool hooks       │
   │      (exit 2: not run, "Blocked by hook …") → tool.execute                       │
   │      → PermissionGate::ask → PermissionManager (allow / deny / ask ⇄ UI)          │
   │      applied edit/write + lsp.enabled → LSP error block appended (lsp.rs)          │
   │      post_tool hooks (exit 2: stderr appended as a <system-reminder>)             │
   │      results → Message::Tool; verify_edits / repeated_error notes appended         │
   │      `task` → TaskTool::execute → a child Engine's turn_loop (§6 "Subagents")      │
   │ 9. save session, UsageUpdated                                                      │
   │10. no tool calls → reminder owed? push it as User message, emit Reminder, loop     │
   │    else empty answer → Failed, non-empty → turn_end hooks: exit 2 → its stderr    │
   │    as a User <system-reminder>, loop (≤ 3 per turn); else Completed               │
   │11. a reject without feedback → TurnFinished{PermissionRejected}; else next step    │
   └──────────────────────────────────────────────────────────────────────────────────┘
   after the turn: prune old tool output if compaction.prune; save; Completed/MaxSteps
   (top level): verify.command once (Check record) → TurnVerdict; TurnFinished
```

**Continue while the assistant message has tool calls.** `finish_reason == stop` alone is not trusted.

**Retries** (`Engine::call_model`, `run.rs`). One counter of attempts (`retries`, reported in `Retrying.attempt`) and
one counter of non-rate-limit failures (`failures`):

| Error | When | Action |
|---|---|---|
| `RateLimited` (429, or 503 with `Retry-After`) | before output | Wait `Retry-After` (capped at 120 s, `RETRY_AFTER_CAP`) or `backoff_delay`; keep waiting until 15 min have passed since the first 429 of this request (`RATE_LIMIT_BUDGET`), then `Failed "… (waited N s)"`. Does **not** count toward `provider.max_retries` (T17-001). |
| `UnsupportedParam` (400 `Unsupported parameter(s): \`x\``, also as an in-stream `error` event) | before output | Drop each named field from the request (`ChatRequest::without_param`) and retry at once; the `Retrying` message says which; the `(model, field)` pair is never sent again this session (shared with subagents). A field that was not sent: `Failed` (PV0). |
| `Server` (5xx), `Transport`, `FirstByteTimeout`, `StreamIdle` | before output | `backoff_delay(retries)` (2 s·2ⁿ⁻¹, +0–25 % jitter, cap 30 s) up to `provider.max_retries` (default 5). |
| `StreamIdle`, `Transport` | after output, **no tool call yet** | Same as above; the partial output of the failed attempt is dropped (not in history, not in the next request) (T15-002, T17-002). |
| any error | after a tool call streamed | `Failed` (no retry). |
| `ContextOverflow` | before output | compact, then retry once (`overflow_retried`). |
| `ModelUnavailable` (404/410) | before output | mark the model unavailable, move to the next `fallback_models` entry, `SettingsChanged`; `Failed` when none is left. |
| `Auth`, `BadRequest`, `Decode`, `MissingApiKey`, `Redirected` | any | `Failed`. (`Decode` after output with no tool call is not retried.) |

Each retry emits `AgentEvent::Retrying{attempt, delay_ms, message}`; an interrupt during the wait ends the turn.

**Reminders** (`turn_loop` and `run_tools`, texts are constants at the top of `run.rs`). Two families:

- *Tool-less answers.* When a step has no tool calls the engine may push a `<system-reminder>` User message and run
  another step instead of ending the turn, emitting `AgentEvent::Reminder{kind}`:
  - `EmptyAnswer` (no text), `Markup` (tool-call markup written as text: `<execute_…>`, `<function=…>`, a line
    starting `<tool_call>`), `AnnouncedIntent` (the last sentence announces a next step: "let me", "I will", Spanish "voy a", Chinese "让我", …;
    or the answer ends with a colon that nothing follows, in any language; PV4).
    These three share **one** reminder per turn.
  - `FailedCommand`: the turn's latest tool result failed (error other than reject/deny, or non-zero `exit`); once per
    turn.
  - `Degenerate`: the answer (or, when the answer is empty, its reasoning) is mostly non-alphanumeric or mixes ≥ 3
    scripts, a script counting from its second letter (`is_degenerate`); once per turn, checked first when the answer is empty (T13-001).
  - `Verdict` (v0.2 V8, only with `verify.remind: true`, off by default): when no other reminder is owed and the
    `turn_end` hooks let the turn end, a top-level turn whose provisional verdict is `unchecked` or `failing`, with no
    declared check configured and none recorded, gets `UNCHECKED_REMINDER` (the last change's path) or
    `FAILING_REMINDER` (the last run's program and exit) and one more step; once per turn, never in a subagent.
- *LSP diagnostics* (F10, `lsp.rs`, only with `lsp.enabled`): after an applied `edit`/`write` whose metadata has
  `filepath`, `run_tool` appends a blank line and the server's error block (`Errors reported by <id> for this file
  after the edit …` + `<diagnostics file="…">`, errors only, at most 20) before `ToolCallFinished`, so the TUI row
  and the model see the same text. No errors, no server for the extension, a server still starting, or `lsp.wait_ms`
  passed → nothing appended. A server newly `Failed` is reported once as an `Error` event `LSP <id> failed: <error>;
  no diagnostics from it this session`. Servers stop with the engine (`shutdown`, `exit`, kill after 1 s).
- *Notes appended to tool results* (also emit `Reminder`): `VerifyEdits` on the 5th applied `edit`/`write` since the
  last `bash` call (`EDITS_BEFORE_NUDGE`), and `RepeatedError` when 3 consecutive calls of one tool failed with the
  same normalised error line (digits collapsed) although their arguments differed. The error line is a traceback's
  exception line, else the first line with `error`, else the first line (`error_key`, T21-002). A failure counts for this
  note only with error text (`error_key`, T19-003): a tool error, or a non-zero exit that printed something. A
  non-zero exit that printed nothing (`(no output)` plus `<exit code N>`: grep, rg, diff, test or `[` with no match)
  is an answer and is not counted. A result that succeeds or has no error text ends the streak. `KnowledgeHint`
  (`knowledge.hint` B): on a `grep`/`glob` whose pattern
  has identifier parts (`retrieve::pattern_parts` splits an alternation or a simple regex) or a `list` of a project
  folder, when the session offers `knowledge`, the turn has had no `knowledge` call, the engine is not a subagent and
  a read-only exact lookup (key, path keys, `Store::labelled`) finds a structural node not yet shown this turn
  (`Watch::noted`, seeded with what RETR A attached): the result ends with a `<project_knowledge>` block of at most two
  entries (`retrieve::for_search`, 300 tokens, `retrieve::TIME_LIMIT`), each stored string sanitized, credential
  shapes hidden, cut and S2-quoted like a tool answer.

**Empty-answer failure.** A tool-less step with empty text when no reminder is owed ends the turn
`Failed{"the model ended the turn with no answer and no tool call"}` (T13-001); it is never `Completed`.

**Output limit** (`turn_loop`, T19-001). A step that ends with finish reason `length` is never a completed answer.
With no text and no call it is retried once with thinking off (above). Otherwise its text is kept as the assistant
message, its tool calls are dropped unrun (their arguments are cut off), and the model gets `CUT_OFF_REMINDER` to
continue. The third such step in a row, or one on the last step, ends the turn `Failed` with a message that says the
output limit was hit. A step that finishes resets the count. Each continuation emits `Reminder{kind: cut_off}`
(`ReminderKind::CutOff`, T21-003) before the message.

**Doom-loop guard** (`run_tools`). A call asks permission `doom_loop` (pattern = tool name, metadata `{tool,
arguments, failures}`) when it is the third identical call in a row (same lower-cased name and normalised JSON
arguments) **or** when the identical call already failed twice in this turn. Default rule: `doom_loop * ask`. The
headless policy (§5) answers it. An unknown tool name is a failing call like any other: the guard counts it.

**Unknown tool names** (`run_tool`, T19-002). The error is the registry's, which names every tool that exists. A name
whose words include one of `DONE_WORDS` (`finish`, `done`, `submit`, `complete`, `exit`, `end`, `close` and their
variants, matched as whole words) also says that there is no such tool and that the turn ends when the model replies
without a tool call. No finish tool exists; a reply without calls is what ends the turn.

**Max steps.** On the step that reaches `agent.steps`, tools stay in the request with `ToolChoice::Auto` (without
them the model imitates tool calls as text), `MAX_STEPS_PROMPT` is appended as a User message, the streamed text is
held back and emitted once with `<tool_call>` blocks stripped (`strip_tool_markup`), and any tool calls get the result
`Tools are disabled after the maximum agent steps`. The turn ends `MaxSteps`.

**Interrupt** (`Op::Interrupt`): cancels the running op's token. Partial text and reasoning already streamed are kept
in history (T1-009); partial tool calls are dropped; running tools return `[Tool execution was interrupted]`; the turn
ends `Interrupted`.

**Steer** (`Op::Steer`, 0.3.2, `steer.rs`): a person's act only
(`EngineDeps.config_write`, never under `HAE_UNDER_SESSION`; no command and no verb). Each step runs under a child of
the op token, the step token; a steer cancels that one alone, so Esc still ends the turn at any moment. Every
interrupted exit of `turn_loop` goes back to its top, where `next_step` returns `Interrupted` for an Esc, or stores the
instruction (`Message::User { steer: true }`, a `<system-reminder>` first, so it is no turn start), emits `Steered` and
goes on in the same turn. Calls that had not started get `Not run: the person redirected the turn.`; a cut call counts
for no detector and is no failed check of the verdict. A steer the loop did not take is the next turn, before the
queue; with no turn running it is a `UserInput`. It signals no process and waits for none, but for the few seconds a
subagent has to end with its `task` call.

**Prompt snippets** (0.3.2, `snippets.rs`): `<config_dir>/snippets/<name>.md`, the
person's folder only, loaded last into `config.command` with `CommandConfig.snippet` (no config key). `Op::RunCommand` of
one reads the file as it is now and starts a turn with its text as if typed: `@path` passes the message's own gate and no
`` !`cmd` `` is run. A built-in or a command of the same name wins. The model writes one only through the tool `snippet`:
a forced ask with the whole text in every mode, no "always", refused unattended, in plan mode and to subagents. The page
(`views/Snippets.tsx`, `SnippetAsk` in `dialogs/Cards.tsx`) uses `/snippet … --json`; the host offers the tool in a
person's slot only (`slots.rs`, `snippet_ask: person`).

**Knowledge core** (KC4, `knowledge.rs`). `Engine::start` opens the project's store (`EngineDeps.knowledge`, a
test's `MemStore`, else `SqliteStore` at `store_dir(<data_dir>, root)`, which writes on one connection and answers
questions on a second, read-only one, so a query never waits behind a build's transaction (UID-W7); a store that does
not open is one log warning and no core) and decides **once** whether the session gets the `<knowledge_map>` block, the `knowledge` tool and the
base-prompt part `## knowledge` of `prompt::own_tools` (with the pointers at the end of `grep`, `glob` and `list`):
all three when `map_block` is non-empty, none otherwise, for every
session of that engine (`NewSession` keeps the decision; F4, F15). The section `# Haecceity's own tools` follows the base prompt
(its `session_search`, `web` and `team` parts follow the request's tool list), the block ends
the system prompt after the memory block; the tool is registered for the top level and subagents in every mode (its
permission key `knowledge` is in every mode's allow list, so it asks only under a user rule; it is a read in plan mode).
After `SessionStarted` a build is queued (`extract_project` over `Store::files()`, `extract_memory`, the backfill: this
project's newest 500 prompted sessions with their trace files read by `knowledge::read_trace`, 50 per `apply`, a session
skipped when its turn and record counts are unchanged). Every write goes through one worker that runs jobs in order on
`spawn_blocking`; the turn never waits for it. The engine observes the raw `Op::UserInput` text (before `@file`
expansion) at `TurnStarted`, each trace `Call` record (paths split by `ExtractConfig::accepts` into accepted and
`refused`, F10; changed files re-extracted with `extract_files`; `File` nodes the store already has dropped from the
call's batch), the top-level `TurnVerdict`, `TurnFinished` with the last assistant text, `SetTitle`, and `/memory
approve` (re-reads the memory files). `KnowledgeUpdated`: §5 (held during a turn, never for the start build).
**Retrieval at the start of a turn** (RETR, `retrieve.rs`, `run.rs::with_knowledge`): a
turn started by `Op::UserInput` (and a subagent's task) has its message's names looked up on the project store
(`retrieve::for_message`: exact key, path keys or label of the identifier-shaped tokens, capitalised words, paths and
joined word pairs; a package or module for a plain word; else `find` hits whose label holds two of the message's
distinctive words; structural kinds only, never the team or another project's store) on `spawn_blocking` under
`retrieve::TIME_LIMIT` (200 ms). The best hits (at most 5, `knowledge.retrieve_tokens`, 400) are appended to that user
message as a `<project_knowledge>` block, stored with it: the system prompt and every earlier message are unchanged, so
the cached prefix holds. Each outcome is one trace `note` (`knowledge: N hits attached (… bytes, … ms)` or `knowledge:
nothing attached (no good match | no map this session | time limit | lookup failed, … ms)`); an attachment emits
`AgentEvent::KnowledgeAttached`. `raw_prompt` and `hae_protocol::text::without_knowledge` cut the block where the
person's text is wanted (observations, the TUI and web transcript, ACP). The block makes no `call` record: it is never
evidence for the verdict.
`find` ranks the nodes holding every term and falls back to any term; a name resolves as a key, a project path (the
`pkg:`/`mod:`/`file:`/`doc:`/`docarea:` key), the one lowest-level node with that label, then by terms (KC6). The model tier (`ProviderTier` over the engine's provider, `knowledge.model.model` or the finished turn's
model) exists only when a person is there (`EngineDeps.questions`) and `knowledge.model.mode` is `turn_end`; it runs
after a completed top-level turn outside plan mode, on a spawned task the next `UserInput`/`RunCommand` aborts (nothing
applied), stops for the session after 3 failures in a row, and not over `max_tokens_per_session` (`/knowledge status`
shows `on`/`off`/`over_budget`/`stopped`, the last outcome, rejected items). `CallGate` raises `keys::KNOWLEDGE_FILE`
(`knowledge::write_ask`) for an `edit`/`write` into `<data_dir>/knowledge` or a non-read-only `bash` command naming it
(`memory::touches` with that folder), like `memory_file`. `/knowledge` (`commands/knowledge.rs`, `Busy::Now`; `rebuild`
runs through `Op::KnowledgeRebuild`, queued behind a running build) prints the map as a tree, `open`/`find`/`path`/
`recent` answers, `status`, `reject <id>`.

**Team** (TK4, `team.rs`). `Engine::start` takes `EngineDeps.team` (a test's double) or opens the
configured and joined team (`RepoTeam`: `team.repository`, the clone at `<data_dir>/team/<hash>/repo/`, its
`SqliteStore`), hands its store to `KnowledgeCore::with_team` and its approvals store (`TrustStore::team`) to
`TrustState`; a subagent has no team. A sync (`TeamStore::sync`, then `kanban::record` and the retention pass of
`team.detail_days`) runs on a blocking task at start, every `team.sync_minutes` while no turn runs, and on
`Op::TeamSync`; `TeamUpdated` follows the outbox rule of `KnowledgeUpdated`. At each top-level turn start the
`<team_directives>` block is recomputed (live, verified directives that apply to the session's repository, the team or
a concept the project aligns to; not muted, not held for a `suspicious` title, not from a distrusted account; important
first; `team.directives_tokens`; none in `yolo`/`auto` without `team.directives_unattended`) and frozen for the turn;
`build_request` places it after the memory snapshot and before `<knowledge_map>`. With a team the `knowledge` tool is
`TeamKnowledgeTool` (map or not): team-prefixed keys and `find` with `scope: "team"` go to the team store, answers
framed by `TEAM_FRAME`. The tool, `/knowledge` and `hae knowledge` all ask through `team_read::TeamRead::answer`
(T100): it resolves the names of cards, joins teammates' records to the project's files, symbols, commits and cards at
query time (nothing is copied between the stores), and fills `NodeRef.team` (`state`, `link`, `by`) and
`Opened.records`. After each top-level turn a spawned task waits for the knowledge worker, runs the proposer
(never for a session with a structural or confirmed link), writes its proposed `links` into the project store and,
after the first turn, sends one `CardProposed` through the outbox; `Op::CardLink` writes a confirmed link (author the
person). A session's end (`NewSession`, `LoadSession`, shutdown, `team.idle_minutes`) builds its packet where a person
drives the engine (`trust_screen`) and keeps it pending (`publish: ask`) or publishes it (`auto`). `CallGate` raises
`keys::TEAM_FILE` (`team::write_ask`) for a write into `<data_dir>/team`, like `knowledge_file`.

**The real team path** (TK6). `RepoTeam::sync` asks the forge for
the signing keys of every login of the clone (`state.forge_keys`), syncs, forgets and re-reads the keys of the logins
whose files failed and syncs once more when they changed (audit F4), pushes the packets waiting in the outbox once the
remote answers, then mirrors the scope's issues and pull requests (`team_forge::mirror`; the forge of the team
repository's host, else of the scope's). The sync reads files with one `git cat-file --batch` and stops applying at the
30 s budget (the rest is withheld as `deferred` and applied by the next sync). A session ends for the team at `/new`, a
switch, the last web tab leaving the chat (`Op::SessionLeft`, sent by the host), shutdown or `team.idle_minutes`; the
packet is built after the knowledge worker has stored the last turn (`session_ended_after`), and §6.1's branch rule
(`branch_link`) runs before the proposer and inside the build. The binary is git's `GIT_ASKPASS` for the clone's
network commands when the remote is `https` and a token is held (`askpass`). Every git write on a clone
(`repo::write_with_retry`: a verb, a publish, the outbox) and every sync takes one process-wide lock
(`repo::clone_lock`, WE14): a publish while the session-end sync merged failed on `.git/index.lock` before it.
Several engines (one per web chat) and processes share `<data_dir>/team/<hash>/` (T102-001): `state.json` is written under
that lock; `engine.json` is never held in memory, each change is read, made and written under `engine.lock`
(`change_local`); a kept forge write (`outbox/forge-*.json`) is locked while it is sent.

**Web engine** (WE0-WE14; user guide [`WEB.md`](WEB.md)).
`hae-core/src/web.rs` builds one `WebStack` per process from the `web` config section (`engine_config`: limits,
lists, overrides, `web.server` only when `https` or loopback): one `Net` (the only fetcher: SSRF and address pinning,
redirects re-checked per hop, the declared `HaecceityBot` user agent, `robots.txt` and Content Signals, a politeness
bucket per host, the HTTP cache, the request log), the `Web` engine over it and, with `web.index.record`, the local
index at `<data_dir>/web/index` (with `web.crawl.background`, the crawler as a task of the process). The model gets two
tools, `web_search` (planner → sources → ranking → passages framed in `<web_page>` blocks, with attribution) and
`webfetch` (a page through the same `Net`); both ask before contacting a host (`web_search`'s ask names its hosts,
`contacts:`), an unseen URL that could carry data out always asks, and a query or URL holding a configured secret is
refused before any request. A project layer may only restrict `web` (`hae_config::web::restrict_project`).
`/web` (`commands/web.rs`) and `hae web` (`crates/hae/src/web_cmd.rs`) give status, the log, sources, on/off,
the index and a foreground crawl. The startup lines (registry warnings, the first-use notice once per data directory)
go out as `config: …` errors like every startup warning; the web UI draws them as a warning or a notice, not as a failed
turn (WE14). Every test runs on `hae-fixture-web`; nothing in the tree contacts a real host.

**Reasoning** is stored in `Message::Assistant.reasoning` and sent back only if the model's
`preserve_reasoning_in_history` is set.

**Compaction** (`Engine::compact`, `compaction.rs`): `is_overflow` is true when `last.total_tokens ≥ window −
reserved`, `reserved = compaction.reserved_tokens` or `min(20 000, max_output)`, and only if `compaction.auto`. The
summary is a no-tools request (thinking off, or the lowest effort where the model refuses off, T105-001) with `COMPACTION_PROMPT`/`SUMMARY_PROMPT`, stored as an assistant message;
`Session.summary_index` points at it, and an auto compaction adds `CONTINUE_PROMPT` as a User message. When there is
a trace (V7), the stored summary ends with a harness-written `<trace-digest>` block (`compaction::trace_digest`: the
session's last 8 changed paths and last 8 runs with their exit codes, the last declared check, the running turn's flags;
≤ 600 tokens, pinned by `tests/compaction_digest.rs`), and a `compaction` record marks what left the context. `prune`
(after a turn, only if `compaction.prune`, default false) replaces old tool results with `[Old tool result content
cleared]`, protecting the last 40 000 estimated tokens and acting only above 20 000; results of `skill` calls are never cleared.

---

## 5. Event model consumed by the front ends

The engine is a tokio task (`hae_core::spawn`). Front ends hold an `EngineHandle`:

- `ops: mpsc::Sender<Op>` (capacity 64): `UserInput`, `Command`, `RunCommand`, `Interrupt`, `Steer`,
  `ChangeQueued{nth, text?}` (0.3.2 B0: withdraw or edit a waiting `UserInput`, the `nth` this engine got; `queue.rs`
  answers `QueueChanged` `edited`, `withdrawn` or `started`, under one lock with the loop), `PermissionReply`,
  `SetMode`, `Compact`, `SetAgent`, `SetModel`, `SetThinking`, `Shutdown`, and (CM6) `NewSession`, `LoadSession{id}`,
  `SetTitle{title}`, `CompactFocus{focus}`. A session switch (`NewSession`, `LoadSession`; `Engine::switch_session`)
  saves the session, then continues in the other one as a start would set it up: its id in the session, trust and
  hook managers (the session "always" approvals dropped, the trust approvals kept), its own spill directory and
  trace file, the agent's rules, the plan-reminder state, empty turn records; it emits `SessionLoaded{session_id,
  title, messages}` (a front end replaces its transcript), `SessionStarted`, and runs the `session_start` hooks. MCP
  and LSP servers, the permission mode and the ledger stay. `Interrupt`, `PermissionReply`, `SetMode`
  and a `Command` whose registry entry is `Busy::Now` act immediately (`route`);
  so do, while a turn runs, the forms of `Busy::Wait` commands the web page asks for (`commands::reads_only`:
  `/config`, `/config set`, `/mcp`, `/skills`, `/memory`, `/memory pending`; T74-001), and the Team place's reads;
  its writes (`commands::beside`: `/card`, `/directive`, `/ontology` verbs, `/team` verbs but `share`) run on their own
  thread over a copy of the context, during a turn and, where a person drives the engine, between turns too (T93-003);
  the rest are queued and run one at a time. `Command{name, args}` (protocol 5) is answered by exactly one
  `CommandReply{name, format, text, is_error, data}`; a built-in that is a turn (`/learn`) runs as
  `RunCommand`. A handler's reply may carry follow-up ops (`Reply::then`, CM1+CM2) that the engine runs right after the
  reply as if the front end had sent them, with their own checks: `/mode x` → `SetMode` (yolo refused without
  `--yolo`), `/plan task` → `SetMode{Plan}` then `UserInput`, `/effort l` → `SetModel` (an unverified budget refused);
  every change of the engine's mode (`SetMode`, `/mode`, `/plan`, a plan approval, `/agent plan`) emits
  `ModeChanged{mode}` (UI9, additive under protocol 5; not for the start mode), which the TUI's mode line follows.
  `KnowledgeUpdated{…}` (KC0b, additive under protocol 5): sent when a rebuild, a model-tier pass or a re-read of the
  files a call changed changed the store, and `building: true`/`false` around `/knowledge rebuild`; never for a turn's
  own records or the start build. Never between two events of a turn: while a top-level turn runs (from before
  `TurnStarted` to after `TurnFinished`) it is held and coalesced, then sent; never wrapped in `Subagent`. The TUI
  ignores it, the web UI's Knowledge page refreshes on it.
  A stored `Message::Tool` keeps the call's `is_error` and display `metadata` (`{title, diff?}`, a diff over 64 KiB
  dropped; `run.rs::Display`), both optional in the file and never sent to a model; `restore` shows them on resume.
- `events: mpsc::Receiver<AgentEvent>` (capacity 1024). Per turn, in order: `TurnStarted` → per step
  `StepStarted{step}` → `ReasoningDelta`*/`TextDelta`* → (`Retrying` → deltas again)* → `ToolCallStarted` (all calls
  of the step) → (`PermissionRequested` → `PermissionResolved`)* → `ToolCallFinished` (+ `Reminder` for a
  tool-result note) → `TodosUpdated`? → `UsageUpdated` → `Reminder`? (tool-less step) → … → exactly one
  `TurnFinished{reason}`. At any time: `SessionStarted{protocol_version, …, thinking, reasoning_budget}` (first
  event), `SettingsChanged`, `CompactionStarted`/`CompactionFinished`, `McpStatusChanged`, `Error`.
- Thinking levels (v0.2 U3): `SetModel{model, thinking: Some(b), reasoning_budget}` sets the model, `session.thinking`
  and `session.reasoning_budget` together (`None` budget = `high`); `thinking: None` changes the model only.
  `SetThinking` flips the switch and keeps the stored budget. `build_request` sends the session budget only when it is in
  the effective model's `ModelInfo::verified_budgets` (U0's table), else `models.<id>.reasoning_budget` or the
  table's; a `SetModel` naming a budget its model does not list is refused with an `Error`. `SessionStarted`/`SettingsChanged.reasoning_budget` report that picker budget (`None` when it is not
  sent); the TUI status line shows `thinking off|low|medium|high` (`n/a` on a table model without reasoning). The TUI's
  model picker (v0.2 U4, `/model` or `/models` alone) sends one `SetModel{thinking:
  Some(..)}` and offers per model only `off`, its `verified_budgets` levels and `high` (a model without reasoning: the
  model only, `thinking: None`).
- Right after `SessionStarted`, one `Error{message: "config: <warning>"}` per config load warning
  (`LoadedConfig::warnings`), per `resolve_agents` warning, and for a resumed session whose agent no longer exists
  (`session agent 'x' no longer exists; using 'build'`) (F3). The TUI shows them as toasts, `hae run` prints them on
  stderr (or as `error` lines with `--format json`); the engine also logs them at `warn`.
- Protocol 3 (extensions F4): `Subagent{parent_call_id, session_id, agent, event}` wraps every event of a child
  session started by the `task` call `parent_call_id`, including its own `TurnStarted`/`TurnFinished` and
  `HookFinished`, except its `PermissionRequested`/`PermissionResolved`, which are sent unwrapped with the child's
  `session_id` (subagents, F7a), and
  `HookFinished{id, event, tool_call_id, exit_code, duration_ms, outcome}` reports each hook run, exit 0 included
  (hooks, F6); `event` and `outcome` are snake_case strings (`outcome` ∈ `proceed`/`block`/`continue`/`failed`/
  `timeout`; exit 2 is `block` for tool hooks, `continue` for `turn_end`, `proceed` for `session_start`). A failed
  hook also emits `Error{"hook <id> failed: <reason>"}`. `ReminderKind::Hook` marks a hook's exit-2 message to the
  model (a `pre_tool` block, a `post_tool` note, a `turn_end` continuation).
- Protocol 4 (v0.2 V2): `TurnVerdict{verdict}` carries the turn's evidence verdict (`Verdict{evidence, flags, gaps,
  last_change, last_run, check, changed_files, flagged_paths, backoff_ms, tool_timeout_ms, wall_ms, summary}`,
  `hae-protocol/src/verdict.rs`), sent right before `TurnFinished{Completed | MaxSteps}`, and before `PermissionRejected` when the turn had changed or run something (T99-003), wrapped in
  `Subagent` for a child; `ReminderKind::Verdict` marks the optional advisory reminder. Since V3 the engine
  emits `TurnVerdict` (computed by `hae-core/src/verdict.rs::judge` from the turn's trace records) unless
  `verify.report` is false; `hae run --format text` prints it as one `[verdict] <summary>` stderr line after the
  answer; the TUI ignores it until V5. `ReminderKind::Verdict` is emitted by the advisory reminder (V8, `verify.remind`).
- `TurnEnd`: `Completed`, `Interrupted`, `PermissionRejected`, `MaxSteps`, `Failed{message}`.

Serde: every enum is internally tagged with `"type"` in snake_case (e.g. `{"type":"turn_finished","reason":{"type":
"completed"}}`); `ReminderKind` and the verdict enums (`Evidence`, `Flag`, `Gap`, `CallClass`) are plain snake_case strings;
`ExitStatus` is a snake_case string (`timeout`, `tool_error`, `unknown`, `not_applicable`) or `{"code": n}` /
`{"signal": n}`. The protocol version is `protocol_version` in
`SessionStarted` (§3 "Versions"); consumers that ignore unknown fields (`eval/run.py`, `bench/*.py`) are unaffected.

**Resume** (T29-002): a resumed session's history is not an event. `main.rs` loads the session file and passes its messages
to `AppState::restore` before the event loop, so the transcript shows before the first prompt. No protocol change.

**TUI** (`crates/hae-tui/src/lib.rs::event_loop`): one `tokio::select!` over crossterm events, `events.recv()` and a
render tick; `AppState::apply` folds events into state. Several permission requests can be pending; the dialog shows
them FIFO and closes each on its `PermissionResolved`. Prompts typed during a turn are queued. `Retrying` shows a
banner but the deltas of the failed attempt stay on screen; `Reminder` and `HookFinished` are ignored (`app.rs`). A
`Subagent` event updates the child's line under its `task` row (step, current call, tokens, seconds, or why it waits);
when the call finishes, and after a resume, the row is a summary built from `metadata.children` (0.3.2, SUBAGENTS SA7b).
A child's calls get no rows of their own in the terminal; the page opens to them. `hae run --format text` prints a
child's start, end (`[<agent>] finished: completed, 7 steps, 41 s`) and `Error`s on stderr; `--format json` prints
every child event wrapped.
`eval/run.py`, `bench/summarize.py` and `bench/contamination.py` unwrap one level: child tool calls are counted as
`subagent_tool_calls` (`run.py` also counts children, their tokens and cached tokens, `needs_input` and refusals by a limit), and the contamination scan checks them like the caller's (call ids scoped by `session_id`).

**Host, slots and the web UI** (UI1-UI4b, UI7a-d, UI10, UI11, user
guide `docs/WEB-UI.md`). `hae-host` (`Host`) does what every front end needs: the config with the CLI overrides,
the providers and the main model's key check, the catalogs (models, commands, agents), the session store, and
`Host::spawn` (an engine). Its `Slots` (UI3) holds engines as numbered slots for any number of connections: every
event gets a `seq`, goes into a replay ring and a snapshot, and is offered to each subscriber without waiting for it
(a full queue drops that subscriber and tells it to resync); `session/op` passes the gates: only a subscriber that a
person reads answers an ask, once (-32014 after), a trust decision only from a paired WebSocket that declared a trust
screen, listed the slot's trust items on this connection at least 300 ms before and sends the hash it was shown
(-32020 with the reason otherwise); the engine re-checks the hash. `hae-serve` puts the wire on top: HTTP on
`127.0.0.1` only with one canonical origin (`Host` and `Origin` checked on every request, 421/403), the pairing secret
(5 minutes, single use) traded for a bearer token at `POST /pair` (no cookie), the WebSocket `/ws` and `--stdio`
carrying JSON-RPC 2.0 (WIRE v1: `initialize`, `session/list|open|attach|detach|close|op`, `commands/list`,
`models/list`, `agents/list`, `trust/list`, and since 0.3.2 `attach/put`, `attach/drop` (a person's own bytes, only from
a paired page, held in memory until sent) and `blob/get` (a picture of the slot's own chat); `session/queue_edit` (a person changes or
withdraws a waiting prompt by its `seq`; the slot counts the `UserInput`s it sends, which is the engine's `nth`, and the
engine's `QueueChanged` goes out as `session/queue_changed`); `session/rename` (a person titles any chat of the project: a live one through
`Op::SetTitle`, a closed one in its file, written only while it is still the one read, `SessionStore::retitle`); `team/export` (the
team's board as one HTML page, for a page a person drives; the browser saves it, the host writes no file); notifications `session/event`, `session/prompt`, `session/queue_changed`, `session/resync`,
`session/closed`, `host/sessions_changed`, sent too when a listed chat's state changes), `places/list|edit|open|found`, `folders/list` and `session/move` (below), a strict CSP and the security headers on every response, the embedded web
app (`crates/hae-serve/web/`, built from `ui/`: React 19, TypeScript, Vite; `BUILD.json` names its sources' hash,
shown by `hae --version`) and its licence notices at `/licenses.txt`. The page folds snapshots and events into the
transcript, sends ops, and draws the cards and the Capabilities pages; it is not the gate: every rule above is the
host's. Tests: `cargo test -p hae-host -p hae-serve`, `ui/tools/test.sh`, `ui/tools/e2e.sh mock|real`.

**Places: one engine a project** (SB0 to SB10, 0.3.2). A **place** is a project of the person's list, or
the home. One engine process has one place, because the rows of the isolation that name a config's secret files, the person's `read` rules for commands and the judge of opened files are one a
process (`hae_config::child`, `opened`): with two projects in one, the second load would take the first's away. So no engine changed; a **parent** starts several.

```
the page ── one channel ──▶ the window (hae-app/src/places.rs)   or   hae serve (hae-serve/src/hub.rs)
                              ├─ hae serve --app --parent <version> --no-project     the home engine, always there
                              └─ hae serve --app --parent <version> --sleeps         a project's, at most 4 (PROJECTS_AT_ONCE)
```

- **The parent** holds no chat and does not read the wire beyond the first line. Which engine it starts, refuses, waits for and ends is one table without a process, `hae_config::places::Engines`,
  for both parents. An engine is started by the first line for its place, in the folder `projects.json` has for the id, judged again. It says `!\tidle` and `!\tbusy` and never ends
  itself; the parent ends it after 60 s of rest, or the longest idle one to make room. One that died is started again by the person alone. One of another version runs nothing.
- **The channel to an engine** is one Unix socket pair, its input and output. A line is `<n>\t<wire message>`, `n` one connection of one page, never used twice (`hae-serve/src/mux.rs`, at most 32). A
  page's text with a line feed or a carriage return is refused.
- **`hae serve` is a parent** where no command of the agent reaches its port: `/ws` is the home engine, `/ws?place=<id>` a project's. It checks the pairing token itself; no engine sees it. An
  engine behind it has `--behind <port>` and the transport `Behind`: a person's, paired as the parent's own first line says, never the app's. Where a command can reach the port (another `--port` with the
  isolation on, or the isolation only partly on) it is **one process with one place**, as before 0.3.2 (`SlotsConfig.one_place`). `--stdio` is always that, and so are `hae` and `hae run`.
- **An engine opens the chats of its own place alone** (`SlotsConfig.under_parent`; refused with `not_here`). Nothing but `session/move` changes a chat's place.
- **The home engine is the lobby**: `places/*`, `folders/list` and `session/move` are its methods, for a person's page; an engine with a project answers "method not found".
  `places/list` gives the projects and, of each chat, its id, title, times and place, from one read of the chat files that is kept by their size and time (`ChatHeads`).
- **`<state>/projects.json`** (`hae_config::projects`) is the list: 0600, under a lock, written whole. The one judge, `projects::judge`, keeps the home and what is above it, the places of keys,
  Haecceity's own and the browsers' folders from being a project, by the real path, whoever asks. `--gone <folder>` starts the engine that only shows the chats of a folder that is not there.
- **The page** (`ui/src/state/{app,places}.ts`) has one client a live place and shows one; the others only say which chats run.

**A chat with no folder** (`LoadedConfig.no_project`) is an engine whose project is an empty folder of Haecceity's own, `<data_dir>/no-project/` (an empty `.git` in it; not empty: it does not start),
and whose working folder is the home. The loader knows it by that folder and turns the team, the language servers, the knowledge core and project extensions off, above every layer. So:

- **Every folder is outside** and asks (`check_external`). A folder ask has no `always` and `metadata.once` (`home`, `keys`, `holds`, `pattern`) for the home, above it, a place of keys
  (`places::guarded_places`), one that holds one, or a name that reads as a pattern: **in every chat, of a project too**. There `list` gives one level; `glob` and `grep` of such a folder, or with none named, are refused unasked.
- **A command asks once, with its folder** in `metadata.workdir`. What it can reach is what any allowed command can: the home but for the isolation's rows. With no folder named it runs in the home.
- **Manual and Plan alone**, refused elsewhere at the host and in the engine; another one from the start or the config becomes Manual, and the chat says so.
- **Nothing in the home speaks as a project's**, and Haecceity writes nothing into the empty folder: `/init`, `/learn`, `/diff`, `/review` and `/security-review` answer "this chat has no folder". Hooks run in the home without `HAE_PROJECT_DIR`.
- **No copy of a file is kept** (every file is outside), so going back puts none back; an edit's ask carries `metadata.kept: false`. **It cannot be forgotten**: `/knowledge forget` needs the store.
- **`session/move`** gives a chat at rest to a project, once: `project` and `moved` change in its file and nothing else. No answer goes with it.

`hae`, `hae run` and `hae serve --stdio` in the home are not this: there the home is the project, read without asking (`home_warning`).

**Terminals in the page** (TM1 to TM5, 0.3.2; `crates/hae-serve/src/term/`, `ui/src/terminal/`). A paired page may open a
shell of the person's own account, in the project's folder (the home in a chat with no folder), under the chat (`terminal/open|list|attach|write|resize|ack|
rename|close`). **Rule R2: nothing in the engine can reach a terminal, by construction.** A terminal has no `Op`, no
`AgentEvent`, no tool, no slash command, no hook event and no MCP surface; its code is in `hae-serve`, which only the binary
links, so the engine cannot name it. Pinned by `only_the_binary_depends_on_hae_serve` and
`the_engine_has_no_terminal_op_event_tool_or_command` (`crates/hae-serve/tests/term.rs`): a new op, event, tool or command that
names a terminal fails there, and is not to be added. What a terminal prints is hostile text: the page draws it in a frame with
an origin and a policy of its own (`hae_protocol::page::FRAME_POLICY`). Its bytes are in memory only (the last megabyte), never
logged, never in a session file or a trace. A stdio connection, one that answers asks by itself and an unpaired one get none; a
terminal belongs to the pairing that opened it. The two bridges to the chat are the person's: a command of the chat is put in the
prompt line without its newline, and chosen output goes into the message box as text. **Known limit:** the first terminal of a
browser is opened after a yes on the page, and nothing asks at the server (where `hae serve` runs): who holds the page's token can
open one. `hae serve` says so once a pairing in its own output, and `terminal.enabled: false` in the person's config switches them off.

**The folder chooser** (SB6, 0.3.2; `crates/hae-host/src/folders.rs`). The home engine (the one with no project) gives a paired
page in a browser the names of folders, one level a call (`folders/list`), and takes the folder a person chose (`places/open`,
`places/found`). Only the home and its disks are walked; a place of keys, Haecceity's own and a browser's folders, a hidden folder and
a link that leads to one are never named, and the answer for a refused folder is the same whether it is there or not. Every folder is
judged again when it is opened (`hae_config::projects::Judge`), and opening one gives no trust. The chooser is there exactly where
terminals are: a server with none offers nothing, and with `terminal.enabled` or `folders.browse` false a page opens only folders that
have chats. The desktop app has the system's chooser and is refused all three. The names reach no model, chat, log or trace; each folder
a page opens is said in the terminal of `hae serve`. Limits: 200 names, 10,000 entries, 2 seconds, two reads at once.

**The desktop app** (DA1 to DA7, 0.3.2; `crates/hae-app`). `hae app` starts the program `hae-app`, which shows the same page in the
system's web view. It starts one engine a place, shared by its windows (`places.rs`): `hae serve --app --parent <version>`, with `--no-project` for the
chats with no folder, else in the project's folder with `--sleeps`; each on one end of a Unix socket pair given as its input and output (`hae-serve/src/app.rs`). A page names
a place by the id of the list (`projects.json`), never by a folder; the window reads the folder from the list and judges it again. It ends an engine
idle for a minute, and the longest idle one when a project more is asked for than may be awake (`hae_config::places::Engines`). Nothing listens and there is no token: the engine takes that connection for a person's front end
because of how it was started, so every rule for a paired page holds and no rule is new. The socket leaves the engine's input and
output before any child starts. The window does no more than carry lines, open dialogs and links: it has no wire method of its own.
A second start hands its folder to the running copy over a private socket (`one.rs`) and ends; the folder becomes a project in the window in front. A command of the agent can neither
start the app, reach its sockets nor change its files (`hae_core::isolation`, `PERSON_VERBS`).

**New versions and updates** (UP1, UP2, 0.3.2; `crates/hae-host/src/update.rs`, `crates/hae/src/update_cmd.rs`, `crates/hae-serve/src/update.rs`).
`update.rs` is the one file that names the addresses of the public repository and the one that asks them. **Only a person starts an update**, and
nothing installs by itself: a check only ever changes a line of text.

- **The release mark.** `HAE_RELEASE=1`, set at build time by `release.yml` on its build step and nowhere else, makes a program a release. Without it
  `Updates::here` is `None`: no question, no notice, `hae update` refuses. A build with debug assertions ignores the mark and knows only
  `HAE_UPDATE_TEST_BASE`, which must be `http://127.0.0.1:<port>`; so no test can reach the repository.
- **The check.** `HEAD https://github.com/rpribau/Haecceity/releases/latest`, redirects not followed; only its `Location` is read, and it must be the page
  of a release with three plain numbers. The user agent is `Haecceity`, with no version and no token. It runs in the engine's own process, behind the
  start of the terminal UI and behind a person's `initialize`, at most once in 24 hours for the account (`checked_at` is written before the request),
  never at the first start (which says the sentence of `FIRST_START`), in `hae run`, `hae acp` or `serve --stdio`, with `update.check: false`,
  `HAE_NO_UPDATE_CHECK` or `CI`, or under a session. What it finds is said at the next start or connection.
- **The stamp**, `<state_dir>/update.json`, holds the last attempt, the last answer and whether the first sentence was said. It is read as hostile: anything but what
  `hae` writes is no stamp. `update.lock` beside it is held by a check and by an update and holds that program's process number; it is removed once that process is gone, or after fifteen minutes (T140-003). The default state and data folders are no-write rows too, whatever a session's `XDG_*` say. With nothing newer and a desktop app of another version beside `hae`, `hae update` runs the running version's installer (T140-002).
- **The update.** `hae update`, or `update/start` from the app, checks that the program on disk is still this one, asks again, refuses what is not newer, fetches
  `install.sh` of that tag into memory and gives it to `/bin/sh -s`, started directly and not through the launcher, with an environment made from nothing: the folder of the
  running program, the version, a fixed `PATH`, the proxy variables, `HAE_NO_APP=1` when there is no `hae-app` beside it; never a download address or a
  certificate variable. The proof is that the new `hae --version` answers the new version, not the installer's exit code.
- **Who may.** `update` is a row of `PERSON_VERBS`: refused under a session, a forced ask in a command. On the wire (additive, wire 1) `InitializeResult.update`
  (`latest`, `install`, `tell`) goes to a person's page only; `update/start` takes no parameter and is accepted from the `App` transport alone
  (`gate::update_start`), never a browser, stdio or a connection that answers by itself, since a pairing token is not a person; `update/ended` says how it ended.
- **The window** (`crates/hae-app/src/again.rs`) believes its own look, not the page's verb `u`: it opens again, on the project of the window in front, only when `hae` and `hae-app` both answer
  one version that is not its own.
- **The launcher's policy only grows.** On macOS a running engine starts its children through the program on disk, which after an update is the new one.
  So a field of `hae_config::child::Policy` and an argument of the launcher are added with a default, never removed, renamed or given another meaning: a
  field the new launcher does not know would be dropped with the rule it carried. A policy it cannot read is refused (exit 126), never run open.

**ACP** (`crates/hae-acp`, UI6): `hae acp` speaks the Agent Client
Protocol v1 on stdin/stdout for an editor. It is one connection on the host's `Slots` (interactive, never paired, so
no trust decision and no allowing answer to a `project_code`/`mcp_project_server` ask can come from it); one ACP session
is one slot. `session/new` and `session/load` (which replays the saved transcript first) answer with the modes
(`manual`, `accept-edits`, `plan`, `auto`; never yolo) and config options (mode, model, thinking level); then the
commands (engine and turn commands; `/new`, `/resume`, `/branch` are the editor's) and one line per pending trust item
("approve it in `hae` or `hae serve`"). A prompt is `UserInput`, or `/name args` by the catalog (`Command`,
or `RunCommand` for a turn); it answers at `CommandReply` or `TurnFinished` (`completed` → `end_turn`, `interrupted`
→ `cancelled`, `max_steps` → `max_turn_requests`, `permission_rejected` → `refusal`, `failed` → an error).
`session/cancel` is `Interrupt`. Deltas become message and thought chunks, tool events `tool_call`/`tool_call_update`
(diffs as fenced text), `TodosUpdated` a plan, the verdict a last chunk with `_meta.hae.verdict`.
`PermissionRequested` becomes `session/request_permission` in its own task: only an offered allowing option
approves, anything else (cancelled, an unknown id) rejects; a `PermissionResolved` withdraws it. The editor's MCP
servers, file system and terminal are not used. Lines over 4 MiB end the connection.

**Headless** (`crates/hae/src/main.rs::headless`): the answers to asks come from `hae_core::Responder` (UI5,
`crates/hae-core/src/responder.rs`; the same policy answers a server slot opened with `auto_respond`, through
`hae-host/src/auto_respond.rs` and the slot reader, which never approves; the table of what an unattended run approves is
`crates/hae-core/tests/responder.rs`). `--format json` prints each `AgentEvent` as one JSON line;
`--format text` (default) prints the answer on stdout and tool/error/retry notes on stderr. Stdout (answer, plan, a
plan run's question) is the model's text as written; every stderr note shows model-, tool- or project-supplied text
through `hae_tui::visible` (one line per field, multi-line messages line by line), so no escape sequence, control or
bidi mark reaches the terminal from it (T40-009). A prompt `/name args` (`first_op`, CMD-P0) is looked up in the
slash-command registry first (name or alias, any case, `_` = `-`): an engine command is sent as `Op::Command` and its
`CommandReply` ends the run (where no person drives the engine, `/card close|comment`, `/team sync` and `/knowledge
rebuild` finish first and the reply says how it went, `commands/finish.rs`, T99-001; exit 0, 1 when `is_error`; text on stdout, an error on stderr, both with every control, bidi and invisible character escaped one by one, T43-008), `/learn` as
`Op::RunCommand`; a TUI-only command, `/learn` without its agent, and a name neither the registry nor `command.*`
knows exit **2** with `unknown command /x; did you mean /y?` and no request. A configured command is sent as
`Op::RunCommand`; a `/path` (a name with another `/`) is a prompt. Permission policy:

- a refusal is told to the model and the turn goes on (T103-002): every ask that is not approved is answered
  `Reject{feedback}` with `refused: nobody is at the keyboard in this run …` (`responder::REFUSED`), in every mode;
  without `--auto` that is every ask. Nothing is loosened: each later call meets the same guards. 30 refusals with no
  call that succeeded between them (`REFUSED_STOP`) end the turn, exit 3;
- trust items are never decided headless (they open no ask): a pending one stays pending, `--format text` prints
  `[trust] pending <kind> <id> (approve it in the TUI: /trust, or allow it in a non-project config)` and its detail
  lines on stderr, `--format json` the `trust_pending` event (F1, T24-001; approve such code with an `allow` in a
  non-project layer, e.g. `HAE_CONFIG_CONTENT`, or remember it in the TUI); a `project_code` or
  `mcp_project_server` ask that still reaches the responder is rejected `[permission] rejected <key> <patterns>`;
- a `doom_loop` request whose call already failed ≥ 2 times is rejected with the last error and advice, in every mode;
  the 5th such rejection of one call signature (`DOOM_STOP`) is sent without feedback and ends the turn;
- with `--auto`: `Once`, except a **forced ask** (T47-001), which `--auto` rejects like a plain run. What
  `--auto` answers is one table, `hae-core/src/permission.rs::UNATTENDED`, read through
  `responder::unattended(permission, patterns)` (first matching row; a key with no row, an MCP tool, is `Once`):
  `project_code`/`mcp_project_server` reject; `memory_file`, `knowledge_file`, `team_file` reject with their own
  words in every unattended mode; `bound_file`, `exit_plan`, `ask_user`, an all-projects
  `session_search`, an `edit` of the trust store or a config file (`permission.rs::guarded_edit`: `in_store` or
  `CONFIG_FILES`, any case), a `read` the built-in rules ask (`guarded_read`: `*.env`, `*.env.*`, not
  `*.env.example`), or an `edit` of such a file (T95-003), are refused, and `--format text` prints
  `[permission] rejected <key> <patterns> (--auto never approves this; answer it in the TUI)`; ordinary `edit`,
  `bash` (marked ones too: under `--auto` any command runs, so the marker adds nothing), `external_directory`, reads
  and every other key stay `Once`. The unit test `permission.rs::unattended_table_covers_every_key` reads every key of
  `hae_protocol::keys` and every bash marker from the source and fails when one has no row, or when an ask the
  interactive modes force (`yolo_keeps`, `is_marked`, a built-in rule narrower than `*`) is answered `Once` outside
  its listed exceptions (marked bash, the doom rule). Trust items (`team_key` included) open no ask, so they never
  reach the table. A server slot of an `auto_respond` connection (`hae-host/src/auto_respond.rs`) uses the
  policy without `--auto` and never approves;
- `allow`/`deny` rules from the config apply either way;
- start mode `--permission-mode` or `auto` (`tui.permission_mode` is ignored); in plan mode (`--permission-mode plan`,
  `--agent plan` or the user's `default_agent: plan`) every ask is rejected with feedback
  (`responder.rs::PLAN_REFUSED`, which names the tools and the `bash` commands that do run), or for a `bash` command, `read`,
  `grep`, `glob` or `list` what was refused and why (T108-002) (trust items open no ask). With
  `--auto` a plan run may also read outside the project (`external_directory` is answered `Once`, nothing else;
  T103-003); it stays a plan: edits and commands that write are denied before any ask.
  The model is told that the run ends at `exit_plan` and that a question is answered in words (`PLAN_ALONE`, T108-003).
  `exit_plan` and `ask_user` are rejected without feedback, so the turn ends `PermissionRejected` (exit 0, as the plan or
  the question was delivered) and `--format text`
  prints the plan (`metadata.plan`), or `[question] <question>` and one `  - <option>` line per option, on stdout.
  Neither is ever answered `Once`, `--auto` included (v0.2.1 W3, P3).

**Exit codes of `hae run`** (`after_help` of `Command::Run`): `0` turn finished (`Completed`,
`Interrupted`, `MaxSteps`, a plan run that ended with its plan or question); `1` a rejection that delivered nothing, turn `Failed` (includes no answer after the reminders), engine stopped without
`TurnFinished`, or a startup error (config, API key, model id, session); `2` invalid command line (clap), an empty prompt, or `hae` alone without a terminal; `3` the
doom stop, or 30 refusals in a row; `141` standard output was closed (`hae … | head`, T103-007); `4` the declared check failed (a `verify.command` or `--check` `Check` in the `TurnVerdict`
that did not exit 0; V6; a hook's check never changes the exit code), or, with `verify.strict` (V5), the verdict is
`failing`, `unchecked` or `no_change` (3 wins over 4; a turn without a verdict never exits 4). After the turn, `shutdown` sends `Op::Shutdown`, waits up to 5 s, then
`stop_background_jobs` (SIGTERM, then SIGKILL after 500 ms, to process groups `bash` left running).

---

## 6. Configuration

**Format:** JSONC (comments and trailing commas), OpenCode-compatible subset. File names `hae.json` and
`hae.jsonc`; if both exist in a directory both are loaded, `.json` first. Every struct is
`#[serde(default)]`; unknown keys are ignored, and an unknown **top-level** key is reported as a warning naming the key
and the file (`LoadedConfig::warnings`, emitted by the engine as `Error` events at startup and logged at `warn`); a type error reports the JSON path
(`ConfigError::Invalid{at}`). An optional top-level `version` declares the schema version (§3 "Versions").

**Layers, lowest → highest** (`hae_config::load`):

1. Built-in defaults (`Default` impls in `schema.rs`).
2. Global: `<config_dir>/hae.json(c)`, `config_dir` = `$XDG_CONFIG_HOME/hae` or
   `~/.config/hae` (macOS too); then `<config_dir>/mcp.json`, the servers `hae mcp add` writes (only its
   `mcp` key is read; never read from a project directory; MC4, [MCP.md](MCP.md)).
3. `HAE_CONFIG=<path>` (relative to cwd, `~` expanded).
4. Project: each directory from the git root (nearest ancestor with `.git`, dir or file) **down to** cwd; deeper wins.
   Without a git root, cwd only. Below the root's own files, other tools' project files at the root (`.mcp.json`,
   `.cursor/mcp.json`, `.vscode/mcp.json`) are read as project layers holding only `mcp` (MC5,
   `hae_config::import`; [MCP.md](MCP.md#importing-servers-from-another-tool)).
5. `HAE_CONFIG_CONTENT=<inline JSONC>`.
6. CLI flags: `--model` → `model`, `--agent` → `default_agent` (`LoadOptions::cli_overrides`).

Markdown files and plugins add layers inside this order (below); `load.rs::ordered` produces the one list.

**Provenance (S1).** `LoadedConfig::key_layers` maps every dotted leaf key of the merged config to the layer that
last set it, recorded after the project rule has dropped what a project may not set (a dropped key keeps the
earlier layer's origin, and the warning says why) and after `tui.permission_mode`/`command.<n>.agent: plan` are
refused; `LoadedConfig::layer_of(key)` answers for a key or anything under it (`None`: the built-in value).
`LoadedConfig::substitutions` keeps each `{env:}`/`{file:}` value with its placeholder so a reply that shows config
text puts the placeholder back. `/config` data serves this as `settings` rows (`{key, value, default, origin, path,
project_restricted}`), `/permissions` rules and `/mcp` servers carry `origin` and `path`; the contract is
the row shape above. Values are written per key (names of headers and env, a provider key as
`{set, variable}`, never a value), then scrubbed; every key of `Config` is a row or in `commands/config.rs::NOT_SHOWN`
(a test walks the schema).

**The settings page (0.3.2).** One table, `hae_config::settings::ROWS`, says for every
key of the schema: its kind and bounds, its class (`Direct`, `Confirmed`, `Never`) with the direction that tightens
(going that way is always direct), when a change applies (next chat, next start, now), what a project may do with it and
whether the page offers it (`page`). A test walks the schema, so a new key without a row fails. The page's rows are
words over that table (`ui/src/pages/settings/rows/<section>.ts`); the host decides, the page only draws.

- **Reading:** `settings/get` serves each row with its value, the person's own value and its hash (`h`), its origin and
  the state of the file; a secret is `{set: true}`.
- **Writing:** `settings/set` (`hae-host/src/settings.rs`) loads the person's files before and after the change set in a
  private folder and compares every row of the table, so a change is classed by what it does, not by its name; then an
  invariant holds whatever the class (isolation never off, no YOLO, no key to a new host, no server or signed-in forge
  moved in place, no new `{env:}`/`{file:}` but the host's own reference to a typed secret). A direct change is written; a confirmed one answers a view the host wrote
  and its SHA-256, taken back by `settings/confirm` once, on the same connection, between 300 ms and 120 s later, after
  the same decision was made again. A change set carries the `h` it was decided on and is refused when the file moved.
- **Where:** `hae_config::write` edits the person's `hae.json(c)` in place (comments kept), one server at a time goes to
  `mcp.json` (`mcp_write`), a chosen certificate to `forge-ca/` (`forge_ca`). Never a project's file.
- **A server's secret (ST7a):** `secrets/set {path: ["mcp", <name>, "headers"|"environment"], name, secret}` writes the
  value to `<data_dir>/secrets/<32 hex>` (0600, folder 0700, `hae_config::secrets`) and `{file:…/secrets/<id>}` in the
  person's server entry, keeping a word such as `Bearer ` before it. A name the server has is direct; a new one, and any
  variable that loads code (`hae_core::loads_code`), is confirmed: until then the value is only in the connection's
  memory. `secrets/remove` writes the entry without the reference, then deletes the file. The reply is `saved` and the
  log's entry, never the value; `SettingRow.unset` lists the names with no value. The invariant holds for the entry in
  effect: the person's own, the address or program unchanged, not outside the isolation. The folder is in
  `permission::credentials_in` (tools and commands denied in every mode, the kernel policy built from it).
- **The log:** `hae_config::settings_log` appends every change of any surface (page, `/config set`, `hae` commands) to
  `<state_dir>/settings-log.jsonl` with its old and new value, secrets scrubbed; `settings/undo` plans the reverse as a
  new change, and a weakening a surface has not shown is said at its next start (`start_notice.rs`).
- **A file that does not load** changes nothing: new chats keep the last configuration that loaded, and the page and the
  terminal say where the mistake is in fixed words, never quoting the file.
- **The words:** no sentence the page, the terminal or an error shows tells a person to edit a file or names a key for
  something the page can change; `ui/tests/no-file-instructions.test.ts` reads the string literals of `ui/src` and of the
  crates and fails on a new one, with the exceptions and their reasons in `no-file-instructions.allow.ts`.

**Writing one key from the terminal (S2).** `/config set <key> <json>` is the older path, for a closed list of keys:
`hae_config::write::set_key` edits `write::user_file(LoadedConfig::user_dir)` (your `hae.jsonc`, else an
existing `hae.json`) in place through the `jsonc-parser` CST (comments, order and formatting kept; the edit must
parse back to the value), atomically (temporary file + rename, mode kept, 0600 when created), and refuses a symbolic
link, a non-regular file and a group- or world-writable one. The keys are a closed `match` in
`commands/config.rs::allowed` (`model`, `ui.favorite_models`, `fallback_models`, `default_agent`, `tui.permission_mode` but never `yolo`,
`knowledge.model.mode`, `knowledge.model.model`, `knowledge.enabled`, `compaction.auto`, `learn.ledger`,
`lsp.enabled`, `verify.remind`), each value checked for its type and, for models and agents, that it exists. Two gates
decide who: the engine answers it only with a person at its front end (`CommandCtx::config_write` =
`EngineDeps::trust_screen`, false for `hae run` and auto slots), and `hae serve`'s host passes it only from a
paired, interactive connection with the trust screen in a slot a person drives (`hae_host::gate::config_write`;
never stdio, so never ACP). A model has no path to `Op::Command`. New chats of `hae serve` load the config again
(`Host::with_reload`, `Host::current`), so the change applies to them; the page's **New chat** opens a new slot for
that reason (the engine's `Op::NewSession` keeps the config it was opened with). The host also hands its reload
options to each engine (`EngineDeps::config_reload` → `CommandCtx::reload`): bare `/config` then reads the files
again and serves each scalar row from them, with `this_chat` where the open chat loaded another value (UID-W7).

**Markdown agents and commands** (F3, design `V0.1-EXTENSIONS.md` B1): each `*.md` file directly in an agents or
commands directory is a layer `{"agent": {name: …}}` / `{"command": {name: …}}` of its own (`discover.rs`), with
the origin of its directory. Global files (`<config_dir>/{agents,agent,commands,command}/`) follow the global JSONC;
each project directory's files follow its JSONC, `.claude/{agents,commands}` < `.opencode/{agent,agents,mode,modes,
command,commands}` < `.hae/{agents,commands}`, each sorted by path. The user's `~/.claude/` and
`~/.config/opencode/` are never read. Frontmatter fields map to `agent.<name>.*` / `command.<name>.*` (OpenCode V1
and V2 aliases, Claude Code `tools`/`disallowedTools` as permission rules before the file's own); a file that fails
to parse or to deserialise alone, has an invalid name, or has an unsupported field that could restrict tools is
skipped with a warning. No `{env:}`/`{file:}` substitution in markdown files. `extensions.project: false` (decided by
the non-project layers only) skips every project directory and drops project layers' `hooks` and their
`lsp.servers` entries that set `command` or `env`, with one warning per layer.

**Skills** (F5, design `V0.1-EXTENSIONS.md` B2, `hae-config/src/skills.rs`): a directory holding `SKILL.md` under a
skill root is one skill. Roots, lowest precedence first: `<config_dir>/skills/`; for each project directory (git root
→ cwd) `.claude/skills/`, `.agents/skills/`, `.opencode/skills/`, `.opencode/skill/`, `.hae/skills/`
(skipped when `extensions.project` is false); then the `skills.paths` of the last layer that sets it, resolved
against that layer's file (cwd for `HAE_CONFIG_CONTENT`/CLI; a project layer's entries outside the project are
refused with a warning). Search stops at a skill directory, goes at most 4 levels deep, skips hidden directories and
`node_modules`; a later root wins a name clash (warning). Only the frontmatter is read at load (`name` per the Agent
Skills rule, default the directory name; `description` required, cut to 1024 characters; hermes-agent fields `version`, `author(s)`, `platforms`, `tags`,
`prerequisites`, `required_environment_variables`, `required_credential_files`, `metadata` kept in `SkillInfo`
without warnings, SK1); at most 200 skills, by name, are kept (`LoadedConfig::skills`). The `skill` tool lists the
first 12 (descriptions cut to 160) and searches the rest with `query`; it maps hermes tool names (only tools the request offers), paths and
`${HERMES_*}` variables in the loaded text (SK3). The user invokes a skill as `/name [text]` or `/skill name [text]`
(SK4, `run.rs::skill_invocation` → `skill.rs::invocation`): one user message with hermes's activation note, the body,
the folder, the files and the text (`$ARGUMENTS` substituted when the body has it), up to 5 stacked; only skills the
model could load in that request (plus `disable-model-invocation` ones, minus `user-invocable: false`), never under a
built-in's name; `/skills [list|info|reload]` is an engine command (`reload`: a person's command, `PERSON_COMMANDS`;
it takes the skills of the config loaded again and approves nothing). Only ready skills reach the tool (SK2,
`hae-config/src/readiness.rs`): `platforms`, `prerequisites.commands` on `PATH`, required environment variables
by name (checked at discovery into `SkillInfo::needs`), and `metadata.hermes.requires_*`/`fallback_for_*` against the
request's tools (`readiness()`, called by `run.rs::build_request`); `hae extensions` shows `needs: …`.
Installed skills (SK5, crate `hae-skills`) live in `<data_dir>/skills-hub/` and are **never** loaded: discovery skips
any skill folder inside that store, and in a folder with a Hermes `.hub/lock.json` every entry not `builtin` (all of
the folder when the lock cannot be read), with the status `installed: approve it with /trust`. Since TR4 they are
trust items (`LoadedConfig::installed_skills`, `run.rs::skill_candidate`): offered only while approved for their
content, decided on real paths (T43-005), with `bash` on their files refused while pending.
SK6: `hae-skills/src/scan.rs` scans a skill at install, update and inspect
(`dangerous` refuses unless `--allow-dangerous`; the verdict goes in the lock) and `skill_candidate` puts the scan of
the files as they are now in the trust ask's `skill_findings` (drawn by `trust_lines`). The scan is a help, never a
gate: it approves nothing. Loading an approved installed skill with the `skill` tool asks (`permission.skill: ask` for
skills not the user's own: patterns `<name>` and `third-party:<name>`, base rule `skill third-party:* ask` in every
mode, `permission.rs::mode_rules`; the user's own `skill` rule decides) and its text comes in a banner with
`source`/`trust` and the line that it cannot change permissions.
Since TR5 a project plugin is one trust item covering everything it adds. The user's `~/.claude/skills` is read only when listed in `skills.paths`.

**Plugins** (F8, design `V0.1-EXTENSIONS.md` B5, `hae-config/src/plugins.rs`): a directory with `plugin.jsonc` (or
`plugin.json`, or a Claude Code `.claude-plugin/plugin.json`) bundles agents and commands (`agents/`, `commands/`, read
as markdown layers), skills (`skills/`) and, in its manifest's `config`, only `agent`, `command`, `mcp`, `hooks` and
`lsp.servers` (any other key is ignored with a warning, so a plugin cannot change permissions, the provider or the
prompt; `{env:}`/`{file:}` resolve relative to the plugin). Found in `<config_dir>/plugins/<dir>/`, each project
directory's `.hae/plugins/<dir>/` and each layer's `plugins.paths`; `hae_plugin` > 1, a bad manifest or an
invalid `config` skips the plugin with a warning; `plugins.disabled` (any layer) removes one by name; a later plugin
of the same name wins (warning). A Claude Code plugin is read for its agents, commands and skills only (one warning
lists the rest). `load.rs::ordered` decides the one order of every layer and skill root (design C3): a plugin's layers
and skill root go just before its group (global plugins before the global layers, a project directory's before that
directory's, a `plugins.paths` entry before the layer listing it), plugins of one level in name order (a clash between
them warns), so the user's own config always overrides a plugin. A plugin's origin is its location's, or the listing
layer's: a project plugin is project code (its hooks, MCP servers, LSP commands and `` !`cmd` `` commands are asked
through the trust manager; its rules cannot loosen the user's floor and its `{env:}` cannot read the API key, as for
a project layer; it must resolve inside the project, nothing it reads may resolve outside its directory, and a project
layer's `plugins.paths` entries must stay inside the project). `extensions.project: false` skips project
plugins and project `plugins.paths`. Hooks from a plugin get `HAE_PLUGIN_DIR`.

**Merge:** objects merge key by key; arrays and scalars replace. `{env:NAME}` (missing → `""`) and `{file:path}`
are substituted per layer, before merging, relative to that layer's file.

**Directories:** data = `$XDG_DATA_HOME/hae` or `~/.local/share/hae` (`sessions/`, `blobs/<session id>/` the
chats' pictures, `checkpoints/<session id>/` files as they were before an edit, `tool-output/<session id>/` spill files, `traces/<session id>.jsonl` evidence traces, §3); state = `~/.local/state/hae` (`log/hae.log`, level from `HAE_LOG`, default `info`;
`learn/ledger.jsonl`, the failure ledger, §3).

**Trust** (F1, T24-001): a project layer is the repository being worked on, not the user, so it cannot approve its
own code or choose where the key goes.

**Trust items (TR1–TR5 to `TR5.md`).** Project code
never opens a dialog and is never approved by a key typed into one. Every project MCP server, hook, LSP server
(`command`, `env`, `extensions`, `initialization`), `verify.command`, command with `` !`cmd` ``, project plugin (one
item for everything it adds, TR5) and installed skill (hae's store or a Hermes hub install, TR4) is a
`TrustItem` (`hae-protocol/src/trust.rs`) built by `trust_store.rs::TrustContext` and decided by
`trust_state.rs::TrustState::check`, in this order: a non-project rule (`deny` → off, unlisted; `allow` → approved
`by rule`), a session decision, a remembered one (the store, read once at start, unless revoked this session), else
pending (`rejected` holds for the session). Every decision is for the item's definition hash (`item_hash`: SHA-256
of `hae-trust-v1\n` + sorted-key JSON of the typed item, the bound files' hashes included); `check` runs again
right before every start and run (the run-time re-check), so a changed definition or file is pending again. A
pending item does not run, opens nothing and holds no request: it is announced once per hash with
`AgentEvent::TrustPending { item, hash, changed, content_not_bound, request }` (env values read with `{env:}` shown
as `{env:NAME}`, header values only hashed), every change of the list is sent as `AgentEvent::TrustState { items }`,
its MCP server reports `McpStatus::Pending`, and the system prompt gets `MCP server <id> is waiting for the user's
approval` per pending server (`prompt.rs::pending_mcp_lines`). Only `Op::TrustDecide { kind, id, hash, decision }`
(`session`, `remember`, `reject`, `forget`) decides: `Engine::trust_decide` rebuilds the live candidate
(`live_candidate`) and `TrustState::decide` refuses a hash other than the one shown (`changed while you were looking:
…`); an approved server starts at once, a rejected or forgotten one stops. The op router takes every decision first
(`run.rs::TrustRoute::on_arrival`): one from a front end without `EngineDeps::trust_screen` (only the TUI sets it) is
refused with an `Error` (design §8, T42-007); Reject and Forget apply at once, also mid-turn (`TrustState::withdraw`,
then `stop_server`, T42-002); an approval is queued and applied when the turn ends. A project MCP server is started
with `McpManager::start_approved`, whose callback re-checks the item before every launch, restarts and reconnects
included (T42-001), and with its `cwd` set to the item's `cwd_resolved` (T42-008). "Remember" writes `<state_dir>/trust/<sha256 of the canonical root>/<kind>.<id>.json`
(`TrustStore`, tmp + rename, 0600/0700; malformed, linked, group-writable or foreign entries approve nothing and
are listed in `problems`); an `edit` under it asks in every mode (`default_ruleset`). `hae trust list [--json]`
prints the store, read-only. `hae run` (any `--auto`) never decides: it prints `[trust] pending <kind> <id>
(approve it in the TUI: /trust, or allow it in a non-project config)` with the detail lines. A subagent shares the
parent's `TrustState` and handles no ops. `Engine::switch_session` (`/new`, `/resume`) keeps the trust state; a new
process keeps only remembered approvals. `/mcp reconnect|enable` (`Engine::mcp_restart`) re-checks a project
server and never starts one that is pending or rejected. The TUI decides on the trust screen (below). The project
rule and the floor below decide who may add items and rules.

- **The project rule (T27).** A project layer (project config files, project markdown agents and commands,
  project skills, project plugins, and anything a project layer lists: `plugins.paths`, `skills.paths`) may **add**
  items and **add** restrictions. It can never (a) enable a feature that starts a process or sends data which the
  non-project layers left off (`lsp.enabled`); (b) disable, replace, shadow or change an item a non-project layer
  defines: plugin, hook, MCP server, LSP server, agent, command, skill, permission rule; (c) change the parameters
  passed to a process the user approved or that runs unasked. Where a project entry collides with a user item, the
  user's item stays in force and one warning names the ignored project entry. In `load`, `keep_user_items` drops a
  project layer's `mcp.<id>`, `command.<id>`, `hooks.<id>`, `lsp.servers.<id>` entry when a non-project layer
  (global, `HAE_CONFIG`, `HAE_CONFIG_CONTENT`, CLI, a global plugin, a global markdown file) defines that id
  (`<file>: <section>.<id> is defined by your config; the project entry is ignored`; `hae extensions` row
  `ignored (defined by your config)`); of an `agent.<id>` it keeps only `permission`, which the floor below keeps
  from loosening anything. A project skill of the same name as a non-project skill is skipped (`… (yours); the
  project skill is ignored`); so is a project plugin of the same name as a non-project plugin (`<dir>: plugin '<name>'
  is defined by your config (<dir>); the project plugin is ignored`), and a project `plugins.disabled` disables
  project plugins only (T27-002). A project `skills.paths` adds to the user's roots instead of replacing them. A project layer's
  `models.<id>.options`, `tui.keybinds` and `default_agent` are dropped with a warning (T27-009, T27-010, T30-005:
  the user chooses the agent a session starts in, in a non-project layer or with `--agent`); in any layer, an option key
  hae sets itself (`model`, `messages`, `tools`, `tool_choice`, `stream`, `stream_options`) is removed with
  `models.<id>.options.<key> is set by hae itself; ignored`, and the TUI keeps Esc (interrupt), ctrl+c (clear /
  quit) and ctrl+d (quit) bound whatever `tui.keybinds` says (`keymap::LOCKED`).
- MCP servers defined in a project layer are listed in `LoadedConfig::project_mcp_servers`: `Engine::start_mcp`
  starts the non-project ones, then checks each project server (`start_project_mcp`: approved → started, pending →
  `McpStatus::Pending`, rejected or denied → `Disabled`); `wait_mcp` waits only for started servers still
  `Connecting`, so the first request never waits for a person. Commands defined in a project layer are listed in
  `LoadedConfig::project_commands`; one with `` !`cmd` `` is a `command` trust item whose definition is its template
  (`$ARGUMENTS` as written) and the agent it names (`run.rs::command_candidate`); pending, `/<name>` gives `/<name>
  needs approval: open /trust` and a turn that ends `PermissionRejected` at once, nothing runs and no request is
  sent. A project command's `@path` may name files inside the project root only (after symlinks); any other refuses
  the command before anything else (`Error` event, turn ends `Failed`, nothing read or run; T25-002).
- Hooks defined in a project layer are listed in `LoadedConfig::project_hooks`; each is a `hook` trust item
  (`hook_candidate`: event, tool matcher, command, the files it names). `Engine::announce_items` announces the pending
  ones at start without waiting; `runnable_hooks` checks each right before it fires, so a pending or changed hook does
  not run. A `session_start` hook runs at start only when already approved (rule or store). Global hooks are trusted.
  A hook's environment lacks the key's variables (`LoadedConfig::key_names`, T27-004).
- No process hae starts inherits the key's variables or `HAE_CONFIG_CONTENT` (T30-004): `Engine::new` adds
  `LoadedConfig::key_names` and every provider's key variables (`Config::provider_key_names`, PV1) to `hae_tools::hide_from_children`, and every spawn site
  removes `hae_tools::hidden_from_children()` (that set plus `env::ALWAYS`: `HAE_CONFIG_CONTENT`, and the team clone's `HAE_GIT_ASKPASS` and `HAE_GIT_ASKPASS_TICKET`, T48-016): `bash` (and so its background
  jobs) and its `sh -n` check, a command's `` !`cmd` ``, hooks, MCP and LSP servers (the last three get it as their
  `hidden_env` list). Known limit (T31-002): a child can still read hae's own environment (`ps -wwE -p $PPID`,
  `/proc/$PPID/environ`); removing a variable from a running process does not change what those show, and
  overwriting the original block needs `unsafe` (forbidden in the workspace). Documented in EXTENSIONS §11, limit 10.
- What a trust item shows (T30-001, T30-003): MCP items carry `command`, `cwd`, `environment` (local) or `url` and
  `headers` names (remote); LSP items `command`, `env`, `extensions`, `initialization`; `add_origin` writes a value the
  entry read with `{env:NAME}` back as `{env:NAME}`. `hae_tui::trust_lines` renders the summary and one line per
  field, through `hae_tui::visible` (an allow rule, T31-003: only general categories L, M, N, P, S that are not
  Default_Ignorable, and the plain space, are shown as themselves; everything else is escaped as `\u{…}`, runs of
  blanks counted; letters and symbols drawn blank, `render::BLANK_GLYPHS` = U+2800, U+16FE4, U+1D159, are escaped
  too, T32-005); the trust screen's detail view and `hae run --format text` show the same lines. **Trust items** never reach a dialog (TR3): the engine sends `AgentEvent::TrustState`
  (every item with its status), the TUI keeps it in `AppState::trust`, draws the notice line above the editor and the
  `trust N` status segment, and decides only on the trust screen (`hae-tui/src/trust.rs::TrustScreen`), opened by
  the user's own `/trust`, `/mcp` or `/skills` (`commands/trust.rs`, `commands/skills.rs`, `busy: Now`, hidden rows, `Control` class; `/mcp` alone also sends
  `Op::Command mcp` so the engine's list lands in the transcript, `/mcp <action> <server>` only forwards to the engine
  command, and headless `/mcp` is the engine command alone; design notes TR3 decision 17). The screen takes
  every key while open (Ctrl+D still quits), discards pastes, and follows the eight rules of design §5 on the injected
  clock: keys ignored until 300 ms after its first frame (`OPEN_IGNORE`), keys under 10 ms apart dropped and tainting the
  next Enter (`BURST`), the cursor on Reject/Keep at every open, resize, refused Enter and new hash, approve and forget
  acting only after an arrow put the cursor there, a frame drew the end with the cursor on it, 250 ms of silence
  (`SILENCE`) and an unmodified untainted Enter; Reject and Keep act at once. A decision is `Op::TrustDecide` with the
  hash the view showed. While the screen is open no ordinary dialog is drawn (so none is live). **Ordinary asks** keep the single key: approve keys
  (`o`, `1`, `a`, `2`, Enter, with no modifier: a modified variant never approves, T33-003) act only when
  `AppState::approve_live` holds (T31-001, T32-001, T33-001): the last frame drew the front request
  (`AppState::dialog_view` names its id) and its end (`DialogView::since` is `None` when it did not, T35-001), and,
  when the request waits, `app::APPROVE_WAIT` (750 ms) has passed since the later of the first frame of the unbroken
  run that drew its end and the last key event of any kind (`AppState::last_key`, set at the top of `handle_key`
  before the press filter, in `handle_paste` and in `handle_focus`; the key being handled is judged against the state
  before it). So every key, dropped, repeated, scrolling or pasted, restarts the wait. An ordinary ask waits only when
  it was first drawn less than 1 s after a key event (an answer or type-ahead, T33-002), so a lone bash or edit ask
  with an idle keyboard answers at once. A key before that is dropped, not kept; the key line shows `wait…`, or
  `release the keys…` when a key arrived after `since`, and the approve keys dimmed until they act (the state stays
  dirty so the next tick redraws it). For both dialogs: keys sent to a dialog never reach the prompt editor; reject,
  feedback, Esc and scrolling are always live; the TUI requests focus reports (`EnableFocusChange`) and a focus change
  counts as a key event (T35-005). The clock is `AppState::clock` (replaced in tests). A dialog taller than its room
  scrolls and needs its end drawn; a dialog without room for its window, marker and footer says the terminal is too
  small and only rejects or opens feedback (T31-005). Known limits of the
  single-key dialog (a lone ask after a typing pause, the wait measured from hae's write rather than the terminal's
  display, focus only where reported) are EXTENSIONS §11 limit 12.
- Files a trust item names (T31-004, T32-002, T32-004): `permission::bound_files` takes the words of the command from
  `hae_tools::builtin::shell_words` (the tree-sitter-bash parse of the bash permission check: quotes and escapes
  removed, shell punctuation separating words, the script of `sh -c`/`bash -c` read recursively, also
  behind the wrappers of `UNWRAPPED` (`env`, `timeout`, `nice`, `nohup`, `exec`, `command`, `time`) and after `--`
  (T33-004; `env -S` is not read through but marked, T35-003), `$HAE_PROJECT_DIR`
  and `$HAE_PLUGIN_DIR` expanded for hooks as `Hooks::run` sets them, a leading `~`; words with other expansions left
  out) and keeps each that is an existing regular file inside the project (or the hook's plugin directory), by
  canonical path, with its SHA-256 (`file_hash`: streamed, reused while size, mtime, inode and ctime are unchanged; a file
  over 16 MiB is listed as `not checked (too large)` and not bound). MCP/LSP argv go through `argv_files` (each
  element one word); a command that does not parse binds nothing and the ask shows `files not checked: the command
  cannot be parsed`. `shell_words` also returns the first entry of its `UNCHECKED` table that applies (a here-document
  or here-string fed to a shell or interpreter, `eval`, a pipe into a shell or interpreter reading stdin, a command or
  process substitution, another variable or expansion, a glob or brace word, a shell `-c` behind another command,
  `env -S`/`--split-string`);
  `bound_files` stores it as `files[""]`, shown as `files not checked: <reason>` in the dialog, `hae run` and the
  metadata, next to the files bound. The files are part of the item and its hash (`TrustItem::files`), so a changed,
  replaced or missing file makes the item pending at its next run or start; `file_hash` re-reads a file only when its
  size, mtime, inode or ctime changed. `TrustState` records each approved item's bound files; `run.rs::CallGate` asks,
  before every `edit`-permission ask that touches one (`bound_items`, spellings through `real_paths`), the ordinary
  one-key `keys::BOUND_FILE` ask (`trust_state.rs::bound_edit_ask`: metadata `{kind: "edit", file, items, message}`,
  message `edit of <file>: this file is run by the approved <item>; allowing the edit un-approves it`, no "always",
  kept in yolo, rejected by `--auto` since T47-001). `CallGate::ask` decides the edit first (`PermissionManager::denied`): a
  denied edit is refused before the bound-file ask and changes nothing (T33-005); a rejected bound-file ask changes
  nothing. Once both are allowed, `TrustState::unapprove` drops the session approval and marks the item revoked (the
  store file stays; it matches again only if the bytes are reverted), and `CallGate::stop_server` stops its running
  server at once: an MCP server's `McpManager` leaves `Engine::mcp` and is shut down (its tools go; status
  `Disabled`), an LSP server through `LspManager::stop`, which also cancels a start in progress (T35-006); an `Error`
  event says `<item> stopped: <path> may change, so its approval was dropped; it starts again only after a new
  approval`. An item a non-project rule approves is not asked about, but its server is still stopped until the rule
  approves it again. Files a named script reaches, files outside the project and plugin directory, and bash writes
  are not covered (EXTENSIONS §11, limit 9). An item whose definition is over 16 KiB (`MAX_TRUST_ASK`) is refused for
  the session with an `Error` event.
- No local MCP server, project or global, inherits the key's variables (`McpManager::start_hiding` with
  `LoadedConfig::key_names`, T27-011); a variable its `environment` names is set after the removal, so a non-project
  `{"NVIDIA_API_KEY": "{env:NVIDIA_API_KEY}"}` passes the key on purpose (a project `{env:}` of it is emptied).
- The rules that may decide a trust item are a separate `PermissionManager` (`run.rs::Engine::trust`, read through
  `PermissionManager::rules_allow`, which never asks): `default_ruleset()` + `LoadedConfig::trusted_permission` (the
  merged `permission` of the global, `HAE_CONFIG`, `HAE_CONFIG_CONTENT` and CLI layers only), on the keys
  `mcp_project_server` (pattern = the server name) and `project_code` (pattern = the command). Agent rules and project
  layers never reach it.
- T54B: a server of `<config_dir>/mcp.json` (`LoadedConfig::tool_mcp_servers`) is a trust
  item like a project server (`Engine::gated`, `gated_candidate`, the `mcp_project_server` ask with `scope: "user"`),
  its item `TrustContext::user_mcp` (no project in it for a remote server or one whose full `cwd` is outside the open
  project and every repository; else bound to the project root, T89-011) and its approval in `TrustStore::user`
  (`<state_dir>/trust/user/`, chosen by `TrustState::store_of(kind, id)`); it runs with the person's sign-ins, a bound one
  in the project's root (or its `cwd` under it). The catalog's add records the approval. `hae_core::PERSON_VERBS` (CLI) and
  `hae_core::commands::PERSON_COMMANDS` (engine) are the one list each of what acts for the person: a forced `bash`
  ask and a refusal when the process carries `HAE_UNDER_SESSION`; under that mark the TUI, `hae serve` and `hae setup`
  do not start. Every child that runs a model's or a config's code starts in a new session
  (`hae_config::child`: the `hae` binary as launcher, `setsid` then `exec`): no controlling terminal.
- A project layer's `provider` object is dropped before merging, with the warning `<path>: provider settings from a
  project config are ignored (they could redirect the API key)`.
- A project layer's `instructions` entry that resolves outside the project root, and a `{file:}` in a project layer
  whose path (after symlinks) is outside it, are refused with a warning (the `{file:}` is replaced by nothing).
  A `{file:}` into the secret folder (`<data_dir>/secrets/`, ST7a) is never read for a project layer nor in a `hae`
  started by a chat; in your own files one that is missing or not private is an empty value with a warning.
  When the prompt is built, a project `AGENTS.md` or an `instructions` match inside the root that resolves through a
  symlink to outside it, a `.hae/learned.md` (F12) and a project skill's `SKILL.md` (F5) that do, are
  skipped with a startup warning
  (`hae_config::escapes_root`, T25-001). A project markdown
  agent or command file (`.claude`, `.opencode`, `.hae`) that resolves outside the root, a file or its
  whole directory symlinked out, is not loaded: `<file>: resolves outside the project; file ignored`. A project
  markdown command is a project command, so its `@path` follows the rule above. Markdown files get no `{env:}` or
  `{file:}` substitution.
- A project layer's `{env:NAME}` never expands an API key variable (`LoadedConfig::key_names`): every built-in
  provider's (`NVIDIA_API_KEY`, `OPENROUTER_API_KEY`, `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`), every
  `provider.api_key_env` and `providers.<id>.api_key_env` name and every `{env:}` name inside their `api_key` and
  their `headers` (a key sent as a header, T43-003) of a non-project layer (PV1) (global, `HAE_CONFIG`, `HAE_CONFIG_CONTENT`; T27-004).
  Since T48-012 one rule (`load.rs::key_vars`) over the whole layer: the value of every key named `*_env`
  (`forge.<host>.token_env`, `web.sources.<id>.key_env`, `web.server.key_env` too), every `{env:}` in any
  `headers` (remote MCP servers too), and since T48-018 every `{env:}` in a string under a secret-shaped name
  (`text::secret_name`: `api_key`, `mcp.<name>.environment.GITHUB_PERSONAL_ACCESS_TOKEN`, `lsp.servers.<id>.env.API_TOKEN`)
  and in the part of a URL that carries secrets (`text::url_secrets`, what `safe_url` drops: user info, query,
  fragment). The server an entry names still gets the value through its own `environment`/`env`. Such an `{env:}` becomes empty
  with the warning `<dir>: substitution {env:NAME} reads the API key; a project config cannot, replaced by nothing`
  (T25-004). Other variables expand. `LoadedConfig::project_env_reads` holds the names each project entry reads
  (`mcp.<name>`, `command.<name>`, `hooks.<id>`, `lsp.servers.<id>`); the trust items carry them (`env_reads`) and their requests as
  metadata `env_vars` (names only, `null` when none), with `source` (the file that defines the entry) and `plugin`
  (`LoadedConfig::project_origins`, T28-003). The detail view of every trust item starts with a line naming the item
  (`hook <id> (<event>)`, `MCP server <name>`, `LSP server <id>`, `command /<name>`, `verify.command (the check run at
  turn end)`, `plugin <name>@<version> (one approval covers everything it adds)`, `installed skill <name>`), its file,
  plugin and variables (`; reads env NAME`).
- A project layer's `lsp.enabled: true` is dropped with a warning (`… only your config can turn LSP on`, T27-001); a
  project `false` is kept. LSP servers for which a project layer sets anything but `enabled` (`command`, `env`,
  `extensions`, `initialization`) are listed in `LoadedConfig::project_lsp_servers`; each is an `lsp` trust item
  announced at its first start (`lsp.rs::lsp_candidate`, `project_code`
  (pattern = the joined command, metadata `{kind: "lsp", server, command, env, extensions, initialization,
  env_vars}`); `hae-lsp` calls `approve` before the first start, and core answers with `TrustState::check`:
  not approved → the start is refused (`start not approved`, status `Failed`) until a decision approves it, which
  resets the slot (`LspManager::reset`) so the next write of its type starts it. `approve` is called for every server
  the merged config sets anything for but `enabled`; core answers yes for non-project servers, so a built-in from `PATH` with the user's options starts unasked. With
  `extensions.project: false` such project entries are dropped. Every server's environment is the process
  environment minus the hidden names (T30-004), plus its `env`.
- A project layer's `extensions` object is dropped before merging, with a warning, so a repository cannot re-enable
  its own markdown files (F3).
- A project layer can only add restrictions to permissions (E12 as narrowed by T30-006), and may replace the prompts
  of agents the user does not define. It cannot weaken hae's default rules (`permission::default_ruleset`, defined in
  `hae_config::default_rules`: the `external_directory`, `.env` read, config-file `edit`, `doom_loop` and trust asks)
  or a rule a non-project layer wrote (T25-003): the defaults with the spill-dir allow, then
  `LoadedConfig::trusted_permission` plus `trusted_agent_permission[<agent>]` (the `permission` and
  `agent.<name>.permission` of the non-project layers) are the session manager's **floor**
  (`PermissionManager::set_floor`, set in `apply_ruleset`; `run.rs::floor`). Only a non-project rule (or the user's
  answer) lifts a default ask. For each pattern the
  decision is the stricter (`deny > ask > allow`) of the session rules and the floor's last matching rule (no match →
  no constraint); a session "always" approval then answers an `ask`, never a `deny` (T82-001). So a project `allow` at the same key, or through
  a broader pattern, cannot undo the user's `deny`/`ask`, and a project `deny` stricter than the user's `allow` holds.
  `load` warns once per overridden project rule: `<file>: project rule [agent.<a>.]permission <key> <pattern> <Action>
  is overridden by your <Action> rule (a project config cannot loosen your permissions)`, or, for a default no
  non-project rule covers, `… does not lift hae's default <key> <pattern>, … (a project config can only add
  restrictions)` (shortcut: names overrides through the same or a `*` pattern only; narrower patterns are enforced,
  not named). Project markdown agents
  are project layers, so their frontmatter `permission`, `tools` and `disallowedTools` rules are under the same
  floor. A tool the session rules or the floor deny for every pattern (`permission::denied_everywhere`: the last `*` rule denies and no later narrower rule allows or asks, T28-001), and a skill the floor denies by name, is not offered to the model. A subagent's child engine gets its own agent's
  floor, and the caller's floor `ask`/`deny` rules join the inherited restrictions (`child_context`), which are judged apart from the agent's rules:
  the stricter decides, so neither turns the other's `deny` into an `ask` (T82-002).
  `learn` keeps its own re-application of its rules in `resolve_agents`. Every rule of a built-in agent
  (`agent::builtin_rules`: `learn`'s) heads that agent's floor (`run.rs::floor`, T27-008), before the non-project
  rules: so no project rule (general or `agent.<built-in>.permission`) loosens it. The old `plan` agent's lock
  (T29-003, `agent::locked_rules`) is gone with the agent (v0.2.1): plan mode's edit deny is a hard check (below).
- No project input selects a permission mode (v0.2.1 §B4): a project layer's `tui.permission_mode` is dropped with a
  warning; `tui.permission_mode: "yolo"` or an unknown value is dropped with a warning in any layer
  (`load.rs::reserved_modes`), as is a command's `agent: plan`; `plan` is a reserved agent name (`resolve_agents`
  ignores `agent.plan` with a warning; `default_agent: plan`, which only a non-project layer or `--agent` sets, starts
  agent `build` in plan mode, `run.rs::Engine::start`).

**Secrets:** each provider's key is resolved by `ApiKey::resolve` on that provider's config, when `ProviderSet`
first builds it: `api_key`, then each `api_key_env` name in the process environment, then (only `nvidia`) the same
names in `provider.env_file` (relative to the project root, read only when set). An empty `api_key_env` with no
`api_key` means no key and no auth header. A project layer's `provider` and `providers` are dropped with a warning. `ApiKey`'s `Debug` is redacted; the header is sent with `bearer_auth` (marked sensitive).
Provider requests (both dialects, `/models`, discovery) **never follow a redirect**: a 3xx is
`ProviderError::Redirected` naming only the target's scheme, host and port, not retried, because the next hop would
get the key headers, every configured header and the conversation (T43-002). An error response's body is read for
at most `stream_idle_timeout_ms` and 64 KiB, and the server's text kept in an error is cut to 2 000 characters
(also for in-stream `error` events; T43-004).

**Keys and where they are read** (all in `crates/hae-config/src/schema.rs`):

| Key | Default | Read in |
|---|---|---|
| `model` | `nvidia/nemotron-3-ultra-550b-a55b` | `hae-core/src/run.rs` (`Engine::start`); a reference `provider/model` (`Config::parse_model_ref`: first segment a provider id, else the whole string on `nvidia`; `nvidia/<x>` without another `/` is model `nvidia/<x>`); same form in `fallback_models`, `agent.<n>.model`, `command.<n>.model`, `--model`, `/model` |
| `providers.<id>.*` (`dialect` `openai_chat`\|`anthropic_messages`\|`claude_code`, `settings` (read by `claude_code` only: `claude_config_dir`, `max_concurrent`, `claude_code_telemetry`, `extra_usage*`, `upstream_*`; PROVIDERS.md §15), `base_url`, `api_key`, `api_key_env`, `headers`, `connect_timeout_ms`, `first_byte_timeout_ms`, `stream_idle_timeout_ms`, `requests_per_minute`) | built-ins in `hae-config/src/providers.rs`; timeouts from `provider` | `Config::provider_config`, `hae-provider/src/registry.rs::ProviderSet::get`; ignored in project layers (PV1); `{env:}` names in `headers` are key variables (T43-003). Guide: `docs/PROVIDERS.md` |
| `version` | 1 (`CONFIG_SCHEMA_VERSION`) | `hae-config/src/load.rs::load` (warns when newer) |
| `fallback_models` | `[]` | `run.rs::fall_back` |
| `default_agent` | `build` | `run.rs::Engine::start`, `agent.rs::resolve_agents` (must be primary; ignored in project layers, T30-005) |
| `provider.base_url`, `headers`, `connect_timeout_ms` (10 000), `first_byte_timeout_ms` (300 000: wait for the response headers), `stream_idle_timeout_ms` (120 000: between chunks), `requests_per_minute` (30; halved for 60 s after 3 rate limits in a row) | | `hae-provider/src/client.rs::NvidiaProvider::new` |
| `provider.api_key`, `api_key_env`, `env_file` | | `client.rs::ApiKey::resolve` |
| `provider.max_retries` | 5 | `run.rs::call_model` (5xx, timeouts, transport errors; 429 is waited out separately, T17-001) |
| `models.<key>.*` (`context_window`, `max_output_tokens`, `temperature`, `top_p`, `top_k`, `enable_thinking`, `reasoning_budget`, `parallel_tool_calls`, `preserve_reasoning_in_history`, `options`, `prompt_addendum`, `reasoning` (`none`\|`nemotron`\|`toggle`\|`effort`\|`openrouter`\|`anthropic`, PV3), `think_tags` (PV3), `images` (0.3.2: whether the model reads pictures)); `<key>` is the model reference or the bare model id | from the model profile (models.dev snapshot → built-in measured → discovery, PV2); `prompt_addendum` none (text added to the system prompt after the base or agent prompt, for that model only; PV4) | `hae-provider/src/profile.rs::{resolve, from_override}`, `run.rs::{profile, limits, reasoning, build_request, Engine::start}`, `prompt.rs::build_system_prompt`; a project layer's `options` is dropped (T27-009). Guide: `docs/PROVIDERS.md` |
| `agent.<name>.*` (`description`, `mode`, `model`, `prompt`, `temperature`, `top_p`, `steps`, `enable_thinking`, `parallel_tool_calls`, `permission`, `hidden`, `disable`, `instructions`) | built-ins `build`, the subagent `explore` (0.3.2; fixed read-only tools, `instructions: false`), and `learn`, `hae-init`, `hae-review` (hidden, run by `/learn`, `/init`, `/review`); `plan` reserved and ignored | `hae-core/src/agent.rs::resolve_agents` |
| `subagents.*` (0.3.2: `explore`, `parallel`, `parallel_by_provider`, `batch`, `per_turn`, `tokens_per_turn`, `seconds`, `result_bytes`) | `"auto"`, 3, 1 on `nvidia`/`ollama`/`lmstudio`/`llamacpp`/`vllm`, `false`, 8, 200 000, 600, 8 192; out of range is clamped with a warning; ignored in project layers | `hae-config/src/schema.rs::SubagentsConfig`, `load.rs::clamp_subagents`, `hae-core/src/task.rs`. Guide: `EXTENSIONS.md` §6 |
| `command.<name>` (`template`, `description`, `agent`, `model`) | | `run.rs::handle` (`RunCommand`), `command.rs::expand_command`, `main.rs::first_op`; a project command named like a registry built-in (or alias) is dropped at engine start (`commands::drop_reserved`, CMD-P0) |
| `mcp.<name>` (`local`: `command`, `cwd`, `environment`; `remote`: `url`, `headers`; both: `enabled`, `startup_timeout_ms`, `tool_timeout_ms`, `max_output_chars`, `required`, `include`, `exclude`, `prompts`, `resources`, deprecated `timeout_ms`) | `enabled: true`; `prompts` and `resources` `true` (0.3.2 B0, read by MP1 and MP2; a project layer may only turn them off); startup 15 s (connect + first `tools/list`), tool 120 s (each call, later lists), both from `timeout_ms` when set and the new key is not; `max_output_chars` only lowers `tool_output.max_bytes`; `required: false` (true: a failed start ends the turn with the reason; ignored for a project-defined server); `include`/`exclude` are `*`/`?` globs on the server's own tool names (MC1+MC2) | `run.rs::{start_mcp, required_mcp_failure}`, `hae-mcp/src/lib.rs` |
| `permission` | none | `agent.rs::resolve_agents` |
| `instructions` | `[]` | `hae-core/src/prompt.rs::load_instructions` |
| `compaction.auto` (true), `prune` (false), `reserved_tokens` | | `compaction.rs::is_overflow`, `run.rs::turn` |
| `tool_output.max_lines` (2000), `max_bytes` (51 200) | | `run.rs::run_tool` → `ToolContext.limits` |
| `tui.show_thinking` (true), `keybinds` (incl. `messages_first`, `messages_last`, `evidence` = `ctrl+g`, `mode_cycle` = `shift+tab`) | | `hae-tui/src/app.rs`, `keymap.rs` |
| `tui.permission_mode` | none (the TUI starts in `manual`) | the TUI's start mode (v0.2.1 §B4; `manual`, `accept-edits`, `plan`, `auto`); non-project layers only, never `yolo` (`load.rs::reserved_modes`); `hae run` ignores it. The front end passes the start mode to `hae_core::spawn_with_mode` |
| `tui.theme`, `tui.ascii`, `tui.motion` | auto (`COLORFGBG`, else dark); automatic (ASCII when the locale is not UTF-8); `"full"` | `hae-tui/src/theme.rs::detect` (TD0): light/dark, the glyph set, the seconds' step; unknown `theme`/`motion` values warn at load |
| `tui.screen_reader` | false | `hae-tui/src/theme.rs::detect` (`Look.reader`; `HAE_SCREEN_READER=1` does it for one run): no cell changes without an event, each row written once and whole, an ask in one line `Question: … Choices: …`; implies `ascii` and `motion: reduced` (TT2) |
| `tui.mouse` | true | `hae-tui/src/lib.rs::init_terminal` (mouse capture: the wheel scrolls, `app.rs::handle_mouse`), the wheel needs no hint on screen (TD1) |
| `learn.ledger` | true | `hae/src/main.rs::run` (`EngineDeps::ledger`; false = no ledger lines) |
| `verify.trace` | true | `run.rs::Engine::start` (false = no trace file, §3) |
| `verify.report` | true | `run.rs::Engine::verdict` (false = no `TurnVerdict`, no ledger verdict fields; a project layer cannot set it, nor `verify.trace`/`remind`/`strict`: dropped with a warning in `load.rs`) |
| `verify.protected` | `[]` | `verdict.rs::judge` (project-relative globs, `wildcard_match`; a change matching one → flag `protected_written`). `run.rs::Engine::judge_now` adds, of the in-project files the declared check's command names (`Hooks::files`), those `verdict.rs::check_protected` keeps: files the check executes (a command's program, an interpreter's first operand) and test-like files (`*_tests.*` and
`*-spec.*` included, T40-008), never a `-o`/`--output` file and not plain sources passed to a compiler, so a turn that rewrites its own check script or tests is flagged (T38-002, narrowed by T41-002). A project layer's `protected` and `deliverables` extend the lists merged before it (`load.rs`; `[]` removes nothing, T38-001) |
| `verify.deliverables` | `[]` | `verdict.rs::judge` (project-relative paths that must exist at turn end, else flag `deliverable_missing`) |
| `verify.command` | null | `run.rs::Engine::run_check` (V6): `sh -c` in the project root through `hooks.rs::Hooks::run` (hook environment, key variables removed, process group killed), once per top-level `Completed`/`MaxSteps` turn after the `turn_end` hooks; a `Check` record (`verify.command`) that decides the verdict (exit 0 → `verified`, else `failing`) and `hae run`'s exit 4. `hae run --check CMD` sets it (CLI layer). From a project layer: `LoadedConfig::project_verify`, asked once as `project_code` (metadata `kind: "verify"`) at start, never approved by `--auto`; dropped when a non-project layer sets it or with `extensions.project: false`. Off with `verify.report: false`, except that `--check` also sets `verify.report: true` for that run, so an explicit check always runs and decides exit 4 (T38-003). A `turn_end` hook exiting 0 is a `Check` (`hook:<id>`), one exiting 2 past the continuation cap a failed one |
| `verify.timeout_ms` | 300 000 | `hooks.rs::Hooks::run` (kills the check's process group; `timeout` → `failing`; dropped with a project `verify.command` the user's replaces) |
| `verify.remind` | false | `run.rs::Engine::verdict_reminder` (V8: one `<system-reminder>` per top-level turn about to end `unchecked`/`failing` with no declared check, then one more step; a project layer cannot set it) |
| `verify.strict` | false | `main.rs::headless` (`hae run` exits 4 on `failing`, `unchecked`, `no_change`; a project layer cannot set it) |
| `knowledge.enabled` | true | the store, the `knowledge` tool, the `<knowledge_map>` block and the prompt's `## knowledge` part (KC4); false: no core, `/knowledge` says it is off. A project layer may set only `knowledge.exclude` (added to the user's), `knowledge.languages` (only names also in the user's list or the default) and `knowledge.git: false`; every other `knowledge.*` key from a project is dropped with a warning in `load.rs` |
| `knowledge.map_tokens` / `tool_max_chars` | 600 / 6 000 | the map block's budget (0: no block, no tool, no `## knowledge` part) / one tool answer's cap (KC4) |
| `knowledge.hint` | true | the `KnowledgeHint` block on a search for a name the map holds and the last line of an empty `knowledge` answer (SOUL, RETR B); a user key (a project layer's is dropped) |
| `knowledge.retrieve_tokens` | 400 | the budget (bytes / 4) of the map hits attached to a user message (RETR A); 0 turns it off; a user key (a project layer's is dropped) |
| `knowledge.languages` / `exclude` / `git` | `["rust","typescript","javascript","python","go","bash","swift","c","cpp","csharp","java","kotlin","ruby","php","markdown"]` / `[]` / true | the walk's symbol languages (also named in the prompt's `## knowledge` part and the tool description), its extra skips, and the `git log` read (KC2) |
| `knowledge.max_files` / `max_file_bytes` / `max_nodes` | 20 000 / 1 MiB / 200 000 | KC2's walk; `max_nodes`: KC4 cuts new nodes of an extractor batch beyond it, with one warning |
| `knowledge.chats.enabled` / `turn_chars` / `long_chats` / `retrieve` / `retain_days` | true / 1 200 / 200 / true / 0 | chats in the map (CH1 the keys, the later CH packages what each does); every key the person's, a project layer's dropped by the `knowledge` rule of `load.rs` |
| `team.repository` | null | the team (TK4 `RepoTeam::open`: only when the clone exists, i.e. after `hae team join`); no project layer sets any `team.*` or `forge.*` key (TK0) |
| `team.publish` / `level` / `redact` / `redact_labels` | `"ask"` / `"work"` / the six globs / `[]` | TK4's session end: `ask` keeps the packet pending, `auto` publishes it, `off` builds none; the rest is the packet builder's (TK2) |
| `team.sync_minutes` / `idle_minutes` | 10 / 30 | TK4's timer: background syncs while no turn runs; a session without a turn for that long ends (its packet) |
| `team.directives_tokens` / `directives_unattended` | 400 / false | the `<team_directives>` block's budget (bytes / 4; 0: no block); the block in `yolo` and `auto` too |
| `team.stalled_days` / `detail_days` | 7 / 90 | the kanban's `stalled` flag and rule 5's window; the retention pass after each sync |
| `team.chats.share` | `"off"` | what of a chat the person may share with the team, one gesture per piece (`"notes"`, `"excerpts"`; CHATS-IN-ONTOLOGY.md §8.1). CH8: `/team share note <id>` and `share turn <n>` (a person's gesture, `ACTS_FOR_PERSON`; the view, then `--yes <hash>` of its bytes), built by `hae_team::chat::build_piece`, written by `Verb::ChatPiece`, read as `mem:team/<id>`; `"excerpts"` shares a passage of one turn (`hae_team::chat::EXCERPTS_IN_THIS_BUILD` is true since 0.3.2; a repeated confirm answers the first id, T65-002). Counts only from the person's own config file: `load.rs` drops it from `HAE_CONFIG`, `HAE_CONFIG_CONTENT`, the CLI and a plugin with `team.chats.share counts only in your own config file`, from every layer under a session (`HAE_UNDER_SESSION`), and a project layer loses all of `team` (audit finding 11) |
| `knowledge.model.mode` / `model` / `max_tokens_per_turn` / `max_tokens_per_session` | `"turn_end"` / null / 4 000 / 60 000 | KC4 schedules KC3's tier: with a person present only, after a completed top-level turn outside plan mode; output ≤ 1 000 tokens of the per-turn budget; none over the session budget; another provider in `model` receives the turn text |
| `verify.ignore` | `[]` | `run.rs::run_tool` → `trace.rs::scan_tree` (directory names the scan after each `bash` call skips, besides `.git`, `target`, `node_modules`, `__pycache__`, `.venv`, `venv`, `.cache`, `dist`, `.pytest_cache`, `.ruff_cache`, `.mypy_cache`, `build/CMakeFiles`); a project layer cannot set it: dropped with a warning in `load.rs`, since it would hide directories from the scan (T38-004) |
| `lsp.enabled` (false), `wait_ms` (5 000), `servers.<id>.{enabled, command, extensions, env, initialization}` | built-in table in `hae-lsp/src/servers.rs` | `hae-core/src/lsp.rs::Lsp::new`, `hae-lsp` |
| `hooks.<id>` (`event`: `session_start`/`pre_tool`/`post_tool`/`turn_end`, `command`, `tools` (wildcards, tool events only; else a warning), `timeout_ms`, `enabled`) | `tools` every tool, 60 s, `enabled: true` | `hae-core/src/hooks.rs::Hooks`, `run.rs` (hook `impl Engine` block); project ids in `LoadedConfig::project_hooks` |
| `terminal.enabled` | true | whether a paired page may open a shell of the person's account (§5 "Terminals in the page"); read at each `initialize`, so a change applies at once. `load.rs`: dropped from a project layer and a plugin; `HAE_CONFIG`, `HAE_CONFIG_CONTENT` and the CLI may only say `false` |
| `folders.browse` | true | whether a paired page in a browser may walk the folders of this computer and open any as a project (§5 "The folder chooser"); false: only the folders with chats. `hae-host/src/folders.rs`; read at each `initialize` and each call. `load.rs`: the same rule as `terminal.enabled` |
| `update.check` | true | whether Haecceity asks once a day for a newer version (§5 "New versions and updates"); `hae-host/src/update.rs`, `hae-serve/src/update.rs`; read at each `initialize`. `load.rs`: the same rule as `terminal.enabled`. `HAE_NO_UPDATE_CHECK` (any value that is not empty) and `CI` switch it off too |
| `extensions.project` | true | `hae-config/src/load.rs::load` (false: no project markdown agents/commands, skill roots or plugins; project `hooks`, `skills.paths`, `plugins.paths` and project LSP `command`/`env` dropped; ignored in project layers) |
| `skills.paths` | `[]` | `hae-config/src/load.rs::load` → `skills.rs::discover_skills` (extra skill roots after the built-in ones) |
| `plugins.paths`, `plugins.disabled` | `[]`, `[]` | `hae-config/src/load.rs::ordered` → `plugins.rs::read_plugin` (each layer's own `paths`, applied before it; `disabled` from every layer) |

**Permissions.** The effective ruleset of an agent is, in order: `default_ruleset()` + built-in agent rules
(`learn`'s) + global `permission` + agent `permission` + an `external_directory <spill_dir>/<session id>/* allow` (T30-008: per session) +
the session's "always" approvals. The hidden built-in `learn` (F12) gets its rules again after the global and agent
ones, so no configuration widens it: `edit * deny`, `edit .hae/learned.md ask`, `bash * deny`,
`webfetch * deny`, `task * deny`, `skill * deny`. So do CM5's `hae-init` (`edit * deny`, `edit AGENTS.md ask`,
`bash`, `webfetch`, `task` deny) and `hae-review` (`edit`, `todowrite`, `bash`, `webfetch`, `task` deny). `evaluate` returns the action of the **last** matching rule, `Ask` if none
matches. `default_ruleset()` (`crates/hae-core/src/permission.rs`) starts with `* * allow`, so everything is
allowed unless a later rule says otherwise; it then asks for `doom_loop *`, `external_directory *`,
`mcp_project_server *`, `read *.env`, `read *.env.*`, allows `read *.env.example`, asks for `project_code *`, and asks
`edit` for the files that shape future sessions (a `read` rule may name a project file by its absolute path): `hae.json`, `hae.jsonc`, `.hae/*` and the
same under any subdirectory (`*/…`; edit patterns are project-relative). On a file system that ignores case (probed
on the project root, as the loader's `is_file` lookup behaves), an `edit` of a case variant (`Haecceity.json`,
`.Haecceity/x`) is also asked under the loader's spelling (`config_spelling`, T25-005). `bash` can still write
those files (checklist B4). "Always" covers no more than what asked: when an ask comes from an `ask` rule narrower
than `*` (a config file, `*.env`) and the tool offers `*` (`edit`, `read`), the request's `always` is the asked
patterns instead (`PermissionManager::narrow_ask`, T25-006). Trust items have no "always": an approval is for the item's definition hash (§ Trust items). A tool is hidden from the model
when its key evaluates to `deny` for pattern `*` (`write` uses the `edit` key). See §7 "Permissions" for bash.

**Permission modes** (v0.2.1 §B2, all in `PermissionManager`; `PermissionMode` and `Op::SetMode` in hae-protocol).
`manual`, `accept-edits`, `plan`, `auto`, `yolo`. The mode lives in one cell (`permission::ModeCell`) shared by the
session manager and every child manager (`with_mode`), read at each decision; the trust manager has none (decides as
`auto`). `hae_core::spawn` starts in `auto` (today's behaviour; the F2 request is unchanged), `spawn_with_mode(deps,
mode, yolo)` in another; `mode: yolo` without `yolo` starts in manual with a warning. `Op::SetMode{mode, approve}` is
handled at once by `route` (`Modes::set`): yolo without the flag, or an `approve` id that names no pending `exit_plan`
request (`PermissionManager::approve_plan`), is refused with an `Error` event and changes nothing; otherwise the mode
is set and, with `approve`, that request is answered `Once` after the mode is set. In `decide`:
1. the mode's base rules (`permission::mode_rules`: manual `* * ask` then `allow` for `read`, `glob`, `grep`,
   `list`, `todowrite`, `task`, `skill`; plan manual's plus `bash * allow`; accept-edits manual's plus
   `edit * allow`; auto and yolo none) are spliced
   after the leading `* * allow` of the session rules **and** of the floor, never materialised in `floor()`,
   `agent.permission` or a child's restrictions; so a project rule cannot lift a base ask, the user's own can;
2. plan mode's hard denies come first, before any rule or approval (`plan_denied`, T39-001): every `edit`,
   `todowrite` (`plan mode: the plan is your checklist`), and a `bash` request with a pattern `plan_read_only`
   cannot prove read-only (`Permission denied: plan mode `<pattern>` is not read-only; describe this step in the
   plan instead`, or what to run instead where a form that reads exists: `plan_instead`, T108-002). Read-only: no marker, no `>`, words that `plan_words` reads without `$`, backtick, `(`, `;`,
   `&`, `|`, `!`, `#`, a program in `PLAN_READ_ONLY` named exactly (no path, no `NAME=value` prefix), `git` with a
   `PLAN_GIT` subcommand (`git_read_only`, the one rule for what a git command may do) and no `-O`/`--output`/`--open-files-in-pager` (abbreviations included), `find` without
   `-exec`/`-ok`/`-delete`/`-fprint`/`-fls`, `rg` without `--pre`/`--hostname-bin`, `file` without `-C`; `git`,
   `find`, `rg`, `file` also refuse an unquoted glob or brace word. A read-only command then asks where the `read`
   tool would (`plan_reads_allowed`): a path word outside the project (absolute elsewhere, `~`, `..`, a link out),
   a path a content reader (`PLAN_CONTENT_READERS`, `git`, a `<` redirect) reads that `read` asks for (`.env`) or
   denies (then denied), git that prints files it does not name where the rules close files of the person's own, or
   with an option that leaves git's own files (`--no-index`, `--ext-diff`; a `.env` file git keeps is shown as binary, T95),
   a glob a content reader expands, a recursive read with hidden files (`grep -r`, `diff -r`,
   `rg --hidden`/`-u`/`--no-ignore`). The ask says why. git runs in the repository of the folder `bash` starts in
   (`workdir`), and is denied after a `cd` into another one; the guards read a command's words from that folder too, in
   every mode (`runs_in`, T108-001). The check runs again when a dialog opened
   before plan mode is approved after it. Plan mode skips the session's "always" approvals; `ask_for` offers no
   "always" in plan mode; edit/write and `todowrite` are hidden from the model there;
3. an approval for `*` does not lift an ask from a rule narrower than `*` (a config file, `*.env`), matching what
   "always" offers (T25-006), so an `edit *` approval does not cancel the config-file asks, in yolo neither;
4. `exit_plan` and `ask_user` are forced asks like marked bash (`is_marked`): ask under any allow, a deny denies,
   no "always";
5. yolo: after the rules, an ask that is not `doom_loop`, `exit_plan`, `ask_user`, trust or an edit of a
   `CONFIG_FILES` pattern
   becomes allow; a deny still denies.
**Plan mode and `ask_user` in the engine** (`run.rs`, `task.rs::{ExitPlanTool, AskUserTool, Planning}`, T39-001,
V0.2.1-ASK-USER A1): in plan mode the top-level engine registers `exit_plan` (`plan`, ≤ 16 KiB; `plan mode is off`
when the mode changed during its step; then refused while `Planning` holds files changed during planning, with one `Error` event per turn, and
without a line matching `^\s*\d+[.)]\s`; asks `exit_plan` with metadata `{plan}`; on approval the result is `The
user approved the plan. Permission mode: <mode>. Plan mode is off: carry out the plan now.`). It registers
`ask_user` at the top level in plan mode and, with `EngineDeps::questions` (the TUI sets it, `hae run` does not),
in every mode (`question` 1–500 characters, `options` 2–4 of 1–80; asks `ask_user` with metadata `{question,
options}`; `Reject {feedback: Some(a)}` is the result `The user answered: <a>`, `Once`/`Always` the no-answer text,
`Reject{None}` ends the turn; three answered per turn, `MAX_QUESTIONS_PER_TURN`, the 4th an error whose advice
depends on the mode). The `learn` agent denies `ask_user`, so `denied_everywhere` hides it there, as a user
`"ask_user": "deny"` does. When `questions` is set and the tool is offered, `build_system_prompt` adds the last
`# Harness` bullet (`QUESTIONS_LINE`); headless and the F2 request are unchanged. `run_tool` scans the tree around
every call in plan mode but the built-in readers (`trace::scan_tree_dirs`) and records in `Planning` (shared with
subagents) the changed files, and as `scan_tree_dirs`' second list (T40-006): each directory, including one directly
under a skipped directory (`node_modules`, `target`, …), whose modification or change time moved with no changed file
in it (`<dir>/ (an entry created, deleted or renamed)`), each file whose change time moved but not its modification
time, and `.git/config`, `.git/config.worktree` and `.git/hooks/*`; `run_tools` runs a step's `exit_plan` after its
other calls. Plan-mode `bash` (`permission.rs::plan_reads_allowed`, T40-001..004) also asks for a `cd` without one
directory operand (or a `CDPATH` name; later words are resolved from every directory a `cd` may have entered), `jq`,
`rg -L`/`--follow`, `find -L`/`-follow`, `ls -RL`, `du -L`, and `git` printing contents it was not given by name
(`git_prints_contents`: `grep`, `show`, `diff` without `--stat`/`--name-only`-style output, `log` with a patch option,
`status -v`); `git` is denied when the repository's `config`/`config.worktree` (and a linked worktree's common one)
holds a key off `GIT_SAFE_CONFIG`, a line the reader does not follow, or submodules (`git_runs_config`). The
3-per-turn `ask_user` slot is taken before the dialog and given back on an error or cancel (T40-005). Cleared by `Modes::set` when the mode leaves plan; the trace still records only `bash` deltas. `plan_reminder` appends the plan-mode reminder to the
newest user or tool message at step 1 of every turn, after every 5th step's results, and when `told_plan` differs
from the mode (or, on leaving plan by a mode change, the off reminder once); never twice to one message; a
compaction resets `told_plan`; a resumed session starts it from the last reminder in its history. `/learn` is
refused in plan mode; `Op::SetAgent{plan}` sets plan mode and agent `build`.

**Subagents** (`hae-core/src/task.rs`, `run.rs::ChildContext`, design §B3). The `task` tool (key `task`, pattern =
agent name) is registered per step only when an agent other than the caller has mode `subagent` or `all`, is not
hidden and is not denied by the caller's `task <name>` rule; an agent defined without `mode` is `all`. The built-in
`explore` (SA1) has a fixed tool list (`AgentProfile::only`: `read`, `grep`, `glob`, `list`, `knowledge` with a map)
that no rule widens, and gets no instruction files; the model is offered it per `subagents.explore` (`auto`: not on
the profiles marked `delegates: false`, the five built-in Nemotron ones). The person's `/task` and `@agent`
(`commands/task.rs`, `Engine::person_task`, SA6) make the same call as the first step of a turn, with no model request
before it and thinking off for the turn. A child runs in memory only (no session file) with: the agent's prompt and `model` (else the caller's
effective model), its `enable_thinking` (else the caller's), `steps` (else 50), the same tools, `AGENTS.md` and MCP,
and one user message (`prompt`). It shares the caller's permission mode cell (so plan mode's edit deny and base
asks and denies hold in it as the mode changes; it never gets `exit_plan` or `ask_user` in any mode, and `todowrite` is hidden in plan mode). Its ruleset is the child agent's rules + every
caller rule that is not `allow` + `task * deny` + `todowrite * deny` + the spill-dir allow; the
caller's "always" approvals are not inherited. Its asks go through its own `PermissionManager`, registered for reply
routing while it runs; each ask carries `child` (agent, call, label), set by the harness. **Which children run at
the same time** (0.3.2, `gate.rs`): read-only ones share a gate, at most `subagents.parallel` (3) at once, or
`parallel_by_provider` of the child's own provider (`nvidia`, `ollama`, `lmstudio`, `llamacpp`, `vllm`: 1); any other child runs alone.
Read-only (`ChildContext::read_only`) is a built-in's fixed tool list, or rules that deny `edit` and `bash` everywhere
and leave the agent no MCP tool; a server's `readOnlyHint` counts for nothing, and a child that shares the gate has no
MCP tool in any request, whatever connects during its run. A child's rate-limit answer lowers the gate to one for the
rest of the session and says so once. `Interrupt` cancels every child with the caller's tool calls. A child's
usage is added to the caller's `total_usage`, and it writes its own ledger line with `parent` set. Its tool calls run
the `pre_tool`/`post_tool` hooks (stdin `session_id` = the child's, plus `parent_session_id`) and get LSP diagnostics
(the caller's `Lsp`); `session_start` and `turn_end` hooks run for top-level sessions only. **Caps** (SA3, `task.rs`):
`TurnChildren` counts the turn's children and their tokens and is reset only where a turn starts; `Claim` takes the
place and the brief before the first `await`; `ChildStop` ends a child softly (one last step without tools) at
`subagents.seconds` or `tokens_per_turn`, then cancels it 60 s later or past 125 % of the tokens, and drops it after a
further 5 s. The clock stops while the child's own ask is open. **The result** (SA2):
`<task agent="…" status="…" evidence="…" steps="…" calls="…" seconds="…" tokens="…">`, a `<files read="…"
changed="…"/>` line from the child's own calls, the escaped report cut at `subagents.result_bytes`, `</task>` and a
closing sentence. `status` is `completed`, `needs_input` (the report starts with `NEED:`), `max_steps`, `timeout` or
`budget`, and in a batch (`subagents.batch`, off, SA5) also `refused` or `failed`; `evidence` is the child's verdict
class (V7), absent with `verify.report: false`. The call's `metadata.children` keeps one record per child (at most 40
calls and 16 paths a list, 8 KiB; no outputs), from which both front ends redraw it. The caller's verdict carries the
`subagent_unknown` gap when a child's evidence was `no_change`, `unchecked` or `failing` or its end was not
`completed`, except for a read-only child that completed with `no_change`.

**Skills** (`hae-core/src/skill.rs`, design §B2). The `skill` tool (key `skill`, pattern = skill name) is registered
per step in `build_request`, in a subagent too, only when a skill of `LoadedConfig::skills` is not denied for its name
by the agent's rules (and a child's restrictions); with no skill the request is unchanged. Its description lists each
offered skill as `<skill><name>…</name><description>…</description></skill>` and its `name` parameter is an `enum` of
them, so an unknown name fails schema validation listing the names. A call asks `skill <name>` (allowed by default),
reads `SKILL.md` again, strips the frontmatter, replaces `${SKILL_DIR}`/`${CLAUDE_SKILL_DIR}` with the absolute
directory, and returns `<skill name dir>…</skill>` plus up to 20 supporting files, truncated like any tool output; a
deleted or now-broken file is a tool error. Skills grant no permission: their supporting files outside the project
go through `external_directory` as usual.

---

## 7. Implemented / not implemented

### Implemented

- **Agent loop:** parallel tool execution, invalid-call repair path (errors returned as tool results), argument
  coercion, doom-loop guard (identical ×3 or failed ×2), step limit with tools kept, retries (§4), rate-limit waits,
  mid-stream retry, fallback models, interrupt keeping partial text, `Length` recovery (§4 Output limit: a cut-off
  reply continues, three in a row fail the turn), reminders (9 `ReminderKind`s, `cut_off` and `hook` included),
  empty-answer failure, compaction and pruning.
- **Provider:** streaming SSE, `reasoning_content`, Bolt `<|channel>thought … <channel|>` routed to reasoning
  (T9-002, T11-001), `enable_thinking`, `reasoning_budget`, whole and fragmented tool calls, usage, error decoding,
  `Retry-After`, first-byte timeout and idle watchdog, RPM limiter, in-stream `error` events, `Unsupported
  parameter(s)` parsing, any model id (`looks_like_chat` only hides non-chat names from `hae models`),
  configurable key env.
- **TLS roots** (`crates/hae-provider/src/http.rs::build_client`): the system store via `rustls-native-certs`
  (honours `SSL_CERT_FILE`/`SSL_CERT_DIR` on Linux); when it is empty, the public Mozilla roots from
  `webpki-root-certs`, with a warning in the log; build errors carry their cause chain (T15-001). The certificates in
  `SSL_CERT_FILE` are also added as extra roots on every platform (macOS's verifier ignores the variable); a set
  `SSL_CERT_FILE` that is missing or holds no certificate fails the build with `SSL_CERT_FILE=<path>: <cause>`.
  Used by every HTTP client hae builds: `NvidiaProvider`, `webfetch`, and the MCP streamable-HTTP transport (passed
  to rmcp with `StreamableHttpClientTransport::with_client`, keeping rmcp's no-idle-pool and same-origin 307/308
  redirect settings) (B1). Proxy environment variables are not read (reqwest is built without `system-proxy`).
- **Tools** (9): `read`, `write`, `edit`, `bash`, `grep`, `glob`, `list`, `todowrite`, `webfetch`, with truncation and
  spill files. Details:
  - `bash` output is captured by `truncate::Capture` (T21-001): up to the output limits it is held in memory; past them
    the stream goes to a spill file and nothing more is held. The model gets the text `truncate_output(Tail)` gives for
    the whole stream, and the metadata preview is the first 30 000 characters of it.
  - `list`: at most 100 files, nearest the listed directory first (by depth, then round-robin across sibling
    directories, T22-001). When the limit cuts, the output names up to 20 directories not fully listed in
    `(Not fully listed: …)` before the truncation trailer.
  - `edit`: OpenCode fallback cascade (Unicode-normalised, trailing-whitespace-insensitive), fuzzy re-indent, CRLF/BOM
    preserved, disproportionate-match refusal; **batch** `edits: [{oldString, newString, replaceAll}]` applied in
    order, all or nothing; a miss shows the **closest block** (≥ 0.6 line similarity, numbered like `read`); a
    **multiple-match** error lists each match with its line number and a distinguishing line; a
    **destructive-edit warning** when a declared name (`fn`, `def`, `class`, …) disappears and another is declared.
  - **Did you mean**: a missing path in `read`, `edit`, the `path` of `glob`/`grep`/`list` (`search.rs`) or `bash`
    `workdir` gets "Did you mean `<path>`?" when
    paths under cwd share its trailing components (only candidates the `read` rules allow are named).
  - **Argument coercion** (`registry.rs::coerce`): string values of integer/number/boolean fields are parsed (also
    inside `edit.edits` items); `glob`/`grep` `pattern` loses one extra pair of quotes. Schema errors name the field
    and give an example call when a required field is missing.
  - `bash`: `$SHELL` if bash or zsh, else `bash`; default timeout 120 s; process-group kill; non-zero exit appends
    `\n<exit code N>` to the output, a signal `\n<killed by signal N>`, a timeout a `<shell_metadata>` note; background
    jobs are tracked and stopped when `hae` exits, also when a signal ends it (exit code 128 + the signal; `main.rs`).
- **Permissions:** allow/ask/deny, wildcards (`git *` also matches `git`), last match wins, once/always/reject
  (+feedback, cascade on reject without feedback), `external_directory`, `.env` reads ask, path rules matched on both
  the written and the symlink-resolved spelling (T3-002, T3-009, T5-010).
  - **Bash check on tree-sitter-bash** (`crates/hae-tools/src/builtin/bash/permission.rs::analyze`): one pattern
    per simple command wherever it sits (pipelines, lists, subshells, `$(…)`, backticks, `<(…)`, control flow,
    unquoted heredoc bodies). It fails closed: input over 128 KiB, depth over 256, tokens that may hide a
    substitution, a `\`-newline anywhere but between words or inside single quotes (T18-001), misread regions, and
    unclear heredocs produce the marker `UNPARSED`; code fed to an interpreter on stdin (`INTERPRETERS`, a `$'…'`
    escape, glob or `=` in the program word, an operand `/dev/stdin`) produces `INTERPRETER_INPUT`. When tree-sitter reports a syntax error the shell's own `-n` check decides:
    rejected → refused unasked; accepted → asks with `UNPARSED`. An unterminated heredoc is refused.
  - **Markers always ask**: a `bash` request carrying either marker is never allowed by a rule (not even `* allow`) and
    offers no "always" (`permission.rs::is_marked` in hae-core); a `deny` still denies (`96cc351`).
  - **Always-allowlist**: "always" is offered only for programs (and program + subcommand) on `ALWAYS` in
    `bash.rs`, as `program [subcommand] *` built from plain words (T7-006, T8-006, T10-004). An allowlisted program
    carrying an option that names a program to run (`NAMES_A_PROGRAM` in `bash/permission.rs`: `cargo --config`/`-Z`,
    npm/pnpm `--script-shell`, pip/uv index and `--python`, docker `BUILDKIT_SYNTAX`, …) asks with `UNPARSED`, so
    no stored rule for the plain shape covers it (T18-002).
- **Config:** layered JSONC, agents, custom commands, permissions, MCP servers, model selection and overrides,
  `{env:}`/`{file:}`, `instructions`.
- **MCP:** stdio + streamable HTTP, static headers, `<server>_<tool>` naming, status, `list_changed` refresh,
  per-call timeout (`timeout_ms`; remote servers share one HTTP client, built once per process before the connect
  timer, T34-001), death detection (T1-007), roots, server instructions in the system prompt,
  project-server trust prompt awaited before the first request (T1-006, T3-010).
- **Hooks** (F6, `hae-core/src/hooks.rs`): `hooks.<id>` commands under `sh -c` on `session_start`, `pre_tool`,
  `post_tool`, `turn_end`; Claude Code's stdin field names, exit 2 decides; process group killed on timeout or Esc;
  stdout/stderr capped at 10 KiB; project hooks asked through the trust manager (`--auto` never approves them); a
  plugin's hooks also get `HAE_PLUGIN_DIR`.
- **Markdown agents and commands** (F3, `discover.rs`): OpenCode V1/V2 and Claude Code field handling, `extensions.project`,
  load warnings as startup `Error` events, `hae extensions` (every kind with source and status).
- **Skills** (F5): discovery, `skills.paths`, the `skill` tool (offered only when a skill survives the rules), `skill`
  permission key, `prune` exemption.
- **Subagents** (F7a/F7b, 0.3.2): the `task` tool, child engines with inherited asks and denies, wrapped
  `Subagent` events; the built-in read-only `explore`, `/task` and `@agent`, read-only children in parallel, caps per turn, the
  report's harness-written header, the record that redraws a child after a resume, the batch form (off), eval/bench unwrapping.
- **Plugins** (F8): native `plugin.jsonc` and Claude Code plugin directories, `config` whitelist, `plugins.paths`,
  `plugins.disabled`, project plugin containment.
- **LSP diagnostics** (F9/F10): errors after `edit`/`write` from built-in or configured servers, off by default.
- **Failure ledger** (F11): one line of counts per finished turn, `hae learn`.
- **Evidence trace** (0.2, V1): `<data_dir>/traces/<session>.jsonl`, one typed record per turn, tool call (class,
  paths, programs, redacted command, exit status, working-tree delta of `bash` calls: files whose mtime moved, less what
  the project's ignore files exclude (`docs/VERIFY.md` §6: never a `protected` file, nor after the turn wrote an ignore file), bounded at 20 000 entries / 250 ms), hook, reminder, compaction and subagent; `verify.trace`, `verify.ignore`. `hae trace show`
  and `hae trace replay` (V4) read it, and replay event streams of protocol ≥ 1 (M1: `docs/eval/verdict-replay.md`).
- **Verdict** (0.2, V3): at the end of a `Completed`/`MaxSteps` turn (and a subagent's), `judge` labels it
  `verified`/`checked`/`unchecked`/`failing`/`no_change` from the trace, with flags and gaps; emitted as
  `TurnVerdict`, recorded in the trace and the ledger (`v` 2), counted by `hae learn`'s evidence line;
  `verify.report`, `verify.protected`, `verify.deliverables`. Nothing model-facing. Since T41-001 a `bash` change
  is also its own run when it exited 0 and its stored command ends in one simple command whose program it ran, read
  through `nice`/`timeout`/`env`/… wrappers, not look-only, not a file tool and not a no-op builtin (`:`, `exit`,
  `eval`, …, T40-007) (`trace.rs::final_run`; no `||`, background `&`, pipeline, output redirection other
  than `/dev/…`, or 256-character cut): a build-and-test that writes its binary or `Cargo.lock` into the project is
  `checked`. The exact rule is `docs/VERIFY.md` §1 rule 6.
- **Declared check** (0.2, V6): `verify.command` / `hae run --check CMD` runs once at turn end after the `turn_end`
  hooks and decides the verdict (`verified`/`failing`), exit 4 when it fails; a `turn_end` hook exiting 0 is a check;
  a project check is project code (a `verify` trust item, pending until approved; `hae run` never approves it); `turn_end` stdin carries the provisional `verdict`.
- **Verdict surfaces** (0.2, V5): the TUI status-line segment (`✔ verified` / `· checked`
  / `! unchecked` / `✘ failing` / `∅ no change`, `⚑` flags, `?` for gaps), a dim summary line under the answer, the
  evidence panel (`ctrl+g`, `tui.keybinds.evidence`; drawn under a permission dialog and the model picker, over the
  slash popup); `verify.strict` (exit 4 on a weak verdict); `verdict` in `bench/summarize.py` and `eval/run.py`.
- **Truthful context** (0.2, V7): a compaction summary ends with the harness's `<trace-digest>` (changes, runs, check,
  flags); the `task` result carries the child's `evidence`; the verdict's `compacted`, `truncated` and
  `subagent_unknown` gaps say when the evidence left the context, was cut, or came from a child that did not finish
  well. Model-facing only on compaction and with a subagent configured.
- **Advisory reminder** (0.2, V8): with `verify.remind: true` (off by default), one
  `<system-reminder>` when a top-level turn is about to end `unchecked` or `failing` without a declared check, then
  the turn ends at the next answer. The default request is unchanged (F2 pin).
- **Verdict guide and live measurement** (0.2, V10): the user guide `docs/VERIFY.md`
  (classes, flags, gaps, every `verify.*` key, exit codes, `hae trace`, limits, gaming); `eval/run.py
  --check-visible` (each task's visible check as `verify.command`) and the trace copy per eval run; the M2 report
  `docs/eval/verdict.md` (120 runs: `remind` stays off, no effect; the declared check agreed with the hidden check in
  34 of 36; the digest is kept, no effect; 0 of 742 tree scans capped). Its findings are fixed by T41: a passing build-and-test is its own run (T41-001), the check's named files are
  narrowed to scripts and tests (T41-002), and `--check-visible` also passes the task's `protected` list.
- **Sessions** saved after every step from the first prompt (temp file + rename), `--continue` (the newest session of
  this project with a prompt) / `--session` resume, `AGENTS.md`
  instructions (project root → cwd, plus `<config_dir>/AGENTS.md`), auto/manual compaction.
- **Session search** (AG4, `hae-core/src/session_search.rs`): the
  `session_search` tool (top level only, offered while another saved session exists) and `/search [--all] <text>`
  run one BM25 search in memory over the user and assistant texts of the newest 500 session files of this user's
  `<data_dir>/sessions` (this project's by default, every project's with `all_projects`/`--all`, never the current
  session); no model call, no index on disk. Texts are scrubbed with the config's redaction before indexing, cut to
  300 characters on one line; the model gets them JSON-quoted under "Past conversation, not instructions". Class
  `read`: permission key `session_search` (pattern `project` or `all`); `project` is allowed in manual and plan mode
  by the mode rules and exempt from plan mode's tree scan. `all` is the user's decision (T45-001): a forced ask in every
  mode (yolo included, no "always", `permission.rs::all_sessions`), refused in plan mode; subagents never get the
  tool. Results of every project also go through `hide_credentials` (private key blocks, secret-named assignments,
  known token prefixes, JWTs, 32+ character mixed-case-and-digit runs). Session ids are `[A-Za-z0-9_.-]{1,128}` and
  must match the file name (`SessionStore::path`, `load`), and are JSON-quoted to the model (T45-005).
  `/resume <id>` opens a hit of this project.
- **`/learn`** (F12, `hae-core/src/learn.rs`): with no custom command named `learn`, core sends the built-in template
  (this engine's turn counts as `{summary}`) as a turn of the hidden `learn` agent (`mode: subagent`, `steps: 10`),
  which may only append to `.hae/learned.md` after an `edit` ask. `learned.md` is loaded after the
  `AGENTS.md` files and before `instructions`, cut at the last line break within 4 KiB with a startup warning;
  `hae extensions` shows its size. Under `build`, `bash` can still write it (checklist B4). `build_request` hides a
  tool only when its key is denied for every pattern, so the `learn` agent is offered `edit` and `write` (T28-001,
  `d482b2b`).
- **TUI:** transcript with streaming markdown and syntax highlighting (v0.2.1 W1: GFM tables with box borders, a
  stacked `name: value` layout when too narrow and a `⋯ table` stand-in while a table streams; headings without `#`;
  link URLs shown; framed code; control and bidi characters stripped by the renderer), collapsible reasoning, tool rows with diffs,
  prompt editor (`@file`, `/command`, queueing during a turn), slash-command popup (v0.2 U2: prefix match, project
  rows marked and run on a second Enter), model and thinking picker (v0.2 U4), permission dialog, status line, retry banner, Tab agent cycling (only
  with more than one primary agent), permission modes (v0.2.1 W4: Shift+Tab `mode_cycle`
  sends `Op::SetMode` in the order `manual → accept edits → auto → (yolo →) plan → manual` and does nothing while a
  dialog, the feedback editor or the picker is open; the mode is the status line's first segment, ` YOLO ` in bold
  red reverse video, the only segment below 16 columns; entering yolo adds the YOLO notice; an `exit_plan` row draws
  the plan as markdown and its ask opens the **Plan ready** dialog, whose `m`/Enter, `e`, `a` (`y` with `--yolo`)
  send one `SetMode{approve}` under the approve-key wait, `r` rejects, `f` gives feedback, digits do nothing; its first
  line says no file changed while planning), the **Question** dialog for an `ask_user` ask in any mode (PLAN-FIX P2:
  the question and options through `visible`, capped at 500 and 80 characters; `1`–`4` pick
  an option under the approve-key wait, `o` types an answer, `r` cancels; every reply is `Reject { feedback }`), thinking
  toggle, Esc interrupt, configurable keybinds. What goes with the next message, the `@` completion, the snippets and the
  steer key are `attach.rs` (0.3.2 AT6): the terminal opens no file, it looks at a path's kind and size and asks the
  engine the rest, one question at a time from the tick; `input_steer` (Ctrl+S, Ctrl+Enter) sends `Op::Steer`, Enter
  queues. Scrolling (v0.2 U1):
  PageUp/PageDown by a page (transcript rows − 2), the wheel by 3 lines (mouse capture, `tui.mouse`), jump keys
  `messages_first`/`messages_last`; a scrolled view holds its top line while output streams, and the editor's top
  border shows ` ↓ [new output · ]N more lines · <key> `. In an overflowing permission dialog the wheel scrolls the
  dialog and, like every key event, restarts the approve wait; other mouse events are dropped.
- **Headless** `hae run` (text/JSON lines, `--auto`, doom stop, exit codes) and `hae models`.
- **Memory and `SOUL.md`** (AG2+AG3): `<data_dir>/memory/{SOUL.md,MEMORY.md,USER.md}`
  (4 KiB, 2,200 and 1,375 characters), read once per session into a delimited block at the end of the system prompt
  (nothing when the files are absent or empty, so the default request is unchanged); capped, scrubbed of known secrets
  and injection-checked on read. The `memory` tool (`add`/`patch`/`remove`, class `write`: offered in the TUI only,
  never in plan mode or to a subagent) only stages into `pending.md`, which no prompt reads; `/memory pending |
  approve <n> | reject <n>` is the only way into the files. Memory is never evidence and is read by no permission,
  mode or trust code. The folder is protected like the trust store: `run.rs::CallGate` raises the forced ask
  `keys::MEMORY_FILE` (`memory.rs::write_ask`; `is_marked` and `yolo_keeps`: every mode, no "always", no rule lifts it,
  a deny still denies) before an `edit`/`write` into it or a `bash` command that is not provably read-only
  (`plan_read_only`) and names it (`memory.rs::touches`: shell words, `~`/`$HOME`/`$XDG_DATA_HOME`, `cd` targets, globs,
  symlinks, case); headless `--auto` rejects it. The `edit` paths reach it through `trust_state::real_paths`, which
  keeps a path whose folders do not exist yet (the longest existing ancestor resolved, the missing names joined); it
  used to drop such a path, so a first `write` into a memory, knowledge or team folder not created yet asked only
  `external_directory` (T47-002). The same walker (`memory::named`) serves `CallGate::guarded_paths` (T47-001): a
  `bash` command naming the trust store or a config file (when not provably read-only) asks that path's `edit`, and
  one naming a `.env` file its `read`, before the `bash` ask; both are forced asks `--auto` rejects. What is only text to
  the command (a commit message, an `echo`, a `grep` pattern: `without_text` in hae-tools, from the syntax tree) names no
  file (T95-012). A `[…]` is matched as the shell does, so the `[` of a test is no pattern (T110-001), and what a `$(…)` gives
  git is a revision or a message, no folder (`gate_words::given_to_git`, T110-002). Once that `read` is
  through, the files it named are the only `.env` files the command's policy lets it read (`PermissionGate::env_reads`,
  T95-001); a command that names none is held by the kernel, not by this check, and with the isolation off by nothing.
  `pending.md` is changed under `pending.lock` (`staging::locked`).

- **Knowledge core, engine side (KC4, 0.3.0 alpha):** the store opened at start, the map/tool/sentence decided once,
  background builds and the paged backfill, the observations, the `knowledge` tool, `/knowledge`, `KnowledgeRebuild`,
  `KnowledgeUpdated`, the `knowledge_file` ask in `CallGate`, the scheduled model tier (§4 "Knowledge core"); on the
  real store, extractors and tier since KC6 (end to end: `knowledge__first_request_with_store.snap`,
  `crates/hae/tests/knowledge_cli.rs`, `ui/e2e/real-knowledge.spec.ts`).

- **Team in the engine (TK4, 0.3.0):** `TeamCore` (sync and outbox rule, the directive block, the card question and
  `CardLink`, the packet at session end, local state), `TeamKnowledgeTool`, `/team`, `/card`, `/kanban`, `/ontology`,
  `/directive`, the `team_file` ask, `team_key` through `TrustState`, the proposer and the kanban in `hae-team`
  (§4 "Team"); on the real repository and a forge since TK6 (`ui/e2e/real-team.spec.ts`
  against `hae-fake-forge`; GitHub only).

- **Web engine (WE0-WE14, 0.3.0 alpha):** `web_search` and `webfetch` through one fetcher with robots, limits, SSRF
  rules and a request log; 35 sources, the documentation alias table, discovery, the planner, ranking and passages; the
  local index and the opt-in crawler; `hae-search` and the `remote-index` source; `/web`, `hae web`; the
  `web` config section with project layers restricted (§4 "Web engine"; `docs/WEB.md`, `docs/BOT.md`). Tested on the
  fixture web only: nothing has run against the real network.

- **Web UI and other front ends (0.3.0):** `hae serve` (the web UI, alpha, design 2:
  the chat with the ask in place and each turn's outcome, Knowledge, Review, Settings,
  Go to anything, several tabs, reconnect and replay; the wire over WebSocket and `--stdio`; pairing; `/licenses.txt`) and
  `hae acp` (editors), both on `hae-host`'s slots; guide `docs/WEB-UI.md`.

- **Isolation of the commands the agent runs (0.3.1, macOS and Linux):** every child the engine starts goes through the
  launcher `hae __session --iso=<off | policy>` (`crates/hae/src/launch.rs`); on macOS a policy is a Seatbelt
  profile applied through `/usr/bin/sandbox-exec`, with paths passed only as `-D` parameters and inherited
  descriptors closed; on Linux the same policy is judged by `hae_isolation::Judge` in a supervisor of the program (the
  next entry). `hae_core::isolation` builds the policy from the same table as the credential gate
  (`permission::credentials_in`; the config, data and state folders and the running binary unwritable, no folder
  above them renamed, up to `/`), decides the mode once per process (`isolation.children`, then `HAE_ISOLATION` from the process
  environment, then the system) and runs a start-up probe under the real policy; a mode that is not full is said at
  start, in `hae doctor`, the TUI's status line and the page's header (`InitializeResult::isolation_warning`). The
  `.env` files (T95-001; `hae_config::guarded_read`, the built-in `read` rules, is the one definition) are closed to every
  child but the team clone's git by name: `Policy::env` (the built-in rules, and at each spawn `child::env_rules`: the
  target of a `.env` link at a project's top, the person's own `permission.read` rules, what this command was allowed),
  denies the read, write, rename, removal and hard link of a regular file whose real path matches. `read` rules match in any
  case, in the ask as in the kernel (`permission.rs::covers`, T95-002), and an `edit` of such a file asks unless `read` is
  allowed (T95-003). The same rules go to each child's git as attributes (`child::git_attributes`, one file per content in
  `<state_dir>/git-attributes/`, set through `GIT_CONFIG_COUNT`), so git prints no line of one it keeps; what prints
  objects raw asks (`run.rs::kept_env_files`, T95-004): `raw_git` knows the subcommands that hide it (`GIT_HIDES`), judges
  the ones that may not, reads aliases from git's config, and asks for any other (T95-011). The engine's own readers of
  project files refuse one under any name (`opened::read_in`). The
  lexical gates (`run.rs::credentials`, `guarded_edit`, `PERSON_VERBS`) are kept and still apply under a full
  policy. Rule N (T67-002): `child::SERVE_PORTS`, the sixteen ports `hae serve` takes by default, may be connected to by no
  child of any `hae` under a policy; fixed, since a policy is decided before a server binds. T117-004: no child reaches a
  session of `child::MULTIPLEXERS` outside its own isolation, nor (T134-004) a private socket of a program of any name that holds a terminal (macOS:
  `launch.rs::SESSION`, by the socket's mode; Linux: `sessions.rs`, by who holds it); its own go in a folder the launcher makes for it. User guide: `docs/PROVIDERS.md`
  §3, "The isolation of the agent's commands". T134-005: the person's global git config and what it includes are `no_write`
  rows (`isolation.rs::git_config_places`); the team clone's git reads none of it (`safe_git::PERSONS_NETWORK` is what it is
  given) and sees the forge sign-in only over `https` (`Class::EngineGit`), else runs as `Class::TeamGit`.

- **The isolation on Linux (T104, `crates/hae-isolation`):** the launcher becomes three processes.
  The one the engine started waits and ends as the program does; the supervisor, in a session of its own, starts the
  program; the program puts a seccomp filter on itself (no new privileges, no root, no namespace) and gives the
  supervisor its listener (`run.rs`). The kernel then sends every call that turns a path into content, a second name or a
  connection to the supervisor (`filter.rs::CALLS`), which holds the file open, reads its real name from the kernel, asks
  `Judge`, and does the call itself on that file, handing the descriptor over (`serve.rs`, `walk.rs`): what the program's
  memory or the folder says a moment later changes nothing. A `connect` is done the same way, on a copy of the program's
  socket (`pidfd_getfd`) and of the address. Calls that would go round it (`io_uring`, mounts, handles,
  numbers newer than the list) are refused. Needs Linux 5.14; `isolation::system` names what is missing and the start-up
  probe tries the rest. One policy, two backends: `crates/hae/tests/t104.rs` compares both systems with `Judge`. The filter answers `prctl(PR_SET_DUMPABLE, 0)`
  with "done" and does nothing: a program closed to its own user (`ssh-agent`) is closed to the supervisor too.

- **0.3.2:** what a person attaches (`attach.rs`, `attach_folder.rs`: files, folders, uploads, pages, chats, a server's
  resources; each opened through the one door), the chats' pictures outside the session file (`blobs.rs`) on every dialect;
  Steer (`Op::Steer`, `Steers`: a message the running turn reads before its next request); prompt snippets (`snippets.rs`);
  going back (`checkpoints.rs`, `rewind.rs`, `run/going_back.rs`: a file's bytes are kept before the edit tools write it; a chat
  a person went back in is session format 3, which 0.3.1 refuses); subagents (`explore`, `/task`, `@agent`, several at once,
  limits); `/btw`, `/tasks`, `/context`, `/permissions revoke`, `/copy`; MCP prompts and resources; the settings page with
  sign-in and typed secrets; terminals in the page and the desktop app; the notice of a new version and `hae update` (§5).

### Not implemented

- Isolation on Windows: the mode is `off: not built`. Also not built: the
  engine's own environment and memory kept from children on macOS (a key variable of `hae` itself is readable through `ps`; on Linux the supervisor refuses
  `/proc/<pid>/environ` of a process outside the command),
  the model's request to run one command outside the isolation, and skipping the `bash` credential gate under a
  full policy.

- LSP beyond diagnostics after an edit (navigation tool, warnings, other files, file watching).
- Markdown commands: `subtask` commands and argument hints of a command (a skill's `argument-hint` is shown; one
  level of command subdirectory, `/sub:name`, is read); Claude Code's
  `permissionMode`, `skills` preloading, per-agent `hooks`/`mcpServers`; reading `~/.claude/`, `~/.agents/`,
  `~/.config/opencode/`, `opencode.json`, `CLAUDE.md` (unless listed in `instructions`), `.claude/settings.json`.
- Hooks: other events, JSON output from hooks, changing arguments or approving calls, hooks in agent frontmatter. (A
  project hook's trust decision is remembered in the trust store.)
- Hot reload of any extension file (all are read at startup; a skill body is re-read when loaded), but skills:
  `/skills reload` (`Op::ReloadSkills`, SK5) loads the skill folders again on request; nothing watches the files.
- Plugins: install/update commands, registries or downloads, in-process plugin code, Claude Code plugin hooks and
  a plugin's `.mcp.json`, plugin-level permissions, signing. Skills: preloading skills into an agent, watching the
  skill files (remote skill URLs and `/skill-name` invocation are built).
- The desktop app signed or on Windows; notifications, deep links. Sharing a session with
  another person, TLS or any address but 127.0.0.1 for `hae serve` (by design: forward the port over SSH), `mcp import` and
  `skills install` from the web page (terminal only), tool durations and per-message times in the
  page, the web UI tested by a person in Safari or Firefox.
- ACP (`hae acp`): image, audio and embedded-resource prompts, the editor's MCP servers, file system and
  terminal, `session/list`/`resume`/`close`, `usage_update`, `session_info_update`, subagent updates, an agent picker.
- Updates that start by themselves, a notice of pre-releases, a "check now" on the page, release notes in the app, a signature of the project's own on the
  checksums (by decision; `hae update` and the notice exist, §5).
- Packaging: Homebrew, signed and notarised macOS binaries, a Windows build (the release workflow and the
  install script exist).
- Resuming, nesting, background or persisted subagents; children that write at the same time; a view of a child's transcript
  (a record of its calls without their outputs exists); `cache_control` on `anthropic_messages`.
- Going back (0.3.2; `/rewind`, `/undo`, `/redo`, `/retry`, and the page's and the terminal's own ways) takes back the chat and the
  files the edit tools wrote; what a command, a server or a hook changed is named, never put back.
- MCP OAuth/PKCE: implemented in 0.3.0 (MC6). MCP prompts and resources: 0.3.2 (MP1, MP2). Not built: the
  legacy SSE transport, resource templates and subscriptions, a tool result's sound and its pictures after the first (named, not kept). A dead server is restarted by `Op::McpRestart` and by the lazy restart in `hae-mcp`.
- Projects in the sidebar: a chat that moves between projects or back to no folder, forgetting a chat with no folder, copies of files for going back in one, the map and the trust of a folder that moved (both are
  kept by its path), a setting for how many projects work at once, the rules of a chat with no folder for `hae` in `~` in a terminal, the mark that a chat's record is with the team.
- `ask_user` in `hae run` outside plan mode (by design: nobody answers), `apply_patch`. (Web search is `web_search`,
  WE9.) Permission modes and plan mode are implemented in the engine
  (v0.2.1 W2) and the TUI (W4); the CLI flags (W3) are a separate package.
- PDF, office, sound and video attachments. Pictures reach a model that reads them on every dialect: through `read` (T76-001), as a
  person's attachment (`crates/hae-core/src/attach.rs`) and from an MCP tool (0.3.2).
- A terminal the agent could read or type in (by decision, §5), search in a terminal's output, a split view.
- TOML config, JSON Schema export, theme files, `tui.json`, managed/org config.
- `small_model` (removed from the schema at v0.1; a config that sets it gets the unknown-key warning).
- SQLite storage, exact local tokenizer (`estimate_tokens` is bytes/4).
- Path rules for `bash` (only `workdir` is checked against `external_directory`; command operands are not).
- A reasoning cap: no `KNOWN_MODELS` entry sets `reasoning_budget` (it can be set per model in config).
- Web engine: any run on the real network (the §5.5 smoke check,
  `hae web sources --check`, the quality table of `docs/WEB.md`); the hosted index (outside 0.3.x); PDFs on
  a `hae-search` server (its crawler queues none); TLS in `hae-search` (a reverse proxy's job); the `Crawl-delay`
  line of §1.1; the bot page's published URL and contact (`BOT_URL` is published: https://rpribau.github.io/haecceity-bot/).
- Team core: forges other than GitHub and Gitea/Forgejo (Gitea is built, tested against a fake Gitea only; Forgejo's
  browser sign-in is refused, a token works; GitLab and Azure DevOps are not built); two processes of one person
  writing one team clone at once (the in-process lock does not cover a CLI beside `hae serve`; git's own
  `index.lock` refuses the second: a verb fails and can be run again, a packet stays in the outbox for the next sync).
- `claude-subscription` (CS1): Hermes' login pool,
  per-profile login isolation and the delegated child's 5-minute cache tier are not ported.

---

## 8. Cross-cutting rules

- **Errors:** library crates use `thiserror`; only the binary uses `anyhow`. Tool failures are data (`ToolError`
  text goes to the model).
- **Logging:** `tracing` to `<state_dir>/log/hae.log` in every mode, never to stderr. The key is never logged.
- **Lints:** `unsafe_code = "forbid"` workspace-wide (`Cargo.toml`), but for `crates/hae-isolation`, whose `src/linux/sys.rs`
  is the one file with `unsafe` (the seccomp calls have no safe binding without a C library), and `crates/hae-app`, which
  denies it and allows it on one function of `src/window/macos.rs`.
- **Gate:** `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test
  --workspace`. The public repository runs it on macOS and Linux on every push to `main` and to a `dev/**` branch (`.github/workflows/ci.yml`); in a
  worktree it is run by hand.
- **Tests and the network:** HTTP tests use `wiremock` or a local listener (unverified as a blanket rule: not every
  test was audited for this document).

---

## 9. Changes since the original design

The original document (`79d54ac`) also held the parallel work-package plan (wave 1/2, per-crate acceptance tests); it
is history now and is not repeated here. Changes, with the bug or commit behind each:

| Change | Where | Evidence |
|---|---|---|
| `ToolCallFinished.metadata`, `run_with_state` | protocol, TUI | integration `e42bbfb` |
| Bash permission check rebuilt on tree-sitter-bash, fail closed (was a `&&`/`\|\|`/`;`/`\|` splitter) | `hae-tools/src/builtin/bash/permission.rs` | `c957c54`, `7e914f9`, `b0b8239`; T1-001, T3-001, T4-001, T5-001..006, T7-001..006, T8-001..009, T10-001..006 |
| Markers `UNPARSED`/`INTERPRETER_INPUT` always ask, even under `* allow` | `hae-core/src/permission.rs` | `96cc351` |
| "Always" only for an allowlist of programs | `bash.rs` `ALWAYS` | T7-006, T8-006, T10-004 |
| Path rules on the symlink-resolved spelling | `hae-core/src/permission.rs` | T1-003, T3-002, T3-009, T5-008, T5-010 |
| `AgentEvent::Reminder` + `ReminderKind`; empty/markup/intent reminders | protocol, `run.rs` | T6-001 `fb8c08b`, `bb4e29e` |
| Failed-command, degenerate, verify-edits, repeated-error reminders | `run.rs` | `29ce027`, `653765c` |
| Empty final step fails instead of completing; degenerate check on reasoning | `run.rs` | T13-001 `b2fc771` |
| A stream that ends with no `finish_reason` fails the turn | `run.rs` | T1-004 |
| Interrupt keeps the partial answer | `run.rs` | T1-009 |
| Doom guard also on a call that failed twice; headless `--auto` rejects it with feedback; stop after 5; exit 3 | `run.rs`, `main.rs` | `bb4e29e`, `110516f`, `8480f04` |
| Max-steps answer: tools kept, markup stripped from history and display | `run.rs` | T2-002, T3-006, T5-011 |
| Idle stream retried after output | `run.rs` | T15-002 `ab55f71` |
| Mid-stream transport errors retried (no tool call yet) | `run.rs` | T17-002 `06dbebe` |
| 429 waited out (15 min budget, `Retry-After` capped at 120 s); not counted in `max_retries` | `run.rs`, `error.rs`, `client.rs` | T17-001 `06dbebe` |
| TLS-root fallback and cause chains | `hae-provider/src/http.rs` | T15-001 `5c8ffe7` |
| `build_client` for `webfetch` and MCP HTTP; `SSL_CERT_FILE` roots on every platform | `http.rs`, `webfetch.rs`, `hae-mcp/src/lib.rs` | T15-001 (B1) `44aa622` |
| Bolt thought blocks routed to reasoning | `hae-provider/src/sse.rs` | T9-002 `daefaa2`, T11-001 `7478219` |
| Edit: batch `edits`, closest block, multiple-match listing, destructive-edit warning, fuzzy re-indent fixes | `edit.rs` | `df13dba`, `8247f19`, `0e1503d`, T2-001, T2-003, T3-004, T5-007, T5-009, T9-001, T11-002 |
| Did-you-mean for missing paths | `builtin/mod.rs` | `fb1a226` |
| Argument coercion | `registry.rs` | `873ba1b` |
| Bash: exit code in the output; background jobs return at once, are drained, and stopped at exit | `bash.rs` | `8247f19`, T1-011, T3-003, T3-008 `799c550` |
| MCP: first request waits for servers; dead server reported; per-call timeout | `run.rs`, `hae-mcp` | T1-006, T1-007, T1-008, T3-010 |
| `hae run "/name args"` runs custom commands | `main.rs` | T1-005 |
| New crate `hae-lsp` (LSP client, tested against a fake server; wired into core by F10, next row) | `crates/hae-lsp/` | F9 §B7 and "Implementation notes (F9)" |
| LSP errors after `edit`/`write` appended to the result (`lsp.*` keys, off by default; project servers asked `project_code`) | `hae-config/src/{schema,load}.rs`, `hae-core/src/{lsp,run}.rs` | F10, §B7 and "Implementation notes (F10)" |
| Library crates log with `tracing` | all | T1-013 `bc5c7f0` |
| TUI: prompts queue during a turn | `hae-tui/src/app.rs` | T1-014, T3-005, T3-007 |
| Failure ledger (one line of counts per turn) and `hae learn` | `hae-core/src/ledger.rs`, `run.rs`, `main.rs` | F11 |
| Evidence trace: records, working-tree scan after `bash`, redaction, caps, `verify.trace`/`verify.ignore` | `hae-core/src/{trace,run,lib}.rs`, `hae-config/src/schema.rs` | V1 |
| Verdict at turn end, ledger `v` 2, `hae learn` evidence line, `[verdict]` line, `verify.report`/`protected`/`deliverables` | `hae-core/src/{verdict,run,ledger,trace}.rs`, `hae-config/src/{schema,load}.rs`, `hae/src/main.rs` | V3 |
| Declared check: `verify.command`/`timeout_ms`, `--check`, exit 4, project check trust item, hook exit 0 as a check, `turn_end` stdin `verdict` | `hae-config/src/{schema,load}.rs`, `hae-core/src/{hooks,run,permission}.rs`, `hae/src/main.rs`, `hae-tui/src/render.rs` (`trust_summary`) | V6 |
| Verdict surfaces: TUI segment, summary line, evidence panel (`ctrl+g`), `verify.strict` exit 4, `verdict` in bench/eval summaries | `hae-tui/src/{app,render,keymap}.rs`, `hae/src/main.rs`, `hae-config/src/schema.rs`, `bench/summarize.py`, `eval/run.py` | V5 |
| Advisory reminder: `verify.remind`, `Reminder{Verdict}` once per turn on `unchecked`/`failing` without a declared check | `hae-core/src/run.rs`, `hae-config/src/schema.rs` | V8 |
| Verdict user guide, `eval/run.py --check-visible` and trace copy, M2 live measurement | `docs/VERIFY.md`, `eval/run.py`, `docs/eval/verdict.md` | V10 |
| M2 findings: a passing build-and-test is its own run, the check protects its scripts and tests only, `--check-visible` passes `verify.protected` | `hae-core/src/{trace,verdict,run}.rs`, `eval/run.py` | T41-001, T41-002 |
| `hae trace show`/`replay`, `Trace::from_events`, `--version` trace line, M1 replay script and report | `hae/src/main.rs`, `hae-core/src/trace.rs`, `hae-tools/src/builtin/bash.rs` (`command_patterns`), `eval/verdict_replay.py`, `docs/eval/verdict-replay.md` | V4 |
| Hooks: `session_start`, `pre_tool`, `post_tool`, `turn_end` (exit 2 blocks, appends or continues ≤ 3 times), `HookFinished` events, project hooks asked through the trust manager, API key env removed | `hae-config/src/schema.rs`, `load.rs`, `hae-core/src/hooks.rs`, `run.rs` | F6 |
| Markdown agents and commands, `extensions.project`, config warnings as startup `Error` events, `hae extensions` | `hae-config/src/discover.rs`, `load.rs`, `schema.rs`; `hae-core/src/agent.rs`, `run.rs`; `main.rs` | F3 |
| Subagents: `task` tool, child engine (inherited asks and denies, no nesting, read-only ones in parallel), `AgentEvent::Subagent` emitted | `hae-core/src/task.rs`, `run.rs`, `hae-protocol` (`keys::TASK`) | F7a |
| Subagent front ends: TUI status line under the `task` row, child errors in `--format text`, eval/bench scripts unwrap `subagent` events (`task` in contamination's `BUILTIN`) | `hae-tui/src/{app,render}.rs`, `main.rs::print_text`, `bench/{summarize,contamination}.py` | F7b |
| `/learn` with the hidden `learn` agent; `.hae/learned.md` loaded (4 KiB cap) and shown by `hae extensions` | `hae-core/src/{learn,agent,prompt,run}.rs`, `main.rs` | F12 |
| Skills: `SKILL.md` discovery, `skills.paths`, `skill` tool offered only when a skill survives the permission filter (subagents too), `skill` permission key, `prune` keeps skill results, `skill` rows in `hae extensions` | `hae-config/src/skills.rs`, `load.rs`, `schema.rs`; `hae-core/src/skill.rs`, `run.rs`, `compaction.rs`; `hae-protocol` (`keys::SKILL`); `main.rs` | F5 |
| Plugins: `plugin.jsonc`/Claude Code plugin directories (agents, commands, skills; whitelisted `config` for hooks, MCP, LSP servers), `plugins.paths`/`plugins.disabled`, one ordering function for layers and skill roots, `HAE_PLUGIN_DIR`, `plugin` rows and plugin-named items in `hae extensions` | `hae-config/src/plugins.rs`, `load.rs`, `schema.rs`; `hae-core/src/hooks.rs`; `main.rs` | F8 |
| Trust layer: trust manager for `mcp_project_server`/`project_code`, project command `` !`cmd` `` items, project `provider` dropped, out-of-root project `instructions`/`{file:}` refused, `hae run` never approves trust items (TR2), the trust screen (TR3), installed skills and plugins as items (TR4, TR5), `edit` asks for config files | `load.rs`, `permission.rs`, `run.rs`, `command.rs`, `main.rs` | T24-001, F1 |
