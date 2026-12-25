// "Find a setting" and the palette's Settings group (UI-DESIGN-2 §5.3.3): every row by its name, its meaning and
// its name in the settings (shown only when that is what matched, Q7); choosing one opens its section and lands on the row (highlighted for a moment).
import { openPage, type SettingsTab } from "../../state/dialogs";
import { createStore } from "../../state/store";
import { SECTIONS, type RowDef } from "./sections";

export interface SettingHit {
  section: SettingsTab;
  sectionTitle: string;
  row: RowDef;
}

/** Rows matching every word of `query` (label, meaning, keys, id), the label's matches first. */
export function findSettings(query: string): SettingHit[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  const hits: [number, SettingHit][] = [];
  for (const s of SECTIONS) {
    for (const row of s.rows) {
      if (!row.label || row.block === "layers") continue;
      const text = [row.label, row.meaning, row.id, row.key ?? "", ...(row.covers ?? []), s.title].join(" ").toLowerCase();
      if (!words.every((w) => text.includes(w))) continue;
      const rank = words.every((w) => row.label.toLowerCase().includes(w)) ? 0 : row.key?.includes(words[0]!) ? 1 : 2;
      hits.push([rank, { section: s.id, sectionTitle: s.title, row }]);
    }
  }
  return hits.sort((a, b) => a[0] - b[0]).map(([, h]) => h);
}

/** The row to land on once its section is drawn; Settings clears it. */
export const settingsLanding = createStore<{ section: SettingsTab | null; row: string | null }>({ section: null, row: null });

/** Open a row's section and land on it (Find a setting, the palette). A person's action only. */
export function openSetting(section: SettingsTab, row: string): void {
  settingsLanding.setState({ section, row });
  openPage("settings", section);
}
