// What Settings reads. 0.3.2 (SETTINGS-UI.md §8.2): `settings/get`, the host's rows with their kind, class, origin and
// `h`, the recent changes and the file's state; every row control is drawn from it. Besides (UI-DESIGN-2 §5.3, the
// JSON contract of docs/design/notes/S1.md): `/config`, `/permissions`, `/mcp`, `/skills`, `/memory`,
// `/knowledge status`, each a command reply's `data`, for the blocks (servers, rules, skills, the store) and for an
// older host that has no `settings/*`. The host and the engine redact every value; the page only parses what is there
// and never rebuilds a value it withheld (a key is `{set, variable}`, a header is its name).
import type { PermissionMode, PermissionRule, SettingRow, SettingsGetResult } from "../../gen";
import { app, commandFor, type CommandReplyEvent } from "../../state/app";
import { slot } from "../../state/store";
import { settingsGet } from "../../wire/client";
import { refusalText } from "../../state/dialogs";
import { createStore } from "../../state/store";
import type { Controller } from "../../state/app";

/** The layer an effective value came from (S1.md `Origin`), lowest precedence first. */
export type Origin =
  | "default"
  | "user"
  | "mcp_list"
  | "hae_config"
  | "plugin"
  | "imported"
  | "project"
  | "hae_config_content"
  | "command_line";

/** Where a provider's key comes from: never the key. */
export interface KeyState {
  set: boolean;
  variable: string | null;
}

export interface Setting {
  key: string;
  value: unknown;
  default: unknown;
  origin: Origin;
  path: string | null;
  project_restricted: boolean;
  /** What this chat loaded, when the files now say otherwise (`/config`'s `this_chat`, UID-W7): `value` is what a new
   * chat starts with. Absent when they agree. */
  thisChat?: unknown;
}

export interface ExtensionItem {
  kind: "hook" | "lsp" | "plugin";
  name: string;
  origin: Origin;
  path: string | null;
  status: string;
  plugin: string | null;
}

export interface ConfigData {
  model: string | null;
  layers: { origin: string; path: string | null; code: Origin | null }[];
  warnings: string[];
  settings: Setting[];
  extensions: ExtensionItem[];
  agentModels: { agent: string; provider: string; model: string }[];
}

export interface RuleRow {
  rule: PermissionRule;
  project: boolean;
  origin: Origin | null;
  path: string | null;
}

export interface PermissionsData {
  mode: PermissionMode | null;
  startMode: PermissionMode | null;
  floor: PermissionRule[];
  rules: RuleRow[];
  agent: string | null;
  agentRules: RuleRow[];
}

export interface McpRow {
  server: string;
  type: string;
  project: boolean;
  status: unknown;
  tools: string[];
  origin: Origin | null;
  path: string | null;
  auth: "none" | "signed_in" | "needs_sign_in" | null;
  /** Added from the MCP Registry (MC4): its registry name and version, as the host escaped them. */
  catalog: { name: string; version: string } | null;
}

export interface SkillRow {
  name: string;
  path: string;
  status: string;
  needs: string | null;
}

export interface KnowledgeData {
  /** The store's path, from the reply's first line (`knowledge store: <path>`). */
  path: string | null;
  stats: { nodes: number; edges: number; files: number; sessions: number; model_nodes: number; last_build_at: number | null; bytes_on_disk: number } | null;
  budget: { tokens: number; calls: number } | null;
  tier: { state: string; provider: string | null; model: string | null; rejected_items: number } | null;
}

export interface SettingsData {
  /** `settings/get` (0.3.2); null on a host without `settings/*` or when it failed (`errors.settings`). */
  host: SettingsGetResult | null;
  config: ConfigData | null;
  permissions: PermissionsData | null;
  mcp: McpRow[] | null;
  skills: SkillRow[] | null;
  /** `/memory`'s text: the instruction and memory files in prompt order. */
  memoryFiles: string | null;
  memoryPending: number;
  knowledge: KnowledgeData | null;
  /** A command that failed, in words, by section; the rest of the page still shows. */
  errors: Partial<Record<"settings" | "config" | "permissions" | "mcp" | "skills" | "memory" | "knowledge", string>>;
  loaded: boolean;
}

export const settingsData = createStore<SettingsData>({
  host: null,
  config: null,
  permissions: null,
  mcp: null,
  skills: null,
  memoryFiles: null,
  memoryPending: 0,
  knowledge: null,
  errors: {},
  loaded: false,
});

type Obj = Record<string, unknown>;
const obj = (v: unknown): Obj => (typeof v === "object" && v !== null && !Array.isArray(v) ? (v as Obj) : {});
const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const str = (v: unknown): string | null => (typeof v === "string" ? v : null);
const num = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);
const ORIGINS: Origin[] = ["default", "user", "mcp_list", "hae_config", "plugin", "imported", "project", "hae_config_content", "command_line"];
const origin = (v: unknown): Origin | null => (ORIGINS.includes(v as Origin) ? (v as Origin) : null);
const strings = (v: unknown) => arr(v).filter((s): s is string => typeof s === "string");

function rule(v: unknown): PermissionRule | null {
  const r = obj(v);
  const action = str(r.action);
  if (str(r.permission) === null || str(r.pattern) === null || (action !== "allow" && action !== "ask" && action !== "deny")) return null;
  return { permission: r.permission as string, pattern: r.pattern as string, action };
}

const ruleRows = (v: unknown): RuleRow[] =>
  arr(v).flatMap((x) => {
    const o = obj(x);
    const r = rule(o.rule);
    return r ? [{ rule: r, project: o.project === true, origin: origin(o.origin), path: str(o.path) }] : [];
  });

export function parseConfig(data: unknown): ConfigData {
  const d = obj(data);
  return {
    model: str(d.model),
    layers: arr(d.layers).map((l) => ({ origin: str(obj(l).origin) ?? "", path: str(obj(l).path), code: origin(obj(l).code) })),
    warnings: strings(d.warnings),
    settings: arr(d.settings).flatMap((s) => {
      const o = obj(s);
      const key = str(o.key);
      if (!key) return [];
      const row: Setting = { key, value: o.value ?? null, default: o.default ?? null, origin: origin(o.origin) ?? "default", path: str(o.path), project_restricted: o.project_restricted === true };
      return ["this_chat" in o ? { ...row, thisChat: o.this_chat ?? null } : row];
    }),
    extensions: arr(d.extensions).flatMap((e) => {
      const o = obj(e);
      const kind = str(o.kind);
      if (kind !== "hook" && kind !== "lsp" && kind !== "plugin") return [];
      return [{ kind, name: str(o.name) ?? "", origin: origin(o.origin) ?? "default", path: str(o.path), status: str(o.status) ?? "", plugin: str(o.plugin) }];
    }),
    agentModels: arr(d.agent_models).map((a) => ({ agent: str(obj(a).agent) ?? "", provider: str(obj(a).provider) ?? "", model: str(obj(a).model) ?? "" })),
  };
}

export function parsePermissions(data: unknown): PermissionsData {
  const d = obj(data);
  return {
    mode: str(d.mode) as PermissionMode | null,
    startMode: str(d.start_mode) as PermissionMode | null,
    floor: arr(d.floor).map(rule).filter((r): r is PermissionRule => r !== null),
    rules: ruleRows(d.rules),
    agent: str(d.agent),
    agentRules: ruleRows(d.agent_rules),
  };
}

export function parseMcp(data: unknown): McpRow[] {
  return arr(data).flatMap((x) => {
    const o = obj(x);
    const server = str(o.server);
    if (!server) return [];
    const auth = str(o.auth);
    return [
      {
        server,
        type: str(o.type) ?? "",
        project: o.project === true,
        status: o.status ?? null,
        tools: strings(o.tools),
        origin: origin(o.origin),
        path: str(o.path),
        auth: auth === "none" || auth === "signed_in" || auth === "needs_sign_in" ? auth : null,
        catalog: str(obj(o.catalog).name) && str(obj(o.catalog).version) ? { name: str(obj(o.catalog).name)!, version: str(obj(o.catalog).version)! } : null,
      },
    ];
  });
}

export function parseSkills(data: unknown): SkillRow[] {
  return arr(obj(data).skills).flatMap((x) => {
    const o = obj(x);
    const name = str(o.name);
    return name ? [{ name, path: str(o.path) ?? "", status: str(o.status) ?? "", needs: str(o.needs) }] : [];
  });
}

export function parseKnowledge(reply: CommandReplyEvent): KnowledgeData {
  const d = obj(reply.data);
  const s = obj(d.stats);
  const t = obj(d.tier);
  const b = obj(d.budget);
  const first = /^knowledge store: (.+)$/m.exec(reply.text)?.[1] ?? null;
  return {
    path: first && first !== "in memory" ? first : null,
    stats:
      num(s.nodes) === null
        ? null
        : { nodes: num(s.nodes)!, edges: num(s.edges) ?? 0, files: num(s.files) ?? 0, sessions: num(s.sessions) ?? 0, model_nodes: num(s.model_nodes) ?? 0, last_build_at: num(s.last_build_at), bytes_on_disk: num(s.bytes_on_disk) ?? 0 },
    budget: num(b.tokens) === null ? null : { tokens: num(b.tokens)!, calls: num(b.calls) ?? 0 },
    tier: str(t.state) === null ? null : { state: t.state as string, provider: str(t.provider), model: str(t.model), rejected_items: num(t.rejected_items) ?? 0 },
  };
}

/** Load everything Settings shows. One command at a time: replies are matched by command name, and `/memory` is
 * asked twice. A failed command leaves its section's error; the others still load. */
let loads = 0; // only the latest load writes: one started on a chat that was left must not land over the new chat's
// `settings/get` reads and what a write put on the page, numbered in the order asked: an answer older than what is
// shown is never stored over it (T128-001).
let asked = 0;
let shown = 0;

export async function loadSettings(c: Controller): Promise<void> {
  const load = ++loads;
  const errors: SettingsData["errors"] = {};
  const next: Partial<SettingsData> = {};
  const ask = async <K extends keyof SettingsData["errors"]>(section: K, name: string, args: string, take: (r: CommandReplyEvent) => void) => {
    try {
      const reply = await commandFor(c, name, args);
      if (reply.is_error) errors[section] = reply.text;
      else take(reply);
    } catch (e) {
      errors[section] = refusalText(e);
    }
  };
  let at = 0;
  if (app.getState().hostSettings) {
    try {
      at = ++asked;
      next.host = await getHost(c);
    } catch (e) {
      errors.settings = refusalText(e);
    }
  }
  await ask("config", "config", "", (r) => (next.config = parseConfig(r.data)));
  if (next.host) next.host = withChat(next.host, next.config ?? null);
  await ask("permissions", "permissions", "", (r) => (next.permissions = parsePermissions(r.data)));
  await ask("mcp", "mcp", "", (r) => (next.mcp = parseMcp(r.data)));
  await ask("skills", "skills", "", (r) => (next.skills = parseSkills(r.data)));
  await ask("memory", "memory", "", (r) => (next.memoryFiles = r.text));
  await ask("memory", "memory", "pending", (r) => (next.memoryPending = arr(obj(r.data).pending).length));
  await ask("knowledge", "knowledge", "status", (r) => (next.knowledge = parseKnowledge(r)));
  // A save while the commands above ran: the rows read before them are older than what it put on the page.
  try {
    while (next.host && at < shown && load === loads) {
      at = ++asked;
      next.host = withChat(await getHost(c), next.config ?? null);
    }
  } catch (e) {
    errors.settings = refusalText(e);
    delete next.host;
  }
  if (load !== loads) return;
  if (next.host) shown = at;
  settingsData.setState((s) => ({ ...s, ...next, errors, loaded: true }));
}

/** What the open chat started with, per row (§10.1 "This chat still uses …"). A host that does not fill `this_chat`
 * gets it from `/config` of the same chat: its `this_chat` where the chat differs from the files, else its value. */
function withChat(host: SettingsGetResult, config: ConfigData | null): SettingsGetResult {
  if (!config) return host;
  const byKey = new Map(config.settings.map((s) => [s.key, s]));
  return {
    ...host,
    rows: host.rows.map((r) => {
      const s = byKey.get(r.key);
      if (r.this_chat !== undefined && r.this_chat !== null) return r;
      // `null` is a value here (none: the built-in one), so a row with no `/config` twin has no `this_chat` at all.
      const { this_chat: _, ...rest } = r;
      return s ? { ...rest, this_chat: (s.thisChat !== undefined ? s.thisChat : s.value) as SettingRow["this_chat"] } : rest;
    }),
  };
}

const getHost = (c: Controller) => settingsGet(c.client!, slot.getState().slot ? { slot: slot.getState().slot } : {});

// The latest `reloadHost`: a write waits for it (T135-002).
let reading: Promise<void> = Promise.resolve();
export const readAgain = (): Promise<void> => reading;

/** Read `settings/get` again (after a write, a refusal, focus, another window's change); the rest stays. */
export function reloadHost(c: Controller): Promise<void> {
  return (reading = read(c));
}

async function read(c: Controller): Promise<void> {
  if (!app.getState().hostSettings || !c.client) return;
  const at = ++asked;
  try {
    const host = await getHost(c);
    if (at < shown) return;
    shown = at;
    settingsData.setState((s) => ({ ...s, host: withChat(host, s.config), errors: { ...s.errors, settings: undefined } }));
  } catch (e) {
    settingsData.setState((s) => ({ ...s, errors: { ...s.errors, settings: refusalText(e) } }));
  }
}

/** Put the rows a write answered in place of the served ones (same path), so the controls show them at once. */
export function mergeRows(rows: SettingRow[], rev: string): void {
  shown = ++asked; // also with no rows yet: a load under way must read again
  settingsData.setState((s) => {
    if (!s.host) return s;
    const byKey = new Map(rows.map((r) => [r.path.join("\u0000"), r]));
    // A write does not change what the open chat started with: keep it on the new row.
    const merged = (r: SettingRow) => {
      const n = byKey.get(r.path.join("\u0000"));
      if (!n) return r;
      const { this_chat: _, ...rest } = n;
      return n.this_chat !== undefined && n.this_chat !== null ? n : r.this_chat === undefined ? rest : { ...rest, this_chat: r.this_chat };
    };
    return { ...s, host: { ...s.host, file: { ...s.host.file, rev }, rows: s.host.rows.map(merged) } };
  });
}

/** The person kept these weakenings (`settings/seen`): a load under way must not bring them back. */
export function dropSince(entries: number[]): void {
  shown = ++asked;
  settingsData.setState((s) => (s.host ? { ...s, host: { ...s.host, since: s.host.since.filter((e) => !entries.includes(e.id)) } } : s));
}

const samePath = (a: string[], b: string[]) => a.length === b.length && a.every((x, i) => x === b[i]);

/** The host's row at `path`, if it served one. */
export function hostRow(data: SettingsData, path: string[]): SettingRow | undefined {
  return data.host?.rows.find((r) => samePath(r.path, path));
}

/** The host's row of a table pattern with no `*` (`compaction.auto`): the rows of a page section. */
export function hostRowOf(data: SettingsData, pattern: string): SettingRow | undefined {
  return data.host?.rows.find((r) => r.pattern === pattern && r.key === pattern);
}

/** The setting of a key for new chats (the files as they are now), if the server sent it. */
export function settingOf(data: SettingsData, key: string): Setting | undefined {
  return data.config?.settings.find((s) => s.key === key);
}

/** The key the host shows for a path (`table::shown_key`): a segment with `.`, `"` or a space is quoted. */
export const shownKey = (path: string[]) => path.map((s) => (/[." ]/.test(s) ? JSON.stringify(s) : s)).join(".");

/** The row of a field no file holds yet (a new or partly set entry of a map): `h` absent, so the first write adds it. */
export function blankRow(path: string[], pattern: string, kind: SettingRow["kind"], cls: SettingRow["class"] = "confirmed", project: SettingRow["project"] = "no"): SettingRow {
  return { key: shownKey(path), path, pattern, kind, class: cls, applies: "next_chat", value: null, default: null, h: "absent", origin: "default", project, page: true };
}

/** The host's row of `<map>.<id>.<field>`, else one made from the map's own field. */
export function absentRow(data: SettingsData, map: string, id: string, field: string): SettingRow | undefined {
  const path = [...map.split("."), id, ...field.split(".")];
  const served = hostRow(data, path);
  if (served) return served;
  const f = data.host?.maps.find((m) => m.key === map)?.fields.find((x) => x.name === field);
  return f && blankRow(path, `${map}.*.${field}`, f.kind, f.class);
}
