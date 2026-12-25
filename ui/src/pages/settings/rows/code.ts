// Settings › Code helpers (SETTINGS-UI.md §9.4). Owner of the words: ST6b (language servers, hooks).
import type { SectionDef } from "../sections";

export const code: SectionDef = {
  id: "code",
  group: "More settings",
  title: "Code helpers",
  lede: "Programs that check the code as it changes, and commands of yours that run at moments of a chat.",
  rows: [
    { id: "lsp.enabled", label: "Check the code after each edit", meaning: "A language server reads each changed file and tells the model what is now broken.", key: "lsp.enabled" },
    { id: "lsp.wait_ms", label: "Longest wait for the check", meaning: "", key: "lsp.wait_ms" },
    { id: "lsp.servers", label: "Your language servers", meaning: "Servers added or changed in your settings.", covers: ["lsp.servers.*"] },
    { id: "hooks", label: "Hooks", meaning: "Commands of yours run when a chat starts, around tools, and at the end of a turn.", block: "hooks", covers: ["hooks.*"] },
  ],
};
