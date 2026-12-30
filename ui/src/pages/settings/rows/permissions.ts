// Settings › Permissions (SETTINGS-UI.md §9.3). Owner of the words: ST5 for the start mode; ST6c for the rules.
import { AgentRules, YourRules } from "../safety/RulesEditor";
import type { SectionDef } from "../sections";

export const permissions: SectionDef = {
  id: "permissions",
  group: "Safety",
  title: "Permissions",
  lede: "When Haecceity asks you before it acts.",
  rows: [
    {
      id: "tui.permission_mode",
      label: "How a new chat starts",
      meaning: "You can switch any chat in the chat. Haecceity's own rules below ask in every mode.",
      key: "tui.permission_mode",
      none: "Manual",
      choices: {
        manual: ["Manual", "Asks before it changes a file or runs a command."],
        "accept-edits": ["Accept edits", "Changes files without asking; asks before it runs a command."],
        auto: ["Auto", "Changes files and runs commands without asking."],
        plan: ["Plan", "Only reads and plans; changes nothing until you approve the plan."],
      },
    },
    { id: "chat-mode", label: "In this chat", meaning: "Changes now, for this chat only.", block: "chat-mode", pageOrigin: "chat" },
    { id: "yolo", label: "YOLO", meaning: "Runs everything without asking, even Haecceity's own rules. It can only be turned on when Haecceity is started, never from this page.", pageOrigin: "command_line" },
    { id: "floor", label: "Always asked, in every mode", meaning: "Project code that has not been approved, a call that keeps failing, Haecceity's own settings, the memory folder, the knowledge store, the trust store." },
    { id: "permission", label: "Your rules", meaning: "Read after the mode; the last rule that matches wins. A project's rules can only add asks and refusals.", key: "permission", control: YourRules, wide: true },
    { id: "agent.permission", label: "Rules of an agent", meaning: "Read after your rules, for this agent only.", covers: ["agent.*.permission"], control: AgentRules, wide: true },
    { id: "extensions.project", label: "Read this project's agents, commands and hooks", meaning: "Each one still waits in Review before it runs the first time.", key: "extensions.project" },
  ],
};
