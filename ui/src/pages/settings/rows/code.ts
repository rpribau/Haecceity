// Settings › Code helpers (SETTINGS-UI.md §9.4). Owner of the words: ST6b (language servers, hooks).
import { Hooks } from "../code/Hooks";
import { LanguageServers } from "../code/LanguageServers";
import type { SectionDef } from "../sections";

export const code: SectionDef = {
  id: "code",
  group: "More settings",
  title: "Code helpers",
  lede: "Programs that check the code as it changes, and commands of yours that run at moments of a chat.",
  rows: [
    { id: "lsp.enabled", label: "Check the code after each edit", meaning: "A language server reads each changed file and tells the model what is now broken.", key: "lsp.enabled" },
    { id: "lsp.wait_ms", label: "Longest wait for the check", meaning: "How long an edit waits for the server before the agent goes on.", key: "lsp.wait_ms" },
    { id: "lsp.servers", label: "Language servers", meaning: "A program that checks files of one language.", covers: ["lsp.servers.*"], below: LanguageServers },
    { id: "hooks", label: "Hooks", meaning: "Commands of yours run when a chat starts, around tools, and at the end of a turn.", block: "hooks", covers: ["hooks.*"], below: Hooks },
  ],
};
