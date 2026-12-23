// The sections and rows of Settings (UI-DESIGN-2 §5.3.2): every setting Haecceity has, grouped by what a person is
// doing. A row names the config keys it shows (`keys`, read from `/config` data's `settings`) and the ones it covers
// without a value of its own (`covers`: map entries, tables); `tests/settings.test.tsx` checks that every key the
// engine serves (crates/hae-core/src/commands/config.rs) is a row here or in `NOT_SHOWN`.
//
// How a row changes (`change`): "page" here and now through wire v1 (§5.3.4); "save" one of S2's allowlist
// (`save.ts`: a control that writes your config, and "Or in the file"); "file" a key of your config, shown with the
// exact JSON; "command" a terminal command, shown exactly; "none" read-only facts.
import type { SettingsTab } from "../../state/dialogs";
import type { SaveKey } from "./save";

export type Change = "page" | "save" | "file" | "command" | "none";
export type Group = "Model" | "Safety" | "Tools" | "Memory and knowledge" | "This page";
export const GROUPS: Group[] = ["Model", "Safety", "Tools", "Memory and knowledge", "This page"];

/** A block a section draws besides plain rows (its own file in pages/settings/). */
export type Block = "providers" | "rules" | "servers" | "skills" | "hooks" | "store" | "layers" | "theme" | "chat-model" | "chat-mode" | "memory-review" | "export" | "doctor";

export interface RowDef {
  /** Unique in the page: the config key, or a name for rows without one. Used in the row's id and the palette. */
  id: string;
  label: string;
  /** One line of what it does. */
  meaning: string;
  /** Config keys whose values this row shows, in order. */
  keys?: string[];
  /** Config keys (or `prefix.*` patterns) this row stands for without showing their values one by one. */
  covers?: string[];
  change: Change;
  /** S2's key and its control. */
  save?: SaveKey;
  control?: "toggle" | "select-model" | "select-agent" | "select-naming" | "modes" | "fallbacks" | "favorites";
  /** The exact change: the JSON for your config, or the command. Default: the first key with its current value. */
  how?: string;
  /** Drawn by a section block instead of key values. */
  block?: Block;
  /** Not in this build yet (the web engine's rows). */
  soon?: boolean;
  /** Where a fixed value comes from when no key does ("Model profile", "This chat", "This browser"). */
  pageOrigin?: "chat" | "browser" | "profile" | "command_line";
}

export interface SectionDef {
  id: SettingsTab;
  group: Group | null;
  title: string;
  /** One line of what the section is for. */
  lede: string;
  rows: RowDef[];
}

/** Keys of the config the page does not show (S1's `NOT_SHOWN` and the reasons, Design §5.3.2). */
export const NOT_SHOWN: Record<string, string> = {
  version: "the schema version a file declares",
  "tui.theme": "the terminal's",
  "tui.ascii": "the terminal's",
  "tui.motion": "the terminal's",
  "tui.show_thinking": "the terminal's",
  "tui.keybinds": "the terminal's",
  "tui.mouse": "the terminal's",
  team: "the team layer's settings (rows come with the Team place)",
  forge: "forges by host (rows come with the Team place)",
  web: "the web engine's settings: the Web section's rows (each with its key in your file); /web shows the state",
  mcp_catalog: "the catalog of Add a server (0.3.1; rows come with Connections)",
  isolation: "the isolation of the commands the agent runs (SANDBOX-CHILDREN.md §4.5; your own file only)",
};

export const USER_CONFIG = "~/.config/hae/hae.jsonc";

export const SECTIONS: SectionDef[] = [
  { id: "overview", group: null, title: "Overview", lede: "What needs you, the few settings that matter most, and where every value comes from.", rows: [] },
  {
    id: "models",
    group: "Model",
    title: "Models",
    lede: "Which model answers, what it falls back to, and how much it thinks.",
    rows: [
      { id: "model", label: "Model for new chats", meaning: "The model every new chat starts on. This chat's model is in the composer.", keys: ["model"], change: "save", save: "model", control: "select-model" },
      { id: "chat-model", label: "Model in this chat", meaning: "Changes now, for this chat only.", change: "page", block: "chat-model", pageOrigin: "chat" },
      { id: "fallback_models", label: "Fallback models", meaning: "Tried in order when the main model's provider fails.", keys: ["fallback_models"], change: "save", save: "fallback_models", control: "fallbacks", how: `"fallback_models": ["openrouter/qwen/qwen3-coder"]` },
      { id: "ui.favorite_models", label: "Favourite models", meaning: "Listed first in every model picker. The star in the picker adds and removes them.", keys: ["ui.favorite_models"], change: "save", save: "ui.favorite_models", control: "favorites", how: `"ui": { "favorite_models": ["nvidia/nvidia/nemotron-3-ultra-550b-a55b"] }` },
      { id: "thinking", label: "Thinking levels", meaning: "What each model can do: off, low, medium, high, and xhigh and max on the Claude models that take them. Low and medium are measured budgets where the model's profile has them.", change: "file", pageOrigin: "profile", how: `"models": { "<provider/model>": { "reasoning_budget": 4096 } }` },
      { id: "models", label: "Model overrides", meaning: "Context window, output cap, temperature and request options for one model.", covers: ["models.*"], change: "file", how: `"models": { "<provider/model>": { "context_window": 131072, "max_output_tokens": 16384 } }` },
      { id: "default_agent", label: "Agent for new chats", meaning: "The agent a chat starts in: its prompt, tools and permissions. A project cannot choose it.", keys: ["default_agent"], change: "save", save: "default_agent", control: "select-agent" },
      { id: "agents", label: "Agents", meaning: "Defined in your config or as Markdown files; a project's wait in Review.", covers: ["agent.*"], change: "file", how: `<config dir>/agents/<name>.md  ·  "agent": { "<name>": { "model": "…" } }` },
      { id: "subagents", label: "Helpers", meaning: "Whether the model may hand a search to a helper, how many run at once and in one turn, and what they may spend.", keys: ["subagents.explore", "subagents.parallel", "subagents.parallel_by_provider", "subagents.batch", "subagents.per_turn", "subagents.tokens_per_turn", "subagents.seconds", "subagents.result_bytes"], change: "file", how: `"subagents": { "parallel": 3, "per_turn": 8 }` },
      { id: "commands", label: "Your commands", meaning: "Slash commands from your config and Markdown files.", covers: ["command.*"], change: "file", how: `<config dir>/commands/<name>.md  ·  "command": { "<name>": { "template": "…" } }` },
    ],
  },
  {
    id: "providers",
    group: "Model",
    title: "Providers and keys",
    lede: "Where requests go and where each provider's key comes from: your config, the environment of hae serve, or the key file. Set up a model takes a key once and saves it in the key file; this page never shows one.",
    rows: [
      { id: "providers", label: "Providers", meaning: "", block: "providers", change: "none", covers: ["providers.*", "provider.dialect", "provider.base_url", "provider.api_key", "provider.api_key_env", "provider.env_file", "provider.headers", "provider.settings"] },
      { id: "provider.connect_timeout_ms", label: "Connect timeout", meaning: "TCP and TLS connect, every provider.", keys: ["provider.connect_timeout_ms"], change: "file" },
      { id: "provider.first_byte_timeout_ms", label: "Wait for the first byte", meaning: "Until the response headers arrive.", keys: ["provider.first_byte_timeout_ms"], change: "file" },
      { id: "provider.stream_idle_timeout_ms", label: "Stream pause limit", meaning: "Between two chunks of an answer.", keys: ["provider.stream_idle_timeout_ms"], change: "file" },
      { id: "provider.max_retries", label: "Retries", meaning: "After a 5xx, a timeout or a transport error. Rate limits are waited out separately.", keys: ["provider.max_retries"], change: "file" },
      { id: "provider.requests_per_minute", label: "Requests per minute", meaning: "Spacing on Haecceity's side; halved for 60 s after three rate limits in a row.", keys: ["provider.requests_per_minute"], change: "file", how: `"provider": { "requests_per_minute": 30 }` },
      { id: "endpoints", label: "Your own endpoints", meaning: "Any OpenAI-compatible or Anthropic server, local or remote.", change: "file", how: `"providers": { "mine": { "base_url": "http://localhost:8080/v1", "api_key_env": ["MINE_KEY"] } }` },
    ],
  },
  {
    id: "permissions",
    group: "Safety",
    title: "Permissions",
    lede: "What runs without asking. Rules are read here and written in your config: the page never loosens what Haecceity asks.",
    rows: [
      { id: "tui.permission_mode", label: "Mode for new chats", meaning: "Manual asks before edits and commands; Accept edits lets edits run; Auto runs tools and asks only about trust and repeats; Plan changes nothing. YOLO is never a start mode.", keys: ["tui.permission_mode"], change: "save", save: "tui.permission_mode", control: "modes" },
      { id: "chat-mode", label: "Mode in this chat", meaning: "Changes now, for this chat only (⇧⇥ in the composer).", change: "page", block: "chat-mode", pageOrigin: "chat" },
      { id: "yolo", label: "YOLO", meaning: "Approves every call except the floor below. Only when the server is started with --yolo, in a git repository, not as root.", change: "command", pageOrigin: "command_line", how: "hae serve --yolo" },
      { id: "floor", label: "Always asks, in every mode", meaning: "Project code that has not been approved, a call that keeps failing, Haecceity's own config files, the memory folder, the knowledge store, the trust store.", change: "none" },
      { id: "permission", label: "Your rules", meaning: "Evaluated after the mode; the last matching rule wins. A project's rules can only add asks and denies.", block: "rules", covers: ["permission", "agent.*.permission"], change: "file", how: `"permission": { "bash": { "cargo test *": "allow" } }` },
      { id: "extensions.project", label: "Read this project's extensions", meaning: "Its agents, commands, hooks, plugins and MCP servers. They still wait in Review before any of them runs.", keys: ["extensions.project"], change: "file" },
    ],
  },
  {
    id: "verify",
    group: "Safety",
    title: "Verification",
    lede: "How Haecceity decides a turn's evidence word (Checked, Verified, Unchecked, Failing).",
    rows: [
      { id: "verify.command", label: "Project check", meaning: "A command that proves the project works; its exit decides Verified or Failing.", keys: ["verify.command"], change: "file", how: `"verify": { "command": "cargo test --workspace" }` },
      { id: "verify.report", label: "Evidence after each turn", meaning: "Off removes the outcome line.", keys: ["verify.report"], change: "file" },
      { id: "verify.trace", label: "Keep a trace of each session", meaning: "The record the evidence is judged from.", keys: ["verify.trace"], change: "file" },
      { id: "verify.protected", label: "Protected files", meaning: "Changing one flags the turn.", keys: ["verify.protected"], change: "file", how: `"verify": { "protected": ["tests/**"] }` },
      { id: "verify.deliverables", label: "Files that must exist", meaning: "Missing at the end flags the turn.", keys: ["verify.deliverables"], change: "file", how: `"verify": { "deliverables": ["CHANGELOG.md"] }` },
      { id: "verify.ignore", label: "Files the evidence ignores", meaning: "Changes here do not count as edits.", keys: ["verify.ignore"], change: "file", how: `"verify": { "ignore": ["*.log"] }` },
      { id: "verify.remind", label: "Remind the model to check", meaning: "One reminder before a turn would end unchecked.", keys: ["verify.remind"], change: "save", save: "verify.remind", control: "toggle" },
      { id: "verify.timeout_ms", label: "Check timeout", meaning: "How long the project check may run.", keys: ["verify.timeout_ms"], change: "file" },
      { id: "verify.strict", label: "Strict (headless only)", meaning: "hae run exits with an error when a turn ends unchecked.", keys: ["verify.strict"], change: "file" },
    ],
  },
  {
    id: "connections",
    group: "Tools",
    title: "Connections",
    lede: "MCP servers give the model more tools. Add one from the MCP Registry here, any other in a terminal; keys and tokens never pass through this page.",
    rows: [
      { id: "servers", label: "MCP servers", meaning: "", block: "servers", covers: ["mcp.*"], change: "none" },
      // MC4 (MOCKS-031 decision 1): the entry sits right under the list; the control is Settings.tsx's `mcp-add` part.
      { id: "mcp-add", label: "Add a server", meaning: "From the MCP Registry: servers that run elsewhere, so nothing is installed on this machine. Any other server: hae mcp add or hae mcp import in a terminal.", change: "page" },
      { id: "mcp.startup_timeout_ms", label: "Start timeout", meaning: "Connect and the first tool list, per server. 15 s unless a server sets it.", change: "file", how: `"mcp": { "<server>": { "startup_timeout_ms": 15000 } }` },
      { id: "mcp.tool_timeout_ms", label: "Tool timeout", meaning: "Each call, per server. 120 s unless a server sets it.", change: "file", how: `"mcp": { "<server>": { "tool_timeout_ms": 120000 } }` },
      { id: "mcp.include", label: "Which tools a server offers", meaning: "Globs on the server's own tool names.", change: "file", how: `"mcp": { "<server>": { "exclude": ["delete_*"] } }` },
    ],
  },
  {
    id: "skills",
    group: "Tools",
    title: "Skills and plugins",
    lede: "Instructions and bundles the model can load when a task matches.",
    rows: [
      { id: "skills", label: "Skills", meaning: "", block: "skills", change: "none" },
      { id: "skills.paths", label: "Extra skill folders", meaning: "Read besides your config folder's skills and the project's .hae/skills.", keys: ["skills.paths"], change: "file", how: `"skills": { "paths": ["~/.claude/skills"] }` },
      { id: "skills-install", label: "Install a skill", meaning: "From the Hermes hub, GitHub or a folder; scanned before it is kept.", change: "command", how: "hae skills install <identifier>" },
      { id: "plugins", label: "Plugins", meaning: "Folders that bundle agents, commands, skills, MCP servers and hooks.", keys: ["plugins.paths", "plugins.disabled"], change: "file", how: `"plugins": { "disabled": ["<name>"] }` },
    ],
  },
  {
    id: "code",
    group: "Tools",
    title: "Language servers and hooks",
    lede: "Programs Haecceity starts beside the model.",
    rows: [
      { id: "lsp.enabled", label: "Language servers", meaning: "Diagnostics after each edit, from rust-analyzer, gopls, pyright and others found on PATH.", keys: ["lsp.enabled"], change: "save", save: "lsp.enabled", control: "toggle" },
      { id: "lsp.wait_ms", label: "Wait for diagnostics", meaning: "How long an edit waits for the language server's answer.", keys: ["lsp.wait_ms"], change: "file" },
      { id: "lsp.servers", label: "Your language servers", meaning: "Servers added or changed in your config.", covers: ["lsp.servers.*"], change: "file", how: `"lsp": { "servers": { "<id>": { "command": ["…"], "extensions": [".rs"] } } }` },
      { id: "hooks", label: "Hooks", meaning: "Commands run at session start, before and after tools, and at the end of a turn.", block: "hooks", covers: ["hooks.*"], change: "file", how: `"hooks": { "<id>": { "event": "post_tool", "command": "…" } }` },
    ],
  },
  {
    id: "web",
    group: "Tools",
    title: "Web",
    lede: "Reading pages and searching the web with Haecceity's own engine: public sources chosen per query, a local index of pages read. /web in a chat shows its state, its sources and its request log.",
    rows: [
      { id: "webfetch", label: "Reading a web page", meaning: "webfetch asks in Manual and Accept edits and runs in Auto, unless one of your rules says otherwise. Private and local addresses are refused.", change: "file", how: `"permission": { "webfetch": "allow" }` },
      { id: "web.enabled", label: "Web search", meaning: "Searches public sources chosen per query; nothing goes to a search company.", change: "file", how: `"web": { "enabled": false }` },
      { id: "web.index.record", label: "Keep a local index of pages read", meaning: "Pages the agent read, kept on this machine to search again.", change: "file", how: `"web": { "index": { "record": false } }` },
      { id: "web.domains", label: "Allowed and blocked sites", meaning: "Empty allows any public host. A project can only add blocks.", change: "file", how: `"web": { "deny_domains": ["*.example.com"] }` },
      { id: "web.limits", label: "Limits", meaning: "Searches per turn and session, fetches per turn.", change: "file", how: `"web": { "limits": { "searches_per_turn": 8 } }` },
    ],
  },
  {
    id: "memory",
    group: "Memory and knowledge",
    title: "Memory and context",
    lede: "What every new session starts with, and how a long chat stays inside the model's window.",
    rows: [
      { id: "instruction-files", label: "Instruction and memory files", meaning: "Read at the start of every session in this project, in this order.", block: "memory-review", change: "file", how: "Edit AGENTS.md (or CLAUDE.md) in the project" },
      { id: "instructions", label: "More instruction files", meaning: "Listed in your config; read in order after AGENTS.md.", keys: ["instructions"], change: "file", how: `"instructions": ["docs/STYLE.md"]` },
      { id: "learn.ledger", label: "Learn from failed calls", meaning: "A local ledger of repeated failures, used to warn the model.", keys: ["learn.ledger"], change: "save", save: "learn.ledger", control: "toggle" },
      { id: "compaction.auto", label: "Compact long chats", meaning: "Summarise older turns when the context is nearly full. /compact does it now.", keys: ["compaction.auto"], change: "save", save: "compaction.auto", control: "toggle" },
      { id: "compaction.prune", label: "Drop old tool outputs first", meaning: "Before summarising, replace old tool outputs with a short note.", keys: ["compaction.prune"], change: "file" },
      { id: "compaction.reserved_tokens", label: "Room kept for the answer", meaning: "Tokens left free when deciding to compact; empty uses the model's output cap.", keys: ["compaction.reserved_tokens"], change: "file", how: `"compaction": { "reserved_tokens": 20000 }` },
      { id: "tool_output", label: "Tool output kept in the chat", meaning: "Longer output is saved to a file the model can read.", keys: ["tool_output.max_lines", "tool_output.max_bytes"], change: "file" },
    ],
  },
  {
    id: "knowledge",
    group: "Memory and knowledge",
    title: "Knowledge",
    lede: "The map of this project the agent reads before it greps. Built from the files, git and your sessions without a model.",
    rows: [
      { id: "store", label: "The store", meaning: "", block: "store", change: "page" },
      { id: "knowledge.model.mode", label: "Name things after each turn", meaning: "One extra request after a turn that ran a tool: it names decisions, problems, facts and topics, each with its evidence.", keys: ["knowledge.model.mode"], change: "save", save: "knowledge.model.mode", control: "toggle" },
      { id: "knowledge.model.model", label: "Model for naming", meaning: "Empty uses the session's model. Another provider here receives the turn text.", keys: ["knowledge.model.model"], change: "save", save: "knowledge.model.model", control: "select-naming" },
      { id: "knowledge.budget", label: "Budget", meaning: "Tokens the naming step may use per turn and per session.", keys: ["knowledge.model.max_tokens_per_turn", "knowledge.model.max_tokens_per_session"], change: "file" },
      { id: "knowledge.enabled", label: "Knowledge map", meaning: "Off removes the map, the knowledge tool and the map block from the prompt.", keys: ["knowledge.enabled"], change: "save", save: "knowledge.enabled", control: "toggle" },
      { id: "knowledge.map_tokens", label: "Map in the prompt", meaning: "The budget of the map block every session starts with; 0 removes it.", keys: ["knowledge.map_tokens"], change: "file" },
      { id: "knowledge.tool_max_chars", label: "Knowledge tool answer", meaning: "The longest answer the knowledge tool gives the model.", keys: ["knowledge.tool_max_chars"], change: "file" },
      { id: "knowledge.exclude", label: "Folders left out", meaning: "Besides .gitignore, target/ and node_modules/. A project may add to it.", keys: ["knowledge.exclude"], change: "file", how: `"knowledge": { "exclude": ["eval/**"] }` },
      { id: "knowledge.languages", label: "Languages read for symbols", meaning: "Others are file nodes only.", keys: ["knowledge.languages"], change: "file" },
      { id: "knowledge.git", label: "Read git history", meaning: "The recent commits and the files each touched.", keys: ["knowledge.git"], change: "file" },
      { id: "knowledge.hint", label: "Point the model to the map", meaning: "The map's answer at the end of a grep, glob or list that names something the map holds, and a pointer to grep when the map has nothing. Not turned off by \"Map hits on your message\" at 0.", keys: ["knowledge.hint"], change: "file" },
      { id: "knowledge.retrieve_tokens", label: "Map hits on your message", meaning: "What the map knows about the names in your message, attached to it: the budget of that block. 0 turns off this block only; the answer on a search is \"Point the model to the map\".", keys: ["knowledge.retrieve_tokens"], change: "file" },
      { id: "knowledge.chats.enabled", label: "Chats on the map", meaning: "Each chat's place: what it changed, with lines and commits, its turns and notes. Off deletes their rows at the next build; the session files stay.", keys: ["knowledge.chats.enabled"], change: "file" },
      { id: "knowledge.chats.text", label: "Text of a chat kept on the map", meaning: "Characters of a turn's prompt and of its answer the map keeps for the newest chats (300 to 4 000), and how many chats keep it; older chats keep 300.", keys: ["knowledge.chats.turn_chars", "knowledge.chats.long_chats"], change: "file" },
      { id: "knowledge.chats.retrieve", label: "Say when a chat changed it", meaning: "Map hits on your message end with the day a chat last changed the file or symbol; never a chat's title or text.", keys: ["knowledge.chats.retrieve"], change: "file" },
      { id: "knowledge.chats.retain_days", label: "Empty the text of older chats", meaning: "0 keeps it. N empties the map's text of chats older than N days; their place, lines and notes stay, and the session files are kept.", keys: ["knowledge.chats.retain_days"], change: "file" },
      { id: "knowledge.limits", label: "Size limits", meaning: "Files read, the largest file, and nodes kept.", keys: ["knowledge.max_files", "knowledge.max_file_bytes", "knowledge.max_nodes"], change: "file" },
    ],
  },
  {
    id: "appearance",
    group: "This page",
    title: "Appearance",
    lede: "How this page looks. Kept in this browser.",
    rows: [
      { id: "theme", label: "Theme", meaning: "System follows your computer's light or dark setting.", block: "theme", change: "page", pageOrigin: "browser" },
      { id: "keys", label: "Keyboard", meaning: "⌘K go to anything · / commands · ⇧⇥ next mode · Esc stop · F6 next region.", change: "none" },
    ],
  },
  {
    id: "server",
    group: "This page",
    title: "Server and data",
    lede: "The hae serve this page talks to, and where Haecceity keeps things on this machine.",
    rows: [
      { id: "address", label: "Address", meaning: "This machine only; refuses any other host or origin.", change: "command", pageOrigin: "command_line", how: "hae serve --port <port>" },
      { id: "max-sessions", label: "Live chats at once", meaning: "Past this an idle chat is closed (saved).", change: "command", pageOrigin: "command_line", how: "hae serve --max-sessions 8" },
      { id: "pairing", label: "Paired browsers", meaning: "A restart of the server ends every pairing.", change: "command", how: "In the terminal running hae serve: p then Enter prints a new link" },
      { id: "folders", label: "Sessions, traces, logs and the knowledge store", meaning: "Haecceity's data and state folders on this machine.", change: "command", how: "hae doctor" },
      { id: "log", label: "Log level", meaning: "How much hae serve writes to its log.", change: "command", how: "HAE_LOG=debug hae serve" },
      { id: "export", label: "Export this chat", meaning: "Writes the transcript inside the project; never a key.", block: "export", change: "page" },
    ],
  },
  { id: "layers", group: "This page", title: "Config files", lede: "Where every value comes from, lowest precedence first. A later file wins key by key; a project file can only restrict.", rows: [{ id: "layers", label: "Layers", meaning: "", block: "layers", change: "none" }] },
  {
    id: "about",
    group: "This page",
    title: "About",
    lede: "This build of Haecceity and its web page.",
    rows: [
      { id: "version", label: "Haecceity", meaning: "Web UI alpha.", change: "none" },
      { id: "doctor", label: "Check the setup", meaning: "Keys, providers, MCP servers, the store and the config, as /doctor answers.", block: "doctor", change: "page" },
      { id: "licences", label: "Licences", meaning: "Haecceity is MIT. Inter is SIL OFL 1.1. The third-party licences of the page and the binary.", change: "none" },
      { id: "docs", label: "Documentation", meaning: "https://github.com/rpribau/Haecceity/blob/main/docs/WEB-UI.md · https://github.com/rpribau/Haecceity/blob/main/docs/PROVIDERS.md · https://github.com/rpribau/Haecceity/blob/main/docs/MCP.md · https://github.com/rpribau/Haecceity/blob/main/docs/KNOWLEDGE.md", change: "none" },
    ],
  },
];

export const sectionOf = (id: SettingsTab): SectionDef => SECTIONS.find((s) => s.id === id) ?? SECTIONS[0]!;

/** The DOM id of a row (search and the palette land on it). */
export const rowDomId = (section: string, row: string) => `set-${section}-${row.replace(/[^a-z0-9]+/gi, "-")}`;
