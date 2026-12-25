// Thinking for new chats (SETTINGS-UI.md §9.1, the mock's words: "Automatic" for none set): one level is two keys of
// the person's own file, `models.<the model>.enable_thinking` and `.reasoning_budget`, written in one change set, as
// `/effort`'s levels (crates/hae-core/src/commands/effort.rs). The levels offered are the model's own (`levels` of
// state/app.ts, the composer's picker): off and high for every model that thinks, the others where its row lists them.
import type { JsonValue, ModelChoice, SettingRow } from "../../../gen";
import { levels, levelWord } from "../../../state/app";

export type Level = "auto" | "off" | "low" | "medium" | "high" | "xhigh" | "max";

export const LEVEL_WORDS: Record<Level, string> = { auto: "Automatic", off: "Off", low: "Low", medium: "Medium", high: "High", xhigh: "Extra high", max: "Max" };

/** What each level writes: `undefined` removes the key (Automatic removes both: the model's own). */
const WRITES: Record<Level, [enable: boolean | undefined, budget: number | undefined]> = {
  auto: [undefined, undefined],
  off: [false, undefined],
  low: [true, 1024],
  medium: [true, 4096],
  high: [true, undefined],
  xhigh: [true, 16384],
  max: [true, 32768],
};

/** The levels a model offers, Automatic first; none for a model that does not think. */
export function levelsOf(model: ModelChoice | undefined): Level[] {
  const own = model ? levels(model).map((l) => levelWord(l) as Level) : [];
  return own.length ? ["auto", ...own] : [];
}

/** The level the two values stand for; a budget no level has reads as the level it is nearest to in words (High). */
export function levelOf(enable: JsonValue | undefined, budget: JsonValue | undefined): Level {
  if (enable === undefined || enable === null) return budget === undefined || budget === null ? "auto" : (levelWord({ thinking: true, budget: Number(budget) }) as Level);
  return levelWord({ thinking: enable === true, budget: typeof budget === "number" ? budget : null }) as Level;
}

/** The path of one of the two keys for a model reference (the reference exactly as `model` holds it). */
export const thinkingPath = (model: string, field: "enable_thinking" | "reasoning_budget") => ["models", model, field];

/** The key the host shows for a path (`table::shown_key`): a segment with `.`, `"` or a space is quoted. */
export const shownKey = (path: string[]) => path.map((s) => (/[." ]/.test(s) ? JSON.stringify(s) : s)).join(".");

/** The host's row of a path, or the row of a key no file holds yet (an entry of the `models` map: `h` absent). */
export function rowAt(rows: SettingRow[] | undefined, path: string[], kind: SettingRow["kind"]): SettingRow {
  const same = (r: SettingRow) => r.path.length === path.length && r.path.every((s, i) => s === path[i]);
  return (
    rows?.find(same) ?? {
      key: shownKey(path),
      path,
      pattern: `models.*.${path[2]}`,
      kind,
      class: "direct",
      applies: "next_chat",
      value: null,
      default: null,
      h: "absent",
      origin: "default",
      project: "yes",
      page: true,
    }
  );
}

/** The change set of a level: only the keys whose value it changes; nothing when it is the level already. */
export function changesFor(level: Level, enable: SettingRow, budget: SettingRow): { row: SettingRow; value?: JsonValue }[] {
  const [e, b] = WRITES[level];
  const out: { row: SettingRow; value?: JsonValue }[] = [];
  const mineOf = (r: SettingRow) => (r.mine === null ? undefined : r.mine);
  if (mineOf(enable) !== e) out.push(e === undefined ? { row: enable } : { row: enable, value: e });
  if (mineOf(budget) !== b) out.push(b === undefined ? { row: budget } : { row: budget, value: b });
  // A key to remove that the file does not hold is no change (the host refuses removing nothing as stale otherwise).
  return out.filter((c) => c.value !== undefined || mineOf(c.row) !== undefined);
}
