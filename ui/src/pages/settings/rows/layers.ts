// Settings › Settings file (SETTINGS-UI.md §7.4, §9.7, §10.4): its state, the files in the order they apply, the notes. ST5.
import type { SectionDef } from "../sections";

export const layers: SectionDef = {
  id: "layers",
  group: "More settings",
  title: "Settings file",
  lede: "Where your settings are kept, and whether they can be read.",
  rows: [{ id: "layers", label: "Layers", meaning: "", block: "layers", covers: ["version"] }],
};
