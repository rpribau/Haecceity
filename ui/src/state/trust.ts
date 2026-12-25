// The Trust page's data (UI.md §4, TRUST-WITHOUT-CODE §5): the list this connection fetched with `trust/list`
// (the host times and hashes decisions against it), the facts of an item as the TUI shows them, and the decision.
// Every value is project text: the view passes each through `visible`. Environment values are shown as the TUI shows
// them, one `NAME=value` row each (T44-003, UI.md §4.3 as amended by the owner's decision, 2026-12-19: a value decides
// what runs, e.g. NODE_OPTIONS, LD_PRELOAD); a value read from the environment stays `{env:NAME}` as the host sends it.
import type { TrustDecision, TrustEntry, TrustItem, TrustListResult, TrustStatus } from "../gen";
import { RpcError } from "../wire/client";
import type { Controller } from "./app";
import { refusalText } from "./dialogs";
import { createStore, slot } from "./store";

export interface TrustView {
  /** The items of the last `trust/list` on this connection; null before the first. */
  items: TrustEntry[] | null;
  listedAt: number;
  /** `kind:id` of the item open in the detail view. */
  open: string | null;
  loading: boolean;
  /** A refusal or failure, in words. */
  error: string | null;
  /** Fields that changed while the person looked (a stale hash), named on the detail. */
  changed: string[];
  /** After a decision: the next pending row to focus (rule 11). */
  focusAfter: string | null;
}

/** When this window received the last list (its own clock): the host refuses any decision within 300 ms of the list. */
let listedLocal = 0;
const HOST_WAIT_MS = 320;

export const trustView = createStore<TrustView>({ items: null, listedAt: 0, open: null, loading: false, error: null, changed: [], focusAfter: null });

export const keyOf = (e: TrustEntry) => `${e.item.kind}:${e.item.id}`;

export const KIND_WORDS: Record<TrustItem["kind"], string> = {
  mcp: "MCP server",
  hook: "hook",
  lsp: "language server",
  verify: "project check",
  command: "project command",
  plugin: "plugin",
  skill: "installed skill",
  team_key: "team lead key",
};

export const STATUS_WORDS: Record<TrustStatus, { word: string; chip: string }> = {
  pending: { word: "Pending", chip: "chip-warn" },
  session: { word: "This session", chip: "" },
  remembered: { word: "Remembered", chip: "chip-ok" },
  rule: { word: "Allowed by a rule", chip: "chip-ok" },
  rejected: { word: "Rejected", chip: "chip-danger" },
};

/** True for items that are approved now (the footer offers Keep, Forget, Reject for this session). */
export const approved = (s: TrustStatus) => s === "session" || s === "remembered" || s === "rule";

/** Quote one argument as a shell would read it (the TUI's `quote`). */
export function quote(arg: string): string {
  return /^[A-Za-z0-9_@%+=:,./-]+$/.test(arg) ? arg : `'${arg.replace(/'/g, `'\\''`)}'`;
}

/** One `env NAME=value` row per variable, sorted by name. */
const envRows = (env: Record<string, string>, add: (term: string, value: string) => void) =>
  Object.keys(env)
    .sort()
    .forEach((n) => add("env", `${n}=${env[n]}`));

/** The kind line of the list ("mcp server", "hook · post_tool"). */
export function kindLine(item: TrustItem): string {
  switch (item.kind) {
    case "hook":
      return `hook · ${item.event}`;
    case "mcp":
      return `mcp server · ${item.server.type}`;
    default:
      return KIND_WORDS[item.kind];
  }
}

/** What runs, in one line (the list's last column). */
export function commandLine(item: TrustItem): string {
  switch (item.kind) {
    case "mcp":
      return item.server.type === "local" ? item.server.command.map(quote).join(" ") : item.server.url;
    case "hook":
    case "verify":
      return item.command;
    case "lsp":
      return item.command.map(quote).join(" ");
    case "command":
      return item.template;
    case "plugin":
      return `${item.name}${item.version ? `@${item.version}` : ""}`;
    case "skill":
      return item.source;
    case "team_key":
      return `${item.account} ${item.key_fingerprint}`;
  }
}

/** Every field the TUI's detail view shows, as `[term, value]` rows (raw: the view escapes them). */
export function facts(entry: TrustEntry): [string, string][] {
  const item = entry.item;
  const rows: [string, string][] = [];
  const add = (term: string, value: string | null | undefined) => {
    if (value !== null && value !== undefined && value !== "") rows.push([term, value]);
  };
  switch (item.kind) {
    case "mcp": {
      const s = item.server;
      add("transport", s.type === "local" ? "stdio (local)" : "remote");
      if (s.type === "local") {
        add("command", s.command.map(quote).join(" "));
        add("cwd", s.cwd);
        envRows(s.environment, add);
      } else {
        add("url", s.url);
        add("headers", s.header_names.length ? `${s.header_names.join(", ")} (values not shown)` : null);
        add("headers hash", s.headers_hash);
      }
      add("timeout", s.timeout_ms ? `${s.timeout_ms} ms` : null);
      add("tools", s.include.length ? `only ${s.include.join(", ")}` : null);
      add("excluded", s.exclude.length ? s.exclude.join(", ") : null);
      add("required", s.required ? "yes: the session fails without it" : null);
      add("oauth", s.oauth ? "signs in with OAuth" : null);
      add("enabled", s.enabled ? null : "no (turned off where it is defined)");
      break;
    }
    case "hook":
      add("event", item.event);
      add("for tools", item.tools?.join(", "));
      add("command", item.command);
      add("timeout", `${item.timeout_ms} ms`);
      add("enabled", item.enabled ? null : "no");
      break;
    case "lsp": {
      add("command", item.command.map(quote).join(" "));
      envRows(item.env, add);
      add("extensions", item.extensions?.join(", "));
      add("initialization", item.initialization === null ? null : JSON.stringify(item.initialization));
      add("enabled", item.enabled ? null : "no");
      break;
    }
    case "verify":
      add("command", item.command);
      add("timeout", `${item.timeout_ms} ms`);
      break;
    case "command":
      add("template", item.template);
      add("shell", item.shell.map(quote).join(" "));
      add("agent", item.agent);
      break;
    case "plugin":
      add("plugin", `${item.name}${item.version ? ` ${item.version}` : ""}`);
      add("manifest", `sha256 ${item.manifest_hash}`);
      for (const [k, v] of Object.entries(item.items).sort()) add("item", `${k}: ${v}`);
      break;
    case "skill":
      add("source", item.source);
      add("trust level", item.trust_level);
      add("content", `sha256 ${item.content_hash}`);
      break;
    case "team_key":
      add("account", item.account);
      add("key", item.key_fingerprint);
      break;
  }
  add("cwd (resolved)", item.cwd_resolved);
  add("declared in", item.sources.join(", "));
  add("reads env", item.env_reads.length ? `${item.env_reads.join(", ")} (values not shown)` : null);
  for (const [path, hash] of Object.entries(item.files).sort()) {
    if (path === "") add("files", `not checked: ${hash}`);
    else add("file", /^[0-9a-f]{64}$/i.test(hash) ? `${path} (sha256 ${hash.slice(0, 12)}…)` : `${path}: ${hash}`);
  }
  add("hash", `sha256 ${entry.hash.slice(0, 16)}… of this definition`);
  return rows;
}

/** Top-level fields of two versions of an item that differ (named on a stale-hash refusal). */
export function changedFields(a: TrustItem, b: TrustItem): string[] {
  const keys = new Set([...Object.keys(a), ...Object.keys(b)]);
  return [...keys].filter((k) => JSON.stringify((a as Record<string, unknown>)[k]) !== JSON.stringify((b as Record<string, unknown>)[k]));
}

/** `trust/list` on this connection: the host records the time; decisions must come ≥ 300 ms later with its hashes. */
export async function listTrust(controller: Controller): Promise<void> {
  const s = slot.getState().slot;
  if (!s) return;
  trustView.setState((v) => ({ ...v, loading: true }));
  try {
    const result = await controller.request<TrustListResult>("trust/list", { slot: s });
    listedLocal = Date.now();
    trustView.setState((v) => ({ ...v, items: result.items, listedAt: result.listed_at_ms, loading: false }));
  } catch (error) {
    trustView.setState((v) => ({ ...v, loading: false, error: refusalText(error) }));
  }
}

/** Send the person's decision on `entry` with the hash that was shown. On a refusal the page lists again; a stale hash
 * reopens the detail with the fields that changed. Returns true when the host accepted it. */
export async function decide(controller: Controller, entry: TrustEntry, decision: TrustDecision): Promise<boolean> {
  trustView.setState((v) => ({ ...v, error: null, changed: [] }));
  // A Reject right after the list loaded would be refused as too soon: the person's choice is sent when the host's
  // wait is over (nothing else changes; approve buttons wait longer anyway).
  const wait = HOST_WAIT_MS - (Date.now() - listedLocal);
  if (wait > 0) await new Promise((r) => setTimeout(r, wait));
  try {
    await controller.send({ type: "trust_decide", kind: entry.item.kind, id: entry.item.id, hash: entry.hash, decision });
    await listTrust(controller);
    const items = trustView.getState().items ?? [];
    const next = items.find((e) => e.status === "pending" && keyOf(e) !== keyOf(entry));
    trustView.setState((v) => ({ ...v, open: null, focusAfter: next ? keyOf(next) : null }));
    return true;
  } catch (error) {
    const reason = error instanceof RpcError ? (error.data as { reason?: string } | undefined)?.reason : undefined;
    const text = refusalText(error);
    await listTrust(controller);
    const fresh = trustView.getState().items?.find((e) => keyOf(e) === keyOf(entry));
    trustView.setState((v) => ({
      ...v,
      error: text,
      changed: reason === "stale_hash" && fresh ? changedFields(entry.item, fresh.item) : [],
    }));
    return false;
  }
}

/** String lines the ask carries for this item (an installed skill's `skill_files`, `skill_findings`). */
export function askLines(entry: TrustEntry, key: string): string[] {
  const meta = entry.request.metadata;
  const v = meta && typeof meta === "object" && !Array.isArray(meta) ? (meta as Record<string, unknown>)[key] : undefined;
  return Array.isArray(v) ? v.filter((l): l is string => typeof l === "string") : typeof v === "string" ? [v] : [];
}
