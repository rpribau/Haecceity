// Settings › Providers and keys (SETTINGS-UI.md §9.2 with [A5]). Owner of the words: ST6a.
import type { SectionDef } from "../sections";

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
