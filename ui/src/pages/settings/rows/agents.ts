// Settings › Agents and commands (SETTINGS-UI.md §9.4, the helpers of SUBAGENTS.md §9.4). Owner of the words: ST6b.
import type { SectionDef } from "../sections";

export const agents: SectionDef = {
  id: "agents",
  group: "More settings",
  title: "Agents and commands",
  lede: "The ways of working a chat can start in, and your own commands.",
  rows: [
    { id: "default_agent", label: "How new chats work", meaning: "Build does the work and asks as the start mode says. Plan only reads and plans until you approve.", key: "default_agent", none: "Build" },
    { id: "agents", label: "Agents", meaning: "Built in, yours, and this project's (those wait in Review).", covers: ["agent.*"] },
    { id: "commands", label: "Your commands", meaning: "Slash commands of yours.", covers: ["command.*"] },
    { id: "subagents.explore", label: "Let the model hand a search to a helper", meaning: "", key: "subagents.explore", choices: { auto: "Automatic", on: "Always", off: "Never" } },
    { id: "subagents.parallel", label: "Helpers at once", meaning: "", key: "subagents.parallel" },
    { id: "subagents.parallel_by_provider", label: "Helpers at once, per provider", meaning: "", key: "subagents.parallel_by_provider", more: true },
    { id: "subagents.batch", label: "Several helpers in one request", meaning: "", key: "subagents.batch", more: true },
    { id: "subagents.per_turn", label: "Helpers in one turn", meaning: "", key: "subagents.per_turn", more: true },
    { id: "subagents.tokens_per_turn", label: "What helpers may spend in one turn", meaning: "", key: "subagents.tokens_per_turn", more: true },
    { id: "subagents.seconds", label: "How long one helper may run", meaning: "", key: "subagents.seconds", more: true },
    { id: "subagents.result_bytes", label: "Longest answer of a helper", meaning: "", key: "subagents.result_bytes", more: true },
  ],
};
