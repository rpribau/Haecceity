// Package P5 of map-SETTINGS (Add a provider) over settings-p1-fixtures.ts: the whole entry of a new `providers` map
// entry, confirmed, and its removal. Rows as the host serves them for a provider of your own.
import type { JsonValue } from "../src/gen";
import type { EntryMap, HostRowFixture, SettingsHostFixture } from "./settings-host";
import { p1Fixture } from "./settings-p1-fixtures";

const rows = (name: string, value: JsonValue): HostRowFixture[] => {
  const v = value as Record<string, JsonValue>;
  return [{ key: `providers.${name}.base_url`, kind: { kind: "text", max: 2048 }, value: v.base_url!, default: null, mine: v.base_url!, applies: "next_start", class: "confirmed" }];
};

export const providersMap: EntryMap = {
  map: "providers",
  rows,
  view: (name, value) => ({
    title: `Add the provider ${name}?`,
    means: ["Your messages, the files the agent reads and the key saved for it will be sent to this address. A key from a variable is not."],
    lines: [{ label: "The provider's address", after: String((value as { base_url: string }).base_url), mono: true }],
  }),
};

export function p5Fixture(extra: HostRowFixture[] = []): SettingsHostFixture {
  const base = p1Fixture({ extra });
  return { ...base, entries: [base.entries!, providersMap].flat() };
}
