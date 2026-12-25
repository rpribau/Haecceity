// Settings › Appearance (SETTINGS-UI.md §9.7): kept in this browser. ST5.
import type { SectionDef } from "../sections";

export const appearance: SectionDef = {
  id: "appearance",
  group: "This computer",
  title: "Appearance",
  lede: "How this page looks. Kept in this browser.",
  rows: [
    { id: "theme", label: "Theme", meaning: "System follows this computer's light or dark setting.", block: "theme", pageOrigin: "browser" },
    { id: "keys", label: "Keys", meaning: "⌘K goes to anything, including any setting · / commands · ⇧⇥ next mode · Esc stop · F6 next region." },
  ],
};
