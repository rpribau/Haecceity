// ST6r's rows on the pretend host (e2e/settings-host.ts): Web (the switch, remembered pages, the two site lists, the
// three budgets, the sources as a map), the rest of Knowledge and chats, and the Terminal's look. The shared fixture
// (settings-fixtures.ts) stays as ST5 left it; these rows are added on top.
import type { MockWireOptions } from "./mock-wire";
import { hostFixture, settingsOptions } from "./settings-fixtures";
import type { HostRowFixture } from "./settings-host";

const bool = { kind: "bool" } as const;
const list = { kind: "list", max: 64, item_max: 256 } as const;
const next = { applies: "next_start" } as const;

export const st6rRows: HostRowFixture[] = [
  { key: "web.enabled", kind: bool, value: true, default: true, ...next, project: "restrict", classOf: (_o, n) => (n === true ? "confirmed" : "direct"), view: () => ({ title: "Let the agent search the web again?", means: ["The agent can then search the web and read pages again."] }) },
  { key: "web.index.record", kind: bool, value: true, default: true, ...next },
  { key: "web.allow_domains", kind: list, value: [], default: [], ...next },
  { key: "web.limits.searches_per_turn", kind: { kind: "int", min: 1, max: 50, unit: "none" }, value: 8, default: 8, ...next },
  { key: "web.limits.searches_per_session", kind: { kind: "int", min: 1, max: 2000, unit: "none" }, value: 200, default: 200, ...next },
  { key: "web.limits.fetches_per_turn", kind: { kind: "int", min: 1, max: 200, unit: "pages" }, value: 30, default: 30, ...next },
  { key: "knowledge.hint", kind: bool, value: true, default: true },
  { key: "knowledge.git", kind: bool, value: true, default: true },
  { key: "knowledge.chats.retrieve", kind: bool, value: true, default: true },
  { key: "knowledge.chats.turn_chars", kind: { kind: "int", min: 300, max: 4000, unit: "chars" }, value: 1200, default: 1200 },
  { key: "tui.ascii", kind: bool, value: null, default: null, ...next, project: "yes" },
  { key: "tui.motion", kind: { kind: "choice", values: ["full", "reduced"] }, value: "full", default: "full", ...next, project: "yes" },
  { key: "tui.screen_reader", kind: bool, value: false, default: false, ...next, project: "yes" },
  { key: "tui.show_thinking", kind: bool, value: false, default: false, ...next, project: "yes" },
  { key: "tui.mouse", kind: bool, value: true, default: true, ...next, project: "yes" },
  { key: "tui.keybinds", kind: { kind: "map", max: 128 }, value: {}, default: {}, ...next, page: false, why: "Not in this page yet." },
];

export const st6rOptions: MockWireOptions = {
  ...settingsOptions,
  web: true,
  settingsHost: {
    ...hostFixture,
    rows: [...hostFixture.rows, ...st6rRows],
    maps: [{ path: ["web", "sources"], key: "web.sources", ids: [], fields: [{ name: "enabled", kind: bool, class: "direct", required: false }], id: "name", add: "direct", page: true }],
  },
};
