// Settings › Agents and commands (SETTINGS-UI.md §9.4, the helpers of SUBAGENTS.md §9.4). Owner of the words: ST6b.
import { AgentList, AgentPick, CommandList, HelpersIntro } from "../agents/Agents";
import type { SectionDef } from "../sections";

export const agents: SectionDef = {
  id: "agents",
  group: "More settings",
  title: "Agents and commands",
  lede: "The ways of working a chat can start in, and your own commands.",
  rows: [
    { id: "default_agent", label: "How new chats work", meaning: "Build does the work and asks as the start mode says. Plan only reads and plans until you approve.", key: "default_agent", none: "Build", control: AgentPick },
    { id: "agents", label: "Agents", meaning: "Built in, yours, and this project's.", covers: ["agent.*"], wide: true, control: AgentList },
    { id: "commands", label: "Your commands", meaning: "Slash commands of yours.", covers: ["command.*"], wide: true, control: CommandList },
    { id: "helpers", label: "Helpers", meaning: "", wide: true, control: HelpersIntro },
    { id: "subagents.explore", label: "Let the model hand a search to a helper", meaning: "Whether the model may hand a search to a read-only helper by itself. Automatic leaves it out on NVIDIA's Nemotron models.", key: "subagents.explore", choices: { auto: "Automatic", on: "Always", off: "Never" } },
    { id: "subagents.parallel", label: "Helpers at once", meaning: "How many helpers that only read run at the same time.", key: "subagents.parallel" },
    { id: "subagents.parallel_by_provider", label: "Helpers at once, per provider", meaning: "The same, for one provider. Built in: 1 on NVIDIA and on local servers.", key: "subagents.parallel_by_provider", more: true },
    { id: "subagents.batch", label: "Several helpers in one request", meaning: "The model may ask for several helpers at once.", key: "subagents.batch", more: true },
    { id: "subagents.per_turn", label: "Helpers in one turn", meaning: "The most helpers one turn can start.", key: "subagents.per_turn", more: true },
    { id: "subagents.tokens_per_turn", label: "What helpers may spend in one turn", meaning: "The most all the helpers of one turn use together.", key: "subagents.tokens_per_turn", more: true },
    { id: "subagents.seconds", label: "How long one helper may run", meaning: "At the limit a helper writes down what it found and ends.", key: "subagents.seconds", more: true },
    { id: "subagents.result_bytes", label: "Longest result of a helper", meaning: "The longest report a helper gives back.", key: "subagents.result_bytes", more: true },
  ],
};
