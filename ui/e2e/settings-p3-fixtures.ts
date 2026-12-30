// The pretend host's rows for the settings of agents, commands, helpers and instruction files (map-SETTINGS §4 P3):
// over `settings-fixtures.ts`, with the fields, classes and directions of crates/hae-config/src/settings.rs. The
// words of a confirmation are the pretend host's own.
import { hostFixture, settingsOptions } from "./settings-fixtures";
import type { MockWireOptions } from "./mock-wire";
import type { HostRowFixture } from "./settings-host";
import type { JsonValue, SettingClass, SettingKind, SettingMap } from "../src/gen";

type Field = [name: string, kind: SettingKind, cls: SettingClass, def: JsonValue];
const bool: SettingKind = { kind: "bool" };
const text = (max: number): SettingKind => ({ kind: "text", max });
const long: SettingKind = { kind: "long_text", max: 20_000 };
const model: SettingKind = { kind: "model", nullable: true };
const float = (max: number): SettingKind => ({ kind: "float", min: 0, max });

export const AGENT_FIELDS: Field[] = [
  ["description", text(500), "confirmed", null],
  ["mode", { kind: "choice", values: ["primary", "subagent", "all"] }, "confirmed", "all"],
  ["model", model, "confirmed", null],
  ["prompt", long, "confirmed", null],
  ["temperature", float(2), "direct", null],
  ["top_p", float(1), "direct", null],
  ["steps", { kind: "int", min: 1, max: 1000, unit: "none" }, "confirmed", null],
  ["enable_thinking", bool, "direct", null],
  ["parallel_tool_calls", bool, "direct", null],
  ["hidden", bool, "direct", false],
  ["disable", bool, "direct", false],
  ["instructions", bool, "direct", null],
];
export const COMMAND_FIELDS: Field[] = [
  ["template", long, "confirmed", ""],
  ["description", text(500), "direct", null],
  ["agent", { kind: "agent" }, "confirmed", null],
  ["model", model, "confirmed", null],
];

/** The rows of one entry: `values` are what the person's file (or, with `origin`, another layer) holds. */
export function entryRows(map: "agent" | "command", name: string, values: Record<string, JsonValue> = {}, over: Partial<HostRowFixture> = {}): HostRowFixture[] {
  return (map === "agent" ? AGENT_FIELDS : COMMAND_FIELDS).map(([field, kind, cls, def]) => {
    const set = field in values;
    const theirs = set && over.origin !== undefined;
    return {
      key: `${map}.${name}.${field}`,
      pattern: `${map}.*.${field}`,
      path: [map, name, field],
      kind,
      class: cls,
      value: set ? values[field]! : def,
      default: def,
      ...(set && !theirs ? { mine: values[field]! } : {}),
      ...over,
      origin: set ? (over.origin ?? "user") : "default",
    };
  });
}

const fields = (list: Field[]) => list.map(([name, kind, cls]) => ({ name, kind, class: cls, required: name === "template" }));
const map = (key: "agent" | "command", ids: string[], list: Field[]): SettingMap => ({ key, path: [key], ids, fields: fields(list), id: "name", add: "confirmed", page: true });

const int = (min: number, max: number, unit: "tokens" | "seconds" | "bytes" | "none", zero?: "no_limit"): SettingKind => ({ kind: "int", min, max, unit, ...(zero ? { zero } : {}) });
const helper = (name: string, kind: SettingKind, value: JsonValue): HostRowFixture => ({ key: `subagents.${name}`, kind, value, default: value, class: "confirmed" });

export const helperRows: HostRowFixture[] = [
  helper("explore", { kind: "choice", values: ["auto", "on", "off"] }, "auto"),
  helper("parallel", int(1, 8, "none"), 3),
  helper("parallel_by_provider", { kind: "map", max: 16 }, { nvidia: 1 }),
  helper("batch", bool, false),
  helper("per_turn", int(1, 32, "none"), 8),
  helper("tokens_per_turn", int(0, 10_000_000, "tokens", "no_limit"), 200_000),
  helper("seconds", int(0, 86_400, "seconds", "no_limit"), 600),
  helper("result_bytes", int(1024, 51_200, "bytes"), 8192),
];

export const FILE_WHY = "Made as a file in your agents folder. This page shows it and does not change it.";
export const SNIPPET_WHY = "A saved prompt snippet. This page shows it and does not change it.";

export const p3Rows: HostRowFixture[] = [
  ...hostFixture.rows,
  ...entryRows("agent", "reviewer", { description: "Reviews one file for mistakes." }),
  ...entryRows("agent", "filed", { description: "From a file." }, { class: "never", why: FILE_WHY }),
  ...entryRows("agent", "theirs", { description: "The project's own." }, { origin: "project" }),
  ...entryRows("command", "ship", { template: "Ship $ARGUMENTS", description: "Ship it" }),
  ...entryRows("command", "deploy", { template: "Run !`make deploy`" }, { origin: "project" }),
  ...entryRows("command", "note", { template: "A snippet" }, { class: "never", why: SNIPPET_WHY }),
  ...helperRows,
];

export const p3Options: MockWireOptions = {
  ...settingsOptions,
  settingsHost: {
    ...hostFixture,
    rows: p3Rows,
    since: [],
    maps: [map("agent", ["reviewer", "filed", "theirs"], AGENT_FIELDS), map("command", ["ship", "deploy", "note"], COMMAND_FIELDS)],
    entries: [
      { map: "agent", rows: (name, value) => entryRows("agent", name, value as Record<string, JsonValue>), view: (name) => ({ title: `Add the agent ${name}?`, means: ["This adds something every later chat uses."], lines: [] }) },
      { map: "command", rows: (name, value) => entryRows("command", name, value as Record<string, JsonValue>), view: (name) => ({ title: `Add the command /${name}?`, means: ["This adds something every later chat uses."], lines: [] }) },
    ],
  },
};
