// What the mock wire answers for Settings (UI-DESIGN-2 §5.3): `/config` and `/permissions` data in the JSON contract
// of docs/design/notes/S1.md, and `/mcp` rows with their origin and sign-in state. A planted secret
// (`PLANTED_SECRET`) appears nowhere here on purpose: the server never sends one, and the page must not invent one.
import { capabilities } from "./ask-fixtures";
import type { MockWireOptions } from "./mock-wire";
import type { EntryMap, HostRowFixture, SettingsHostFixture } from "./settings-host";

const USER = "~/.config/hae/hae.jsonc";
const s = (key: string, value: unknown, def: unknown, origin = "default", path: string | null = null, restricted = false) => ({
  key,
  value,
  default: def,
  origin,
  path,
  project_restricted: restricted,
});
const provider = (dialect: string, base_url: string, set: boolean, variable: string | null) => ({
  dialect,
  base_url,
  api_key: { set, variable },
  api_key_env: variable ? [variable] : [],
  headers: [],
  connect_timeout_ms: 10000,
  first_byte_timeout_ms: 300000,
  stream_idle_timeout_ms: 120000,
  requests_per_minute: null,
  settings: [],
});

export const configData = {
  model: "nvidia/nemotron-3-ultra",
  layers: [
    { origin: "global", path: "/Users/me/.config/hae/hae.jsonc", code: "user" },
    { origin: "project", path: "/work/my-project/.hae/config.jsonc", code: "project" },
  ],
  warnings: ["/work/my-project/.hae/config.jsonc: knowledge.model.max_tokens_per_session from a project config is ignored"],
  agent_models: [],
  settings: [
    s("model", "nvidia/nemotron-3-ultra", null, "user", USER),
    s("fallback_models", ["openrouter/qwen/qwen3-coder"], [], "user", USER),
    s("ui.favorite_models", [], [], "default", null, true),
    s("default_agent", null, null, "default", null, true),
    s("instructions", [], []),
    s("provider.dialect", "openai_chat", "openai_chat", "default", null, true),
    s("provider.base_url", "https://integrate.api.nvidia.com/v1", "https://integrate.api.nvidia.com/v1", "default", null, true),
    s("provider.api_key", { set: true, variable: "NVIDIA_API_KEY" }, { set: false, variable: "NVIDIA_API_KEY" }, "default", null, true),
    s("provider.api_key_env", ["NVIDIA_API_KEY"], ["NVIDIA_API_KEY"], "default", null, true),
    s("provider.env_file", null, null, "default", null, true),
    s("provider.headers", [], [], "default", null, true),
    s("provider.connect_timeout_ms", 10000, 10000, "default", null, true),
    s("provider.first_byte_timeout_ms", 300000, 300000, "default", null, true),
    s("provider.stream_idle_timeout_ms", 120000, 120000, "default", null, true),
    s("provider.max_retries", 5, 5, "default", null, true),
    s("provider.requests_per_minute", 30, 30, "default", null, true),
    s("provider.settings", [], [], "default", null, true),
    s("compaction.auto", true, true),
    s("compaction.prune", false, false),
    s("compaction.reserved_tokens", null, null),
    s("tool_output.max_lines", 2000, 2000),
    s("tool_output.max_bytes", 51200, 51200),
    s("tui.permission_mode", null, null, "default", null, true),
    s("learn.ledger", true, true),
    s("extensions.project", true, true, "default", null, true),
    s("terminal.enabled", true, true, "default", null, true),
    s("folders.browse", true, true, "default", null, true),
    s("update.check", true, true, "default", null, true),
    s("skills.paths", [], []),
    s("plugins.paths", [], []),
    s("plugins.disabled", [], []),
    s("lsp.enabled", false, false, "default", null, true),
    s("lsp.wait_ms", 5000, 5000),
    s("verify.trace", true, true, "default", null, true),
    s("verify.ignore", [], [], "default", null, true),
    s("verify.report", true, true, "default", null, true),
    s("verify.protected", ["tests/**"], [], "project", ".hae/config.jsonc", true),
    s("verify.deliverables", [], [], "default", null, true),
    s("verify.command", null, null),
    s("verify.timeout_ms", 300000, 300000),
    s("verify.remind", false, false, "default", null, true),
    s("verify.strict", false, false, "default", null, true),
    s("knowledge.enabled", true, true, "default", null, true),
    s("knowledge.map_tokens", 600, 600, "default", null, true),
    s("knowledge.tool_max_chars", 6000, 6000, "default", null, true),
    s("knowledge.languages", ["rust", "typescript"], ["rust", "typescript"], "default", null, true),
    s("knowledge.exclude", ["eval/**"], [], "project", ".hae/config.jsonc", true),
    s("knowledge.git", true, true, "default", null, true),
    s("knowledge.max_files", 20000, 20000, "default", null, true),
    s("knowledge.max_file_bytes", 1048576, 1048576, "default", null, true),
    s("knowledge.max_nodes", 200000, 200000, "default", null, true),
    s("knowledge.hint", true, true, "default", null, true),
    s("knowledge.retrieve_tokens", 400, 400, "default", null, true),
    s("knowledge.model.mode", "turn_end", "turn_end", "default", null, true),
    s("knowledge.model.model", null, null, "default", null, true),
    s("knowledge.model.max_tokens_per_turn", 4000, 4000, "default", null, true),
    s("knowledge.model.max_tokens_per_session", 60000, 60000, "default", null, true),
    s("providers.nvidia", provider("openai_chat", "https://integrate.api.nvidia.com/v1", true, "NVIDIA_API_KEY"), provider("openai_chat", "https://integrate.api.nvidia.com/v1", false, "NVIDIA_API_KEY"), "default", null, true),
    s("providers.openrouter", provider("openai_chat", "https://openrouter.ai/api/v1", false, "OPENROUTER_API_KEY"), provider("openai_chat", "https://openrouter.ai/api/v1", false, "OPENROUTER_API_KEY"), "default", null, true),
    s("providers.ollama", provider("openai_chat", "http://localhost:11434/v1", false, null), provider("openai_chat", "http://localhost:11434/v1", false, null), "default", null, true),
    s("providers.claude-subscription", provider("claude_code", "", false, null), provider("claude_code", "", false, null), "default", null, true),
    s("mcp.github", { type: "remote", url: "https://api.githubcopilot.com", headers: ["Authorization"], enabled: true, timeout_ms: null, startup_timeout_ms: 30000, tool_timeout_ms: null, max_output_chars: null, required: false, include: [], exclude: [], oauth: { client_id: false, client_metadata_url: false, callback_port: null, scope: null } }, null, "mcp_list", "~/.config/hae/mcp.json"),
    s("hooks.fmt", { event: "post_tool", command: "sh fmt.sh <script>", tools: [], timeout_ms: null, enabled: true }, null, "project", ".hae/config.jsonc"),
  ],
  extensions: [{ kind: "hook", name: "fmt", origin: "project", path: ".hae/config.jsonc", status: "needs approval", plugin: null }],
};

export const permissionsData = {
  mode: "manual",
  start_mode: "manual",
  floor: [{ permission: "edit", pattern: "~/.config/hae/*", action: "ask" }],
  rules: [
    { rule: { permission: "bash", pattern: "cargo test *", action: "allow" }, project: false, origin: "user", path: USER },
    { rule: { permission: "edit", pattern: "*.lock", action: "deny" }, project: true, origin: "project", path: ".hae/config.jsonc" },
  ],
  agent: "build",
  agent_rules: [],
};

const bool = { kind: "bool" } as const;
const int = (min: number, max: number, unit: "ms" | "tokens" | "lines" | "requests" | "none", zero?: "no_limit" | "off") => ({ kind: "int", min, max, unit, ...(zero ? { zero } : {}) }) as const;
const list = { kind: "list", max: 64, item_max: 256 } as const;

/** The host's rows (0.3.2 `settings/get`), agreeing with `configData` above: every kind the first step draws. */
export const hostRows: HostRowFixture[] = [
  { key: "model", kind: { kind: "model", nullable: false }, value: "nvidia/nemotron-3-ultra", default: "nvidia/nemotron-3-ultra", mine: "nvidia/nemotron-3-ultra", project: "yes", origin: "user", origin_shown: USER },
  { key: "fallback_models", kind: { kind: "models", max: 8 }, value: ["openrouter/qwen/qwen3-coder"], default: [], mine: ["openrouter/qwen/qwen3-coder"], origin: "user", project: "yes" },
  { key: "ui.favorite_models", kind: { kind: "models", max: 32 }, value: [], default: [], applies: "now" },
  { key: "default_agent", kind: { kind: "agent" }, value: null, default: null },
  {
    key: "tui.permission_mode",
    label: "How a new chat starts",
    kind: { kind: "choice", values: ["manual", "accept-edits", "plan", "auto"] },
    value: "manual",
    default: "manual",
    class: "confirmed",
    classOf: (_o, n) => (n === "manual" || n === "plan" ? "direct" : "confirmed"),
    view: (_o, n) => ({ title: n === "auto" ? "Start new chats in Auto?" : "Start new chats in Accept edits?", means: n === "auto" ? ["In Auto, new chats run commands and change files without asking you first.", "Haecceity's own rules still ask (your settings, your keys, commands like rm -rf).", "This chat is not changed. You can switch any chat back to Manual in the chat."] : ["In Accept edits, new chats change files without asking you first. They still ask before they run a command.", "This chat is not changed."] }),
    this_chat: "manual",
  },
  { key: "extensions.project", kind: bool, value: true, default: true, class: "confirmed", classOf: (_o, n) => (n === false ? "direct" : "confirmed"), view: () => ({ title: "Read this project's agents, commands and hooks again?", means: ["Every project's own agents, commands, hooks and plugins are read again; each still waits in Review."] }) },
  { key: "terminal.enabled", kind: bool, value: true, default: true, class: "confirmed", applies: "now", classOf: (_o, n) => (n === false ? "direct" : "confirmed"), view: () => ({ title: "Turn on terminals in the page?", means: ["Anyone who can use this page will be able to run commands as you."] }) },
  { key: "folders.browse", kind: bool, value: true, default: true, class: "confirmed", applies: "now", classOf: (_o, n) => (n === false ? "direct" : "confirmed"), view: () => ({ title: "Turn on folders in the page?", means: ["Anyone who can use this page will be able to see the names of your folders and open any of them as a project."] }) },
  { key: "update.check", kind: bool, value: true, default: true, class: "confirmed", applies: "now", classOf: (_o, n) => (n === false ? "confirmed" : "direct"), view: () => ({ title: "Turn off “Tell me when a new version is out”?", means: ["Haecceity stops telling you when a new version is out."] }) },
  { key: "isolation.children", kind: { kind: "choice", values: ["on", "off"] }, value: "on", default: "on", class: "never", applies: "next_start", why: "The isolation can be turned off only in your settings file, by hand." },
  { key: "provider.connect_timeout_ms", kind: int(1000, 120000, "ms"), value: 10000, default: 10000 },
  { key: "provider.first_byte_timeout_ms", kind: int(5000, 1800000, "ms"), value: 300000, default: 300000 },
  { key: "provider.requests_per_minute", kind: int(0, 600, "requests", "no_limit"), value: 30, default: 30 },
  { key: "provider.max_retries", kind: int(0, 20, "none"), value: 99, default: 5, mine: 99, origin: "user" },
  { key: "compaction.auto", kind: bool, value: true, default: true, project: "yes" },
  { key: "compaction.prune", kind: bool, value: false, default: false, project: "yes" },
  { key: "compaction.reserved_tokens", kind: int(0, 1000000, "tokens"), value: null, default: null },
  { key: "tool_output.max_lines", kind: int(100, 20000, "lines"), value: 2000, default: 2000 },
  { key: "learn.ledger", kind: bool, value: true, default: true },
  { key: "instructions", kind: list, value: [], default: [], class: "confirmed" },
  { key: "lsp.enabled", kind: bool, value: false, default: false, project: "restrict" },
  { key: "verify.remind", kind: bool, value: false, default: false },
  { key: "verify.protected", kind: list, value: ["tests/**"], default: [], origin: "project", project: "restrict", origin_shown: ".hae/config.jsonc" },
  { key: "knowledge.enabled", kind: bool, value: true, default: true },
  { key: "knowledge.map_tokens", kind: int(0, 8000, "tokens", "off"), value: 600, default: 600 },
  { key: "knowledge.model.mode", kind: { kind: "choice", values: ["turn_end", "off"] }, value: "turn_end", default: "turn_end" },
  { key: "knowledge.model.model", kind: { kind: "model", nullable: true }, value: null, default: null },
  { key: "knowledge.model.max_tokens_per_turn", kind: int(500, 50000, "tokens"), value: 4000, default: 4000 },
  { key: "knowledge.chats.enabled", kind: bool, value: true, default: true },
  { key: "knowledge.chats.retain_days", kind: { kind: "int", min: 0, max: 3650, unit: "days", zero: "no_limit" }, value: 0, default: 0 },
  { key: "knowledge.exclude", kind: list, value: ["eval/**"], default: [], origin: "project", project: "restrict", mine: [] },
  { key: "web.deny_domains", kind: list, value: [], default: [], applies: "next_start" },
  { key: "team.publish", kind: { kind: "choice", values: ["ask", "auto", "off"] }, value: "ask", default: "ask", class: "confirmed", classOf: (_o, n) => (n === "auto" ? "confirmed" : "direct"), view: () => ({ title: "Publish your sessions by themselves?", means: ["At the end of every session, what you worked on is published to the team's repository without asking you."], weakening: true }) },
  { key: "tui.theme", kind: { kind: "choice", values: ["auto", "dark", "light"] }, value: "auto", default: "auto", applies: "next_start", project: "yes" },
];

/** ST6m: the host's rows of one server (`mcp.<name>.<field>`), as `settings/get` serves an entry of the map `mcp`. */
export function serverRows(name: string, value: { type: string; url?: string; command?: string[]; [k: string]: unknown }, origin = "mcp_list"): HostRowFixture[] {
  const ms = (min: number) => ({ kind: "int" as const, min, max: 3_600_000, unit: "ms" as const });
  const f = (field: string, kind: HostRowFixture["kind"], def: unknown, page = true): HostRowFixture => {
    const mine = value[field];
    return { key: `mcp.${name}.${field}`, pattern: `mcp.*.${field}`, path: ["mcp", name, ...field.split(".")], kind, value: (mine ?? def) as never, default: def as never, ...(mine !== undefined ? { mine: mine as never } : {}), origin: (mine !== undefined ? origin : "default") as never, page };
  };
  const remote = value.type === "remote";
  return [
    { ...f("type", { kind: "choice", values: ["local", "remote"] }, null, false), value: value.type, mine: value.type, origin: origin as never },
    remote ? { ...f("url", { kind: "text", max: 2048 }, null, false), value: value.url ?? "", mine: value.url ?? "", origin: origin as never } : { ...f("command", { kind: "words", max: 64 }, [], false), value: value.command ?? [], mine: value.command ?? [], origin: origin as never },
    { ...f(remote ? "headers" : "environment", { kind: "secret_map", max: 16 }, null, false), unset: (value.unset as string[] | undefined) ?? [] },
    f("required", { kind: "bool" }, false),
    f("include", { kind: "list", max: 256, item_max: 256 }, []),
    f("exclude", { kind: "list", max: 256, item_max: 256 }, []),
    f("prompts", { kind: "bool" }, true),
    f("resources", { kind: "bool" }, true),
    f("startup_timeout_ms", ms(1000), 15000),
    f("tool_timeout_ms", ms(1000), 120000),
    f("max_output_chars", { kind: "int", min: 1000, max: 10_000_000, unit: "chars" }, null),
    { ...f("oauth.client_id", { kind: "text", max: 256 }, null), class: "confirmed" },
  ];
}

export const serverHostRows: HostRowFixture[] = [
  ...serverRows("github", { type: "remote", url: "https://api.githubcopilot.com/…", headers: ["Authorization"], startup_timeout_ms: 30000 }),
  ...serverRows("linear", { type: "remote", url: "https://mcp.linear.app/…", headers: ["X-Team"], unset: ["X-Team"] }),
  ...serverRows("docs", { type: "local", command: ["docs-server", "--stdio"] }, "project"),
  { key: "mcp_catalog.enabled", kind: { kind: "bool" }, value: true, default: true, applies: "now" },
];

/** The pretend host's words for an added server (the real host's are in crates/hae-host/src/settings.rs `view`). */
export const serverEntries: EntryMap = {
  map: "mcp",
  rows: (name, value) => serverRows(name, value as never),
  view: (name, value) => {
    const v = value as { type: string; url?: string; command?: string[] };
    return v.type === "local"
      ? { title: `Add a program as the server ${name}?`, means: ["This adds something every later chat uses."], lines: [{ label: "The program", after: (v.command ?? []).join(" "), mono: true }] }
      : { title: `Add the server ${name}?`, means: ["This adds something every later chat uses."], lines: [{ label: "The address", after: v.url ?? "", mono: true }] };
  },
};

export const hostFixture: SettingsHostFixture = {
  rows: [...hostRows, ...serverHostRows],
  entries: serverEntries,
  notes: ["/work/my-project/.hae/config.jsonc: knowledge.model.max_tokens_per_session from a project config is ignored"],
  recent: [
    { id: 41, at_ms: 1_790_000_000_000, surface: "web", class: "confirmed", weakening: true, changes: [{ key: "team.publish", path: ["team", "publish"], old: null, new: "auto" }], can_undo: false },
    { id: 40, at_ms: 1_789_990_000_000, surface: "cli", class: "direct", weakening: false, changes: [{ key: "mcp.docs.headers", path: ["mcp", "docs", "headers"], old: null, new: { set: true }, hidden: true }], can_undo: false },
  ],
  since: [41],
  signIns: [
    { what: "mcp", id: "github", held: "signed_in" },
    { what: "mcp", id: "linear", held: "none" },
    { what: "forge", id: "github.com", held: "none" },
  ],
};

export const settingsOptions: MockWireOptions = {
  ...capabilities,
  knowledge: true,
  settings: { config: configData, permissions: permissionsData },
  settingsHost: hostFixture,
  mcpServers: [
    { server: "docs", type: "local", project: true, status: { type: "pending" }, tools: [], origin: "project", path: ".hae/config.jsonc", auth: "none" },
    { server: "github", type: "remote", project: false, status: { type: "connected", tool_count: 12 }, tools: ["search_issues", "create_pr"], origin: "mcp_list", path: "~/.config/hae/mcp.json", auth: "signed_in" },
    { server: "linear", type: "remote", project: false, status: { type: "needs_auth", error: "401 unauthorized" }, tools: [], origin: "mcp_list", path: "~/.config/hae/mcp.json", auth: "needs_sign_in" },
  ],
};
