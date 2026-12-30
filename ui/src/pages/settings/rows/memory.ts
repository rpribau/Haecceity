// Settings › Memory and context (SETTINGS-UI.md §9.5). Owner of the words: ST6r.
import type { SectionDef } from "../sections";

export const memory: SectionDef = {
  id: "memory",
  group: "Memory",
  title: "Memory and context",
  lede: "What every chat starts with, and how long chats stay short.",
  rows: [
    { id: "instruction-files", label: "What every chat starts with", meaning: "Instruction and memory files Haecceity reads at the start of a chat, in this order. Ask in a chat to change one, or open it in your editor.", block: "memory-review" },
    { id: "instructions", label: "More instruction files", meaning: "Files inside the project you are in, read at the start of every chat. One that is not there is skipped.", key: "instructions", example: "docs/style.md" },
    { id: "learn.ledger", label: "Learn from calls that failed", meaning: "Haecceity remembers a tool call that failed and how it was fixed, so the next chat does not repeat it.", key: "learn.ledger" },
    { id: "compaction.auto", label: "Shorten long chats by itself", meaning: "When a chat nears the model's limit, Haecceity sums up the oldest part.", key: "compaction.auto" },
    { id: "compaction.prune", label: "Drop old tool results first", meaning: "", key: "compaction.prune" },
    { id: "compaction.reserved_tokens", label: "Room kept for the answer", meaning: "Empty: Haecceity chooses from the model.", key: "compaction.reserved_tokens", none: "Automatic" },
    { id: "tool_output.max_lines", label: "Longest tool result kept in the chat", meaning: "Longer results are cut, and the model is told where.", key: "tool_output.max_lines" },
    { id: "tool_output.max_bytes", label: "Largest tool result kept in the chat", meaning: "", key: "tool_output.max_bytes", more: true },
  ],
};
