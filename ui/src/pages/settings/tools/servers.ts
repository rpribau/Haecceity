// Connections' own state and the host rows of one server (SETTINGS-UI.md §9.4, ST6m). The sheets (the server's, Add a
// server) take the place of the section's body, as the registry's search does; which one is open lives here. A server
// is an entry of the map `mcp`: its fields are the host's rows `mcp.<name>.<field>`, the whole entry is written as one
// change at `["mcp", name]` (added: confirmed by the host; removed: direct). The host decides where it is written: a
// server added here, and one of the server list, go to the server list; one written by hand in the settings file
// stays there (crates/hae-host/src/settings.rs, `list_name`).
import type { SettingRow } from "../../../gen";
import { pages } from "../../../state/dialogs";
import { createStore } from "../../../state/store";
import type { SettingsData } from "../data";

export type ServerScreen = "add" | "address" | "program" | "server";

/** What Add a server's form holds: kept while the host's confirmation takes the sheet's place, so Cancel goes back to
 * it as typed; `asked` is the name sent, whose note says the add was saved. */
export interface Draft {
  name: string;
  url: string;
  program: string;
  args: string[];
  cwd: string;
  asked: string | null;
}
export const EMPTY_DRAFT: Draft = { name: "", url: "", program: "", args: [], cwd: "", asked: null };

export const serverView = createStore<{ screen: ServerScreen | null; name: string | null; removed: string[]; draft: Draft }>({ screen: null, name: null, removed: [], draft: EMPTY_DRAFT });

// Leaving Connections closes its sheets, as it closes the registry's search (state/catalog.ts).
pages.subscribe(() => {
  const p = pages.getState();
  if (serverView.getState().screen !== null && (p.page !== "settings" || p.tab !== "connections")) serverView.setState((s) => ({ ...s, screen: null, name: null }));
});

export const openServers = (screen: ServerScreen | null, name: string | null = null) => serverView.setState((s) => ({ ...s, screen, name }));

/** A server's name, as the host takes it (`SettingIdKind::Name`). */
export const NAME = /^[A-Za-z0-9_-]{1,64}$/;

/** The person's servers and every other the host serves: the ids of the map `mcp`. */
export function hostServers(data: SettingsData): string[] {
  return data.host?.maps.find((m) => m.key === "mcp")?.ids ?? [];
}

/** The host's row of one field of a server (`mcp.<name>.<field>`), if it served one. */
export function fieldRow(data: SettingsData, name: string, field: string): SettingRow | undefined {
  return data.host?.rows.find((r) => r.path[0] === "mcp" && r.path[1] === name && r.path.slice(2).join(".") === field);
}

/** The whole entry of a server as one change's row: its path, and `absent` (the host checks a whole entry against
 * what it served this window, so only a new name needs it). The rest is a field's, for the words of a refusal. */
export function entryRow(data: SettingsData, name: string): SettingRow {
  const any = data.host?.rows.find((r) => r.path[0] === "mcp" && r.path[1] === name);
  return {
    ...(any ?? { kind: { kind: "text", max: 64 }, class: "confirmed", applies: "next_chat", value: null, default: null, origin: "default", project: "no", page: true }),
    key: `mcp.${name}`,
    pattern: "mcp",
    path: ["mcp", name],
    h: "absent",
  } as SettingRow;
}

/** Who a server comes from: the origin of its `type` row. */
export function serverOrigin(data: SettingsData, name: string) {
  return (fieldRow(data, name, "type") ?? data.host?.rows.find((r) => r.path[0] === "mcp" && r.path[1] === name))?.origin;
}

/** The person's own server (theirs to change here): in their settings file or their server list. */
export function ownServer(data: SettingsData, name: string): boolean {
  const o = serverOrigin(data, name);
  return o === "user" || o === "mcp_list";
}
