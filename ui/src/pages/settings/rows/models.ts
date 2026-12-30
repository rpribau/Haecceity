// Settings › Models (SETTINGS-UI.md §9.1). Owner of the words: ST6a (the model sheet, thinking for new chats).
import { ModelForNewChats, ThinkingForNewChats } from "../models/ModelSheet";
import { ModelList } from "../models/tuning";
import type { RowDef, SectionDef } from "../sections";

export const models: SectionDef = {
  id: "models",
  group: "Model",
  title: "Models",
  lede: "Which model answers new chats, what it falls back to, and how much it thinks.",
  rows: [
    { id: "model", label: "Model for new chats", meaning: "The model every new chat starts on.", key: "model", none: "nemotron-3-ultra-550b-a55b · NVIDIA", control: ModelForNewChats },
    { id: "thinking", label: "Thinking for new chats", meaning: "How long the model thinks before it answers. More thinking is slower and costs more.", covers: ["models.*.enable_thinking", "models.*.reasoning_budget"], control: ThinkingForNewChats },
    { id: "chat-model", label: "Model in this chat", meaning: "Changes now, for this chat only.", block: "chat-model", pageOrigin: "chat" },
    { id: "fallback_models", label: "If the model is not available", meaning: "Tried in this order when the model for new chats does not answer.", key: "fallback_models" },
    { id: "ui.favorite_models", label: "Favourite models", meaning: "Shown first in every model picker. The star beside a model adds it.", key: "ui.favorite_models" },
    { id: "models", label: "One model's settings", meaning: "The window, the longest answer and other numbers of a model. Most people never change them.", covers: ["models.*"], below: ModelList, more: true },
  ],
};

/** The rows of one model's sheet: what Most people change, then what is for people who tune (under More). An unset one
 * is "the model's own". */
const own = "The model's own";
const field = (name: string, label: string, meaning: string, extra: Partial<RowDef> = {}): RowDef => ({ id: `tune-${name}`, key: `models.*.${name}`, label, meaning, none: own, ...extra });

export const MODEL_FIELDS: { basic: [string, RowDef][]; tune: [string, RowDef][] } = {
  basic: [
    ["context_window", field("context_window", "How much it can read at once", "The model's window. Haecceity's measured value is used unless you change it.")],
    ["max_output_tokens", field("max_output_tokens", "Longest answer", "The most tokens one answer may take, its thinking included.")],
    ["parallel_tool_calls", field("parallel_tool_calls", "Several tools at once", "The model may ask for more than one tool in one step.")],
  ],
  tune: [
    ["temperature", field("temperature", "Temperature", "Higher is more varied, lower is more predictable.")],
    ["top_p", field("top_p", "Top-p", "Chooses among the most likely words up to this share.")],
    ["top_k", field("top_k", "Top-k", "Chooses among this many of the most likely words.")],
    ["preserve_reasoning_in_history", field("preserve_reasoning_in_history", "Keep its thinking in the history", "What it thought is sent back with the next request.")],
    ["think_tags", field("think_tags", "Reads think tags", "Its thinking comes inside the answer, between <think> tags.")],
    ["images", field("images", "Reads pictures", "Pictures you attach are sent to this model.")],
    ["reasoning", field("reasoning", "How it is asked to think", "The form of the request for thinking.", { none: "Automatic", choices: { none: "No thinking", nemotron: "Nemotron", toggle: "On or off", effort: "Effort level", openrouter: "OpenRouter", anthropic: "Anthropic" } })],
    ["options", field("options", "Extra request fields", "Names and values sent with every request to this model.", { none: "None" })],
    ["prompt_addendum", field("prompt_addendum", "Extra instructions for this model", "Given to this model at the start of every chat.", { none: "None" })],
  ],
};
