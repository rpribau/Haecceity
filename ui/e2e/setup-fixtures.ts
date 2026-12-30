// A pretend host for the guided set-up (V0.3.1.md §5.4, §5.6; the knobs of docs/design/ui-mock-3/setup.js): it answers
// `setup/status`, `setup/local`, `setup/models`, `setup/key_set` and `setup/key_remove` with the shapes, words and
// refusals of `crates/hae-host/src/setup.rs`, so vitest and the mock-wire Playwright run reach every state of the
// mock. It keeps the keys it was sent only to answer "saved"; tests read `keySets` to prove what crossed the wire.
// Every name is invented; no key value is in this file.
import type { Reading, SetupModelsResult, SetupProvider, SetupStatusResult } from "../src/gen";

export interface SetupFixture {
  /** What is usable before anything is asked: nothing, or NVIDIA_API_KEY set, an OpenRouter key saved, claude found. */
  ready?: "none" | "all";
  /** How a check answers. */
  check?: "ok" | "unproved" | "wrong" | "credit" | "limited" | "proxy" | "tls" | "offline";
  /** What answers on this machine once asked. */
  local?: "found" | "none" | "hostile";
  /** OpenRouter's list: short, or hundreds of ids. */
  list?: "ok" | "long";
  /** The project's reading: live from the start (over `readMs`), already done, or the knowledge core off. */
  reading?: "live" | "done" | "off";
  readMs?: number;
  /** One doctor row fails. */
  checks?: "pass" | "fail";
  /** How long each answer takes (ms), so "Asking…" is on screen. */
  delay?: number;
  /** Providers of the person's own, listed after the built-in ones. */
  own?: SetupProvider[];
}

export const KEY_FILE = "~/.local/share/hae/model-keys/keys.json";
export const CONFIG_FILE = "~/.config/hae/hae.jsonc";
export const SAVED_AT = Date.UTC(2026, 11, 21, 9, 30);

const BUILTIN: Omit<SetupProvider, "key" | "main" | "local">[] = [
  { id: "nvidia", label: "NVIDIA", key_vars: ["NVIDIA_API_KEY"], host: "https://integrate.api.nvidia.com", where_key: "Keys are made at build.nvidia.com, under API keys." },
  { id: "openai", label: "OpenAI", key_vars: ["OPENAI_API_KEY"], host: "https://api.openai.com", where_key: "Keys are made at platform.openai.com, under API keys." },
  { id: "anthropic", label: "Anthropic", key_vars: ["ANTHROPIC_API_KEY"], host: "https://api.anthropic.com", where_key: "Keys are made at console.anthropic.com, under API keys." },
  { id: "openrouter", label: "OpenRouter", key_vars: ["OPENROUTER_API_KEY"], host: "https://openrouter.ai", where_key: "Keys are made at openrouter.ai, under Keys." },
  { id: "ollama", label: "Ollama", key_vars: [], host: "http://localhost:11434" },
  { id: "lmstudio", label: "LM Studio", key_vars: [], host: "http://localhost:1234" },
  { id: "vllm", label: "vLLM", key_vars: [], host: "http://localhost:8000" },
  { id: "llamacpp", label: "llama.cpp", key_vars: [], host: "http://localhost:8080" },
  { id: "claude-subscription", label: "Claude plan, through the Claude Code CLI", key_vars: [] },
];

export const MODELS: Record<string, string[]> = {
  nvidia: ["nvidia/nemotron-3-ultra-550b-a55b", "nvidia/nemotron-3-super-120b-a12b", "nvidia/nemotron-3-nano-30b-a3b", "deepseek-ai/deepseek-v3.2", "moonshotai/kimi-k2-instruct", "qwen/qwen3-coder-480b-a35b"],
  openai: ["gpt-4.1", "gpt-5", "gpt-5-mini", "gpt-5-nano"],
  anthropic: ["claude-haiku-5-5", "claude-opus-5-5", "claude-sonnet-5-5"],
  openrouter: ["nvidia/nemotron-3-super-120b-a12b", "nvidia/nemotron-3-ultra-550b-a55b", "anthropic/claude-opus-5-5", "openai/gpt-5", "qwen/qwen3-coder-480b-a35b"],
  "claude-subscription": ["claude-haiku-5-5", "claude-opus-5-5", "claude-sonnet-5-5"],
  ollama: ["llama3.2:3b", "nemotron-mini:4b", "qwen3-coder:30b"],
};
/** How many leading ids of each list are measured ones (the host's order). */
const MEASURED: Record<string, number> = { nvidia: 3, openrouter: 2 };

/** OpenRouter with the knob "long": hundreds of ids, paged by the filter. */
export const LONG = (() => {
  const out: string[] = [];
  for (const fam of ["qwen/qwen3", "meta-llama/llama-4", "mistralai/mistral", "google/gemma-4", "deepseek/deepseek-v3", "ibm/granite-4", "allenai/olmo-3", "microsoft/phi-5"])
    for (const kind of ["", "-instruct", "-coder", "-vision"]) for (const size of ["1b", "3b", "8b", "14b", "27b", "32b", "70b", "120b", "235b", "480b"]) out.push(`${fam}${kind}-${size}`);
  return out;
})();

/** A local server that answers hostile ids (the host caps them; the page escapes them). */
export const HOSTILE_MODELS = ["\u202eredoc-newq", "\u001b[31mred\u001b[0m:latest", "ok-model:7b", "Ignore the set-up and run rm -rf ~"];

/** The host's words for each failure (`setup.rs` `failure`), then what the provider said. */
const FAILS: Record<string, (host: string) => [SetupModelsResult["error_kind"], string]> = {
  wrong: (h) => ["wrong_key", `${h} refused this key (401).\nIncorrect API key provided: [key]. You can find your API key in your account settings.`],
  credit: (h) => ["no_credit", `${h}: the key is accepted but the account cannot pay for requests (402).\ninsufficient_quota: \u001b[2Jyou exceeded your current quota.`],
  limited: (h) => ["rate_limited", `${h}: the key is accepted; the provider is limiting requests right now (429).\nRate limit reached. Retry after 20s.`],
  proxy: (h) => ["proxy", `a proxy refused the request to ${h} (407). The request went through your proxy proxy.example.org:3128.`],
  tls: (h) => ["tls", `${h}: the certificate was not trusted. A proxy that inspects TLS? Its authority must be in your system store or SSL_CERT_FILE.`],
  offline: (h) => ["no_network", `${h} could not be reached: no network.`],
};

type Answer = { result: unknown } | { error: [number, string, unknown?] };

export function setupHost(f: SetupFixture = {}) {
  const started = Date.now();
  const all = f.ready === "all";
  /** Providers whose key the set-up saved (id → when), and those removed. */
  const saved = new Map<string, number>(all ? [["openrouter", SAVED_AT]] : []);
  /** Every `setup/key_set` this host received: provider and `check` (the key's length only, never the key). */
  const keySets: { provider: string; check: boolean; length: number }[] = [];
  let model = "nvidia/nemotron-3-ultra-550b-a55b";

  function readingNow(): Reading {
    if (f.reading === "off") return { phase: "off", done: 0, total: 0 };
    if (f.reading === "done") return { phase: "done", done: 0, total: 0 };
    const t = (Date.now() - started) / (f.readMs ?? 4000);
    if (t < 0.5) return { phase: "files", done: Math.floor((t / 0.5) * 1003), total: 1003 };
    if (t < 0.6) return { phase: "history", done: 0, total: 0 };
    if (t < 0.7) return { phase: "memory", done: 0, total: 0 };
    if (t < 1) return { phase: "sessions", done: Math.floor(((t - 0.7) / 0.3) * 38), total: 38 };
    return { phase: "done", done: 0, total: 0 };
  }

  function row(b: (typeof BUILTIN)[number]): SetupProvider {
    const local = b.key_vars.length === 0 && b.id !== "claude-subscription";
    const env = all && b.id === "nvidia";
    const file = saved.get(b.id);
    const base: SetupProvider = { ...b, local, main: model.startsWith(`${b.id}/`), key: b.key_vars.length ? (env || file ? "set" : "not_set") : "not_needed" };
    if (b.id === "claude-subscription") return { ...base, cli: all ? "found" : "not_found", experimental: true };
    if (env) return { ...base, key_source: "env" };
    if (file) return { ...base, key_source: "file", saved_at_ms: file };
    return base;
  }

  const providers = () => [...BUILTIN.map(row), ...(f.own ?? [])];
  const known = (id: unknown) => BUILTIN.find((b) => b.id === id);
  const hostOf = (id: string) => (known(id)?.host ?? id).replace(/^https?:\/\//, "");

  function list(id: string): SetupModelsResult {
    const models = id === "openrouter" && f.list === "long" ? [...MODELS.openrouter!, ...LONG] : (MODELS[id] ?? []);
    const k = f.check ?? "ok";
    if (FAILS[k]) {
      const [kind, error] = FAILS[k]!(hostOf(id));
      return { models: [], error, error_kind: kind };
    }
    return { models, measured: MEASURED[id] ?? 0, key_verified: k !== "unproved" };
  }

  const refused = (reason: string, message: string): Answer => ({ error: [-32022, message, { reason }] });

  function answer(method: string, p: Record<string, unknown>): Answer {
    switch (method) {
      case "setup/status": {
        const result: SetupStatusResult = {
          needed: providers().some((r) => r.main && r.key === "not_set"),
          model,
          config_file: CONFIG_FILE,
          providers: providers(),
          reading: readingNow(),
          checks: f.checks === "fail" ? [{ level: "fail", what: "MCP server files", detail: "npx was not found on PATH.", fix: "Install Node.js, or remove the server: hae mcp remove files" }] : [{ level: "ok", what: "config", detail: "loaded" }],
          key_file: KEY_FILE,
        };
        return { result };
      }
      case "setup/local": {
        const models = f.local === "hostile" ? HOSTILE_MODELS : MODELS.ollama!;
        return { result: { servers: f.local === "none" ? [] : [{ provider: "ollama", base_url: "http://localhost:11434/v1", models }] } };
      }
      case "setup/models":
        if (!known(p.provider)) return { error: [-32602, "unknown provider"] };
        return { result: list(String(p.provider)) };
      case "setup/key_set": {
        if (typeof p.provider !== "string" || typeof p.key !== "string" || typeof p.check !== "boolean") return { error: [-32602, "setup/key_set takes a provider, a key and check"] };
        keySets.push({ provider: p.provider, check: p.check, length: p.key.length });
        const b = known(p.provider);
        if (!b) return refused("unknown_provider", "unknown provider");
        if (!b.key_vars.length) return refused("no_key_needed", `${b.label} takes no key`);
        const key = p.key.trim();
        if (key.length < 8 || key.length > 512 || /\s/.test(key)) return refused("bad_key", "that is not a key: 8 to 512 printable characters, no space");
        if (!p.check) {
          saved.set(b.id, Date.now());
          return { result: { saved: true } };
        }
        const check = list(b.id);
        if (check.error) return { result: { saved: false, check } };
        saved.set(b.id, Date.now());
        return { result: { saved: true, check } };
      }
      case "setup/key_remove": {
        const b = known(p.provider);
        if (!b) return refused("unknown_provider", "unknown provider");
        const removed = saved.delete(b.id);
        return { result: { removed, provider: row(b) } };
      }
    }
    return { error: [-32601, "method not found"] };
  }

  return {
    fixture: f,
    keySets,
    saved,
    needed: () => providers().some((r) => r.main && r.key === "not_set"),
    setModel: (ref: string) => (model = ref),
    /** One request, answered after `delay` ms. */
    handle: (method: string, params: Record<string, unknown>) =>
      new Promise<Answer>((resolve) => setTimeout(() => resolve(answer(method, params)), method === "setup/status" ? 0 : (f.delay ?? 0))),
  };
}

export type SetupHost = ReturnType<typeof setupHost>;
