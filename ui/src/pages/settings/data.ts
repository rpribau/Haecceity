// What Settings reads (UI-DESIGN-2 §5.3, the JSON contract of docs/design/notes/S1.md): `/config`, `/permissions`,
// `/mcp`, `/skills`, `/memory`, `/knowledge status`, each a command reply's `data`. The engine whitelists every value
// and scrubs the reply; the page only parses what is there and never rebuilds a value it withheld (a key is
// `{set, variable}`, a header is its name).
import type { PermissionMode, PermissionRule } from "../../gen";
import { commandFor, type CommandReplyEvent } from "../../state/app";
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
  config: ConfigData | null;
  permissions: PermissionsData | null;
  mcp: McpRow[] | null;
  skills: SkillRow[] | null;
  /** `/memory`'s text: the instruction and memory files in prompt order. */
  memoryFiles: string | null;
  memoryPending: number;
  knowledge: KnowledgeData | null;
  /** A command that failed, in words, by section; the rest of the page still shows. */
  errors: Partial<Record<"config" | "permissions" | "mcp" | "skills" | "memory" | "knowledge", string>>;
  loaded: boolean;
}

export const settingsData = createStore<SettingsData>({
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
  await ask("config", "config", "", (r) => (next.config = parseConfig(r.data)));
  await ask("permissions", "permissions", "", (r) => (next.permissions = parsePermissions(r.data)));
  await ask("mcp", "mcp", "", (r) => (next.mcp = parseMcp(r.data)));
  await ask("skills", "skills", "", (r) => (next.skills = parseSkills(r.data)));
  await ask("memory", "memory", "", (r) => (next.memoryFiles = r.text));
  await ask("memory", "memory", "pending", (r) => (next.memoryPending = arr(obj(r.data).pending).length));
  await ask("knowledge", "knowledge", "status", (r) => (next.knowledge = parseKnowledge(r)));
  if (load === loads) settingsData.setState((s) => ({ ...s, ...next, errors, loaded: true }));
}

/** The setting of a key for new chats (the files as they are now), if the server sent it. */
export function settingOf(data: SettingsData, key: string): Setting | undefined {
  return data.config?.settings.find((s) => s.key === key);
}
