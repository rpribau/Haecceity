// The rows of package SET-P2 (map-SETTINGS §4) as the real host serves them: its kinds, classes, directions and
// sentences (crates/hae-config/src/settings.rs), over the shared fixture.
import type { JsonValue } from "../src/gen";
import { hostFixture, permissionsData, settingsOptions } from "./settings-fixtures";
import type { HostRowFixture, SettingsHostFixture } from "./settings-host";
import type { MockWireOptions } from "./mock-wire";

const bool = { kind: "bool" } as const;
const list = { kind: "list", max: 64, item_max: 256 } as const;
const int = (min: number, max: number, unit: "ms" | "seconds" | "minutes" | "days" | "mib" | "tokens" | "pages" | "none") => ({ kind: "int", min, max, unit }) as const;
const isEmpty = (v: JsonValue) => v === null || (Array.isArray(v) && v.length === 0);

/** A row the host asks before it changes, in the direction `tightens` does not name. */
function asks(key: string, kind: HostRowFixture["kind"], value: JsonValue, why: string, tightens: (old: JsonValue, next: JsonValue) => boolean): HostRowFixture {
  return { key, kind, value, default: value, class: "confirmed", why, classOf: (o, n) => (tightens(o, n) ? "direct" : "confirmed"), view: () => ({ title: "Change this setting?", means: [why] }) };
}
const saved = (key: string, kind: HostRowFixture["kind"], value: JsonValue): HostRowFixture => ({ key, kind, value, default: value });
const never = (key: string, kind: HostRowFixture["kind"], value: JsonValue, why: string): HostRowFixture => ({ key, kind, value, default: value, class: "never", why });
/** A never row the host takes in the one direction that tightens. */
const tightenOnly = (key: string, kind: HostRowFixture["kind"], value: JsonValue, fallback: JsonValue, why: string, tightens: (old: JsonValue, next: JsonValue) => boolean): HostRowFixture => ({
  key,
  kind,
  value,
  default: fallback,
  mine: value,
  class: "never",
  applies: "next_start",
  why,
  classOf: (o, n) => (tightens(o, n) ? "direct" : "never"),
});

const RULES_WHY = "This changes what Haecceity asks you before a tool runs, in every later chat.";
const words = (v: JsonValue) => JSON.stringify(v ?? {});
/** Coarse, for the pretend host: it asks whenever an "allow" appears that was not there. */
const rulesAsk = (o: JsonValue, n: JsonValue) => (words(n).match(/"allow"/g)?.length ?? 0) <= (words(o).match(/"allow"/g)?.length ?? 0);

export const yourRules: JsonValue = { bash: { "cargo test *": "allow", "git push *": "deny" }, edit: "ask" };

export const p2Rows: HostRowFixture[] = [
  { ...asks("permission", { kind: "rules" }, {}, RULES_WHY, rulesAsk), value: yourRules, mine: yourRules, origin: "user", project: "restrict" },
  { ...asks("agent.build.permission", { kind: "rules" }, {}, "This changes what Haecceity asks you before a tool runs, for this agent.", rulesAsk), pattern: "agent.*.permission", project: "restrict" },
  { ...never("agent.filed.permission", { kind: "rules" }, {}, "Made as a file in your agents folder. This page shows it and does not change it."), pattern: "agent.*.permission", value: { bash: "deny" } },
  asks("extensions.project", bool, true, "Every project's own agents, commands, hooks and plugins are read again; each still waits in Review.", (_o, n) => n === false),
  asks("verify.command", { kind: "text", max: 1000 }, null, "This command runs after the agent's turns, with no question.", (_o, n) => n === null),
  asks("verify.report", bool, true, "Haecceity stops saying what was proved after each turn.", (_o, n) => n !== false),
  asks("verify.trace", bool, true, "Haecceity stops keeping a record of each chat's work.", (_o, n) => n !== false),
  asks("verify.strict", bool, false, "A run without a person no longer fails when nothing was checked.", (_o, n) => n === true),
  asks("verify.protected", list, [], "A turn may then change these files.", (o, n) => ((o ?? []) as string[]).every((x) => ((n ?? []) as string[]).includes(x))),
  saved("verify.deliverables", list, []),
  asks("verify.ignore", list, [], "Changes to these files no longer count when a turn is checked.", (o, n) => isEmpty(n) || ((n as string[]).every((x) => ((o ?? []) as string[]).includes(x)))),
  saved("verify.timeout_ms", int(10_000, 3_600_000, "ms"), 300_000),
  tightenOnly("isolation.children", { kind: "choice", values: ["on", "off"] }, "off", "on", "The isolation can be turned off only in your settings file, by hand.", (_o, n) => n === "on"),
  tightenOnly("isolation.outside", list, ["mcp:github", "hook:fmt"], [], "Something is started outside the isolation only in your settings file, by hand.", (o, n) => ((n ?? []) as string[]).every((x) => (o as string[]).includes(x))),
  saved("web.fetch.timeout_s", int(5, 120, "seconds"), 30),
  saved("web.cache.max_mb", int(50, 5000, "mib"), 500),
  saved("web.index.max_gb", { kind: "float", min: 0.1, max: 50 }, 2),
  asks("web.crawl.background", bool, false, "Haecceity then reads pages in the background, with no chat open.", (_o, n) => n !== true),
  saved("web.crawl.pages_per_day", int(1, 50_000, "pages"), 2000),
  saved("web.crawl.pages_per_host_per_day", int(1, 5000, "pages"), 200),
  asks("web.server.url", { kind: "text", max: 2048 }, null, "Every web search you make is then sent to this address, without your search server's key variable.", (_o, n) => n === null),
  never("web.server.key_env", { kind: "text", max: 128 }, null, "A search server's key is a variable of this computer, named in your settings file by hand."),
  asks("web.log", bool, true, "Haecceity stops keeping a list of the web requests it makes.", (_o, n) => n !== false),
  saved("web.lang", { kind: "text", max: 16 }, null),
  never("team.repository", { kind: "text", max: 2048 }, null, "Your team is started and joined in the Team place."),
  saved("team.sync_minutes", int(1, 1440, "minutes"), 10),
  saved("team.idle_minutes", int(1, 1440, "minutes"), 30),
  saved("team.directives_tokens", int(0, 4000, "tokens"), 400),
  asks("team.directives_unattended", bool, false, "The team's directions then steer runs without a person too.", (_o, n) => n !== true),
  saved("team.stalled_days", int(1, 365, "days"), 7),
  saved("team.detail_days", int(1, 3650, "days"), 90),
  saved("team.max_clone_mib", int(16, 10_240, "mib"), 512),
  saved("team.max_packets_per_day", int(1, 10_000, "none"), 100),
  never("team.board_write", bool, false, "This version of Haecceity does not mirror the board to a forge."),
  { key: "forge.git.home.lan.kind", pattern: "forge.*.kind", path: ["forge", "git.home.lan", "kind"], kind: { kind: "choice", values: ["gitea", "github"] }, value: "gitea", default: null, mine: "gitea" },
  { ...never("forge.git.home.lan.token_env", { kind: "text", max: 128 }, "GITEA_TOKEN", "A forge's token variable is named in your settings file, by hand."), pattern: "forge.*.token_env", path: ["forge", "git.home.lan", "token_env"], default: null },
  { ...never("forge.git.home.lan.tenant", { kind: "text", max: 128 }, "acme", "This version of Haecceity does not use a tenant."), pattern: "forge.*.tenant", path: ["forge", "git.home.lan", "tenant"], default: null },
];

const mine = new Set(p2Rows.map((r) => r.key));
export const p2Host: SettingsHostFixture = {
  ...hostFixture,
  rows: [...hostFixture.rows.filter((r) => !mine.has(r.key)), ...p2Rows],
  maps: [{ key: "agent", path: ["agent"], ids: ["build", "filed"], fields: [{ name: "permission", kind: { kind: "rules" }, class: "confirmed", required: false }], id: "name", add: "confirmed", page: true }],
};

export const p2Options: MockWireOptions = {
  ...settingsOptions,
  settings: { config: settingsOptions.settings!.config, permissions: permissionsData },
  settingsHost: p2Host,
};
