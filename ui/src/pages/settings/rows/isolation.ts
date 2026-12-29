// Settings › Isolation (SETTINGS-UI.md §9.3 with [A4]: never turned off from the page). Owner of the words: ST6c.
import type { SectionDef } from "../sections";

export const isolation: SectionDef = {
  id: "isolation",
  group: "Safety",
  title: "Isolation",
  lede: "A wall between the commands the agent runs and your keys.",
  rows: [
    { id: "isolation.children", label: "Keep the agent's commands away from your keys", meaning: "Commands the agent runs cannot read your keys or change Haecceity's own files.", key: "isolation.children" },
    { id: "isolation.outside", label: "Started outside it", meaning: "Servers, language servers and hooks that start outside the isolation.", key: "isolation.outside" },
    // Here since it lets out what the isolation keeps in (TERMINAL-PANE.md §6.6; notes/TM0.md, proposal 19).
    { id: "terminal.enabled", label: "Terminals in the page", meaning: "Lets this page open a shell of your account on this computer.", key: "terminal.enabled" },
  ],
};
