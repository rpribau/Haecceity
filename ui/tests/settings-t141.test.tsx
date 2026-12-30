// T141 (the risks test-SETP0 named): a text, number or choice control of a row a project sets starts from the person's
// own value, else the built-in one, never the project's, so saving an edit cannot copy the project's into their file.
import { describe, expect, it } from "vitest";
import type { JsonValue, SettingKind, SettingRow } from "../src/gen";
import { Control } from "../src/pages/settings/controls";
import { mount } from "./render-helpers";

const env = { models: [], agents: [{ name: "build" }, { name: "theirs" }] as never[] };
const def = { id: "x", label: "X", meaning: "" };
const draw = (kind: SettingKind, value: JsonValue, over: Partial<SettingRow>, pattern = "x") =>
  mount(
    <Control
      row={{ key: pattern, pattern, path: [pattern], kind, value, default: null, origin: "project", class: "direct", applies: "next_chat", h: "absent", project: "yes", page: true, ...over } as SettingRow}
      def={def}
      env={env}
      blocked={null}
      onChange={() => {}}
      onRefuse={() => {}}
    />,
  );
const field = (root: HTMLElement) => root.querySelector<HTMLInputElement>("input, textarea, select")!.value;
const on = (root: HTMLElement) => root.querySelector("[aria-checked=true]")?.textContent ?? "";

const text = { kind: "text", max: 100 } as const;
const long = { kind: "long_text", max: 100 } as const;
const int = { kind: "int", min: 1, max: 100, unit: "none", zero: null } as unknown as SettingKind;
const choice = { kind: "choice", values: ["low", "high"] } as const;

describe.each([
  ["text", text, "theirs", "mine", "built", field],
  ["long text", long, "theirs", "mine", "built", field],
  ["path", { kind: "path" } as const, "/theirs", "/mine", "/built", field],
  ["number", int, 9, 3, 5, field],
  ["model", { kind: "model", nullable: true } as const, "p/theirs", "p/mine", "p/built", field],
  ["agent", { kind: "agent" } as const, "theirs", "mine", "build", field],
  ["choice", choice, "high", "low", "low", on],
  ["yes or no", { kind: "bool" } as const, true, false, false, (r: HTMLElement) => r.querySelector("[role=switch]")!.getAttribute("aria-checked")!],
] as const)("%s", (_name, kind, theirs, mine, built, read) => {
  const shown = async (over: Partial<SettingRow>) => read(await draw(kind as SettingKind, theirs, { default: built, ...over }));
  const own = async (v: JsonValue) => read(await draw(kind as SettingKind, v, { origin: "user" }));

  it("starts from your value, else the built-in one, where a project sets it", async () => {
    expect(await shown({ mine })).toBe(await own(mine));
    expect(await shown({})).toBe(await own(built));
    expect(await shown({})).not.toBe(await own(theirs));
  });
});
