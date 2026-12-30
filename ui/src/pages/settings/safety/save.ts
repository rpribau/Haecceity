// A write of a whole value the page made from the row it shows (a rule list, the list outside the isolation).
import type { JsonValue, SettingRow } from "../../../gen";
import { hostRow, readAgain, settingsData } from "../data";
import { change, notes, refusalWords, type Worder } from "../save";

const flying = new Set<string>();

/** One `change` of `value`. Not sent while one of the same row is on its way (it was made before that one landed), nor
 * when the row changed since it was drawn: a fresh `h` must not carry an older list over it (T135-002). */
export async function saveShown(row: SettingRow, value: JsonValue | undefined, gesture: { isTrusted: boolean }, label: string, words: Worder): Promise<"saved" | "confirm" | "refused"> {
  if (flying.has(row.key)) return "refused";
  flying.add(row.key);
  try {
    await readAgain();
    if ((hostRow(settingsData.getState(), row.path)?.h ?? "absent") !== row.h) {
      notes.setState((n) => ({ ...n, [row.key]: { kind: "refused", text: refusalWords("stale", label, {}) } }));
      return "refused";
    }
    return await change([{ row, ...(value === undefined ? {} : { value }) }], gesture, { from: row.path[0] === "isolation" ? "isolation" : "permissions", label: () => label, words });
  } finally {
    flying.delete(row.key);
  }
}
