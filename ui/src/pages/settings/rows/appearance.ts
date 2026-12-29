// Settings › Appearance (SETTINGS-UI.md §9.7): kept in this browser. ST5.
import { inApp } from "../../../wire/app";
import type { SectionDef } from "../sections";

export const appearance: SectionDef = {
  id: "appearance",
  group: "This computer",
  title: "Appearance",
  lede: `How this page looks. Kept ${inApp ? "on this computer" : "in this browser"}.`,
  rows: [
    { id: "theme", label: "Theme", meaning: "System follows this computer's light or dark setting.", block: "theme", pageOrigin: "browser" },
    // The terminal's, in this section by the approved plan (V0.3.2-PART-B.md §10.2); its effect comes with TT2.
    { id: "tui.screen_reader", label: "Screen reader", meaning: "No motion, no spinner; plain characters.", key: "tui.screen_reader" },
    { id: "keys", label: "Keys", meaning: "⌘K goes to anything, including any setting · / commands · ⇧⇥ next mode · Esc stop · F6 next region." },
  ],
};
