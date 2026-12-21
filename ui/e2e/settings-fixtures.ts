// What the mock wire answers for Settings (UI-DESIGN-2 §5.3): `/config` and `/permissions` data in the JSON contract
// of docs/design/notes/S1.md, and `/mcp` rows with their origin and sign-in state. A planted secret
// (`PLANTED_SECRET`) appears nowhere here on purpose: the server never sends one, and the page must not invent one.
import { capabilities } from "./ask-fixtures";
import type { MockWireOptions } from "./mock-wire";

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

export const settingsOptions: MockWireOptions = {
  ...capabilities,
  knowledge: true,
  settings: { config: configData, permissions: permissionsData },
  mcpServers: [
    { server: "docs", type: "local", project: true, status: { type: "pending" }, tools: [], origin: "project", path: ".hae/config.jsonc", auth: "none" },
    { server: "github", type: "remote", project: false, status: { type: "connected", tool_count: 12 }, tools: ["search_issues", "create_pr"], origin: "mcp_list", path: "~/.config/hae/mcp.json", auth: "signed_in" },
    { server: "linear", type: "remote", project: false, status: { type: "needs_auth", error: "401 unauthorized" }, tools: [], origin: "mcp_list", path: "~/.config/hae/mcp.json", auth: "needs_sign_in" },
  ],
};
