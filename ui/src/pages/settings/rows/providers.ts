// Settings › Providers and keys (SETTINGS-UI.md §9.2 with [A5]). Owner of the words: ST6a.
import type { RowDef, SectionDef } from "../sections";

export const providers: SectionDef = {
  id: "providers",
  group: "Model",
  title: "Providers and keys",
  lede: "The services your models run on, and their keys.",
  rows: [
    { id: "providers", label: "Providers", meaning: "", block: "providers", covers: ["providers.*", "provider.dialect", "provider.base_url", "provider.api_key", "provider.api_key_env", "provider.env_file", "provider.headers", "provider.settings"] },
    { id: "provider.first_byte_timeout_ms", label: "Wait for the answer to start", meaning: "How long Haecceity waits for a provider's first word before it tries again.", key: "provider.first_byte_timeout_ms" },
    { id: "provider.connect_timeout_ms", label: "Wait to connect", meaning: "How long Haecceity waits to reach a provider.", key: "provider.connect_timeout_ms" },
    { id: "provider.stream_idle_timeout_ms", label: "Longest pause inside an answer", meaning: "A longer pause counts as a failure, and Haecceity tries again.", key: "provider.stream_idle_timeout_ms" },
    { id: "provider.max_retries", label: "Tries after a failure", meaning: "How many times Haecceity tries again before it says the provider failed.", key: "provider.max_retries" },
    { id: "provider.requests_per_minute", label: "Requests a minute", meaning: "Haecceity waits rather than send more.", key: "provider.requests_per_minute" },
  ],
};

/** The rows of a provider's sheet (map-SETTINGS P1). `name` is the provider's shown name. */
export const providerFields = (name: string): Record<"base_url" | "dialect" | "headers" | "settings", RowDef> => ({
  base_url: { id: "base_url", key: "providers.*.base_url", label: "Where requests go", meaning: `Every message to a model of ${name} goes to this address.` },
  dialect: { id: "dialect", key: "providers.*.dialect", label: "Talks like", meaning: "The kind of service this is. Haecceity knows it for the providers it has built in.", choices: { openai_chat: "OpenAI-compatible", anthropic_messages: "Anthropic", claude_code: "Claude Code" } },
  headers: { id: "headers", key: "providers.*.headers", label: "Extra headers", meaning: "Sent with every request to this provider." },
  settings: { id: "settings", key: "providers.*.settings", label: "Settings of this kind of provider", meaning: "Names and values this kind of provider takes.", none: "None" },
});

/** The waits and the limit of one provider, under More. `rpm` is what an unset limit means for it: only `nvidia`
 * takes the general one (`Config::provider_config`). */
export const providerWaits = (rpm: string): [string, RowDef][] => [
  ["connect_timeout_ms", { id: "connect_timeout_ms", key: "providers.*.connect_timeout_ms", label: "Wait to connect", meaning: "How long Haecceity waits to reach this provider.", none: "As for every provider" }],
  ["first_byte_timeout_ms", { id: "first_byte_timeout_ms", key: "providers.*.first_byte_timeout_ms", label: "Wait for the answer to start", meaning: "How long Haecceity waits for its first word before it tries again.", none: "As for every provider" }],
  ["stream_idle_timeout_ms", { id: "stream_idle_timeout_ms", key: "providers.*.stream_idle_timeout_ms", label: "Longest pause inside an answer", meaning: "A longer pause counts as a failure, and Haecceity tries again.", none: "As for every provider" }],
  ["requests_per_minute", { id: "requests_per_minute", key: "providers.*.requests_per_minute", label: "Requests a minute", meaning: "Haecceity waits rather than send more.", none: rpm }],
];
