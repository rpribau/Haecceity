// Package P1 of map-SETTINGS over settings-fixtures.ts: the rows of the default provider (`provider.*`, served whether
// a key is held or not) and the fields of the maps `models` and `providers`, from which the page makes the row of a
// field no file holds yet. Kinds and classes as the table of crates/hae-config/src/settings.rs.
import type { SettingKind, SettingMap } from "../src/gen";
import { hostFixture } from "./settings-fixtures";
import type { HostRowFixture, SettingsHostFixture } from "./settings-host";

type Cls = "direct" | "confirmed" | "never";
const int = (min: number, max: number, unit: "tokens" | "ms" | "requests" | "none", zero?: "no_limit"): SettingKind => ({ kind: "int", min, max, unit, ...(zero ? { zero } : {}) });
const float = (max: number): SettingKind => ({ kind: "float", min: 0, max });
const bool: SettingKind = { kind: "bool" };
const dialects: SettingKind = { kind: "choice", values: ["openai_chat", "anthropic_messages", "claude_code"] };
const url: SettingKind = { kind: "text", max: 2048 };

const MODEL: [string, SettingKind, Cls?][] = [
  ["context_window", int(1024, 10_000_000, "tokens")],
  ["max_output_tokens", int(1, 1_000_000, "tokens")],
  ["temperature", float(2)],
  ["top_p", float(1)],
  ["top_k", int(0, 1000, "none")],
  ["enable_thinking", bool],
  ["reasoning_budget", int(0, 1_000_000, "tokens")],
  ["parallel_tool_calls", bool],
  ["preserve_reasoning_in_history", bool],
  ["options", { kind: "map", max: 32 }, "confirmed"],
  ["prompt_addendum", { kind: "long_text", max: 4000 }, "confirmed"],
  ["reasoning", { kind: "choice", values: ["none", "nemotron", "toggle", "effort", "openrouter", "anthropic"] }],
  ["think_tags", bool],
  ["images", bool],
];
const NEVER_KEY = "A key is saved in Haecceity's own key file, never written in the settings file.";
const NEVER_HEADERS = "This version shows a provider's headers and does not change them.";
const PROVIDER: [string, SettingKind, Cls?][] = [
  ["dialect", dialects, "confirmed"],
  ["base_url", url, "confirmed"],
  ["api_key", { kind: "text", max: 512 }, "never"],
  ["api_key_env", { kind: "list", max: 64, item_max: 256 }, "never"],
  ["headers", { kind: "secret_map", max: 16 }, "never"],
  ["connect_timeout_ms", int(1000, 120_000, "ms")],
  ["first_byte_timeout_ms", int(5000, 1_800_000, "ms")],
  ["stream_idle_timeout_ms", int(5000, 1_800_000, "ms")],
  ["requests_per_minute", int(0, 600, "requests", "no_limit")],
  ["settings", { kind: "map", max: 32 }, "confirmed"],
];

const map = (key: string, fields: [string, SettingKind, Cls?][]): SettingMap => ({
  key,
  path: [key],
  ids: [],
  fields: fields.map(([name, kind, cls]) => ({ name, kind, class: cls ?? "direct", required: false })),
  id: key === "models" ? "model" : "name",
  add: "direct",
  page: key === "models",
});

const row = (key: string, kind: SettingKind, value: unknown, extra: Partial<HostRowFixture> = {}): HostRowFixture => ({ key, kind, value: value as never, default: value as never, applies: "next_start", ...extra });

/** The default provider's rows as the host serves them when nothing holds its key (`held`: when something does). */
export function providerRowsFixture(held?: string): HostRowFixture[] {
  const guarded: Partial<HostRowFixture> = held ? { class: "never", why: held } : { class: "confirmed" };
  return [
    row("provider.dialect", dialects, "openai_chat", guarded),
    row("provider.base_url", url, "https://integrate.api.nvidia.com", guarded),
    row("provider.api_key", { kind: "text", max: 512 }, null, { class: "never", why: NEVER_KEY }),
    row("provider.api_key_env", { kind: "list", max: 64, item_max: 256 }, ["NVIDIA_API_KEY"], { class: "never" }),
    row("provider.env_file", { kind: "path" }, null, { class: "never" }),
    row("provider.headers", { kind: "secret_map", max: 16 }, [], { class: "never", why: NEVER_HEADERS }),
    row("provider.settings", { kind: "map", max: 32 }, {}, { class: "confirmed" }),
  ];
}

const own = new Set(["provider.connect_timeout_ms", "provider.first_byte_timeout_ms", "provider.requests_per_minute"]);

export function p1Fixture({ held, extra = [] }: { held?: string; extra?: HostRowFixture[] } = {}): SettingsHostFixture {
  return {
    ...hostFixture,
    rows: [...hostFixture.rows.map((r) => (own.has(r.key) ? { ...r, applies: "next_start" as const } : r)), ...providerRowsFixture(held), ...extra],
    maps: [map("models", MODEL), map("providers", PROVIDER)],
    entries: [
      hostFixture.entries!,
      // Only the removal of a model's whole entry comes here (a field is added by its own path).
      { map: "models", rows: () => [], view: () => ({ title: "", means: [], lines: [] }) },
    ].flat(),
  };
}
