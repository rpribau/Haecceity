// Settings › Knowledge and chats (SETTINGS-UI.md §9.5). Owner of the words: ST6r.
import { asking } from "../knowledge/Ask";
import type { SectionDef } from "../sections";

// The two questions the approved mock asks in the page (§9.5): not a security class, the host still classes the change.
export const chatsOffQuestion = (before: unknown, next: unknown) => (before === true && next === false ? { title: "Turn off chats on the map?", text: "Their place on the map is removed at the next build. The chats themselves stay.", yes: "Turn off", no: "Keep them" } : null);
const chatsOff = asking(chatsOffQuestion);
const days = (n: number) => (n === 365 ? "a year" : `${n.toLocaleString("en-US")} ${n === 1 ? "day" : "days"}`);
export const emptyOldQuestion = (_before: unknown, next: unknown) =>
  typeof next === "number" && next > 0 ? { title: `Empty the text of chats older than ${days(next)}?`, text: "The map's text of those chats is emptied. Their place, their lines and their notes stay.", yes: "Empty it", no: "Keep the text" } : null;
const emptyOld = asking(emptyOldQuestion, "Undo keeps the text of later chats; the text already emptied does not come back.", 30);

export const knowledge: SectionDef = {
  id: "knowledge",
  group: "Memory",
  title: "Knowledge and chats",
  lede: "The map of this project and of your chats.",
  rows: [
    { id: "store", label: "The store", meaning: "", block: "store" },
    { id: "knowledge.enabled", label: "The map of this project", meaning: "Haecceity reads the project into a map the agent can ask.", key: "knowledge.enabled" },
    { id: "knowledge.model.mode", label: "Describe each turn on the map", meaning: "After each turn, a model reads it and names what it touched.", key: "knowledge.model.mode", choices: { turn_end: "On", off: "Off" } },
    { id: "knowledge.model.model", label: "The model that describes them", meaning: "Another provider here receives the turn's text.", key: "knowledge.model.model", none: "The chat's model" },
    { id: "knowledge.model.max_tokens_per_turn", label: "What describing may spend in one turn", meaning: "", key: "knowledge.model.max_tokens_per_turn" },
    { id: "knowledge.model.max_tokens_per_session", label: "What describing may spend in one chat", meaning: "", key: "knowledge.model.max_tokens_per_session", more: true },
    { id: "knowledge.map_tokens", label: "Map at the start of a chat", meaning: "How much of the map the model sees first.", key: "knowledge.map_tokens" },
    { id: "knowledge.chats.enabled", label: "Chats on the map", meaning: "Your chats become places on the map: what each one changed and decided.", key: "knowledge.chats.enabled", control: chatsOff },
    { id: "knowledge.chats.retain_days", label: "Empty the text of older chats", meaning: "The map keeps a chat's place and notes; only its text is emptied.", key: "knowledge.chats.retain_days", zero: "Keep", control: emptyOld },
    { id: "knowledge.hint", label: "Point the model to the map", meaning: "", key: "knowledge.hint", more: true },
    { id: "knowledge.tool_max_chars", label: "Longest answer of the knowledge tool", meaning: "", key: "knowledge.tool_max_chars", more: true },
    { id: "knowledge.retrieve_tokens", label: "Map hits on your message", meaning: "What the map knows about the names in your message, attached to it.", key: "knowledge.retrieve_tokens", more: true },
    { id: "knowledge.languages", label: "Languages read", meaning: "Others are read as files only.", key: "knowledge.languages", more: true },
    { id: "knowledge.exclude", label: "Folders left out", meaning: "Besides what git ignores.", key: "knowledge.exclude", more: true },
    { id: "knowledge.git", label: "Read the history of changes", meaning: "", key: "knowledge.git", more: true },
    { id: "knowledge.chats.turn_chars", label: "Text of a chat kept on the map", meaning: "", key: "knowledge.chats.turn_chars", more: true },
    { id: "knowledge.chats.long_chats", label: "Chats that keep the longer text", meaning: "", key: "knowledge.chats.long_chats", more: true },
    { id: "knowledge.chats.retrieve", label: "Say when a chat changed it", meaning: "", key: "knowledge.chats.retrieve", more: true },
    { id: "knowledge.max_files", label: "Most files read", meaning: "", key: "knowledge.max_files", more: true },
    { id: "knowledge.max_file_bytes", label: "Largest file read", meaning: "", key: "knowledge.max_file_bytes", more: true },
    { id: "knowledge.max_nodes", label: "Most things on the map", meaning: "", key: "knowledge.max_nodes", more: true },
  ],
};
