// A setting's value in words (SETTINGS-UI.md §9.0 "The default shown"): "On", "30 s", "Manual", "No limit", the
// model's name; never JSON, never a secret (the host sends `{set: true}` for one). The words of a choice and of an
// empty value come from the row's label (rows/<section>.ts); the unit and the zero from the host's kind.
import type { JsonValue, ModelChoice, SettingKind, SettingRow, SettingUnit } from "../../gen";
import { nameOf } from "../../state/models";
import { visible } from "../../text/visible";
import type { RowDef } from "./sections";

const n = (v: number) => v.toLocaleString("en-US");

const UNITS: Record<SettingUnit, [string, string]> = {
  none: ["", ""],
  ms: ["s", "s"],
  seconds: ["s", "s"],
  minutes: ["min", "min"],
  days: ["day", "days"],
  bytes: ["KB", "KB"],
  kib: ["KB", "KB"],
  mib: ["MB", "MB"],
  gb: ["GB", "GB"],
  tokens: ["token", "tokens"],
  chars: ["character", "characters"],
  lines: ["line", "lines"],
  files: ["file", "files"],
  nodes: ["node", "nodes"],
  pages: ["page", "pages"],
  requests: ["a minute", "a minute"],
};

/** What the control shows and takes for a stored number: ms as seconds, bytes as KB (the stored value is untouched). */
export const SCALE: Partial<Record<SettingUnit, number>> = { ms: 1000, bytes: 1024 };

export function unitWord(unit: SettingUnit, v: number): string {
  const [one, many] = UNITS[unit];
  return v === 1 ? one : many;
}

/** A number of a kind in words: "30 s", "2,000 lines", "No limit". */
export function numberWords(kind: Extract<SettingKind, { kind: "int" }>, v: number): string {
  if (v === 0 && kind.zero) return kind.zero === "no_limit" ? "No limit" : "Off";
  const scale = SCALE[kind.unit] ?? 1;
  const shown = v / scale;
  if (kind.unit === "bytes" && v >= 1048576 && v % 1048576 === 0) return `${n(v / 1048576)} MB`;
  const unit = unitWord(kind.unit, shown);
  return unit ? `${n(shown)} ${unit}` : n(shown);
}

const SURFACE_NONE: Partial<Record<SettingKind["kind"], string>> = { model: "The chat's model", agent: "Build", models: "None", list: "None" };

/** The row's value in words. `def` is the page's label for it (the words of a choice, of an empty value). */
export function valueWords(row: Pick<SettingRow, "kind">, v: JsonValue | undefined, def?: Pick<RowDef, "choices" | "none" | "zero">, models: ModelChoice[] = []): string {
  if (v === null || v === undefined || v === "") return def?.none ?? SURFACE_NONE[row.kind.kind] ?? "None";
  if (v === 0 && def?.zero && row.kind.kind === "int" && row.kind.zero) return def.zero;
  if (typeof v === "boolean") return v ? "On" : "Off";
  if (typeof v === "number") return row.kind.kind === "int" ? numberWords(row.kind, v) : n(v);
  if (typeof v === "string") {
    const c = def?.choices?.[v];
    if (c) return typeof c === "string" ? c : c[0];
    if (row.kind.kind === "model") return visible(nameOf(models, v));
    if (v === "on" || v === "off") return v === "on" ? "On" : "Off";
    return visible(v);
  }
  if (Array.isArray(v)) {
    if (!v.length) return def?.none ?? "None";
    return v.map((x) => (typeof x === "string" ? visible(row.kind.kind === "models" ? nameOf(models, x) : x) : "…")).join(", ");
  }
  const o = v as Record<string, JsonValue>;
  if (typeof o.set === "boolean" && Object.keys(o).length <= 2) return o.set ? "Set" : "Not set";
  const names = Object.keys(o);
  return names.length ? visible(names.join(", ")) : (def?.none ?? "None");
}
