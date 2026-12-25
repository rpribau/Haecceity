// Settings › Models (SETTINGS-UI.md §9.1). Owner of the words: ST6a (the model sheet, thinking for new chats).
import { ModelForNewChats, ThinkingForNewChats } from "../models/ModelSheet";
import type { SectionDef } from "../sections";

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
    { id: "models", label: "One model's settings", meaning: "The window, the longest answer and other numbers of a model. Most people never change them.", covers: ["models.*"], more: true },
  ],
};
