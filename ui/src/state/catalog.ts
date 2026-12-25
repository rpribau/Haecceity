// Settings › Connections › Add a server (0.3.1 §4.6, MC4): where the flow is, what the host answered, and the words
// for every refusal. The host is the gate (MC3: a paired, interactive connection; `catalog/get` showed this entry,
// 300 ms or more before the add; the hash it served): the page only sends a person's choices (a registry name, a
// version, a remote's index, variable names, a local name), never an address, a header, an entry or a value. Every
// string here came from the registry or the host: the views show it through `visible`.
import type { CatalogAddResult, CatalogRefusal, CatalogSearchResult } from "../gen";
import { catalogSearch, RpcError, type Requester } from "../wire/client";
import { pages } from "./dialogs";
import { createStore } from "./store";

/** The registry the host reads unless `mcp_catalog.url` names another (the page learns the other from `source`). */
export const DEFAULT_SOURCE = "registry.modelcontextprotocol.io";
/** The host's query bounds (MC3: 3 to 64 characters after trimming). */
export const QUERY_MIN = 3;
export const QUERY_MAX = 64;
/** A local name (MC3's gate, `bad_name`) and a variable name (MC1's `entry`: the catalog's own `MCP_` namespace, T54-003). */
export const LOCAL_NAME = /^[A-Za-z0-9_-]{1,32}$/;
export const VAR_NAME = /^MCP_[A-Z0-9_]{0,60}$/;

export type Screen = "search" | "recipe" | "done" | "removed";

export interface CatalogState {
  /** null: Connections itself; otherwise the screen that replaces its body. */
  screen: Screen | null;
  /** The submitted search ("" before any): nothing is asked until the person submits. */
  query: string;
  searching: boolean;
  results: CatalogSearchResult | null;
  /** Why the search did not answer, in words; `retry` when asking again may help. */
  error: { text: string; retry: boolean } | null;
  /** The registry the last answer came from. */
  source: string;
  /** The record the recipe shows; `back` is where its back link goes. */
  open: { name: string; version: string; back: "results" | "connections" } | null;
  /** What the last add wrote, with the registry name and version it came from and the variables it names unset. */
  added: (CatalogAddResult & { name: string; version: string; unset: string[]; signIn: boolean }) | null;
  /** Servers this page added since the page loaded, until removed (Connections lists them before a new chat does). */
  fresh: { local_name: string; name: string; version: string; file: string }[];
  /** Servers this page removed: the open chat keeps one until a new chat loads the config without it. */
  gone: string[];
  /** Local names whose registry record no longer hashes as when they were added (seen when their recipe opened). */
  changed: string[];
}

const EMPTY: CatalogState = { screen: null, query: "", searching: false, results: null, error: null, source: DEFAULT_SOURCE, open: null, added: null, fresh: [], gone: [], changed: [] };
export const catalogView = createStore<CatalogState>({ ...EMPTY });

/** Leaving Connections (another section, another place) closes the flow; the search is kept for the session. */
pages.subscribe(() => {
  const p = pages.getState();
  if (catalogView.getState().screen !== null && (p.page !== "settings" || p.tab !== "connections")) catalogView.setState((s) => ({ ...s, screen: null }));
});

export const showScreen = (screen: Screen | null) => catalogView.setState((s) => ({ ...s, screen }));

/** Why the query cannot be sent, in words; null when it can. */
export function queryProblem(text: string): string | null {
  const t = text.trim();
  if (t.length < QUERY_MIN) return `${QUERY_MIN} characters at least: the registry needs them`;
  if (t.length > QUERY_MAX) return `${QUERY_MAX} characters at most`;
  return null;
}

/** `catalog/search` on the person's submit (never as they type). A late answer to an older query is dropped. */
export async function search(c: Requester, query: string): Promise<void> {
  const q = query.trim();
  if (queryProblem(q)) return;
  catalogView.setState((s) => ({ ...s, query: q, searching: true, results: null, error: null }));
  try {
    const results = await catalogSearch(c, { query: q });
    if (catalogView.getState().query === q) catalogView.setState((s) => ({ ...s, searching: false, results, source: results.source || s.source }));
  } catch (e) {
    if (catalogView.getState().query === q) catalogView.setState((s) => ({ ...s, searching: false, error: { text: refusalWords(e), retry: retryable(e) } }));
  }
}

/** Asking again may help: the registry did not answer or answered something unreadable. A bad query (a token, the
 * length) and a refusal of this page do not change by asking again. */
export function retryable(e: unknown): boolean {
  return e instanceof RpcError && e.code === -32021 && (e.data as { reason?: string } | undefined)?.reason === "registry" && !urlRefused(e);
}

/** The host refused `mcp_catalog.url` itself and asked no registry (T54-012): its message comes as `catalog: …`. */
const URL_REFUSED = "mcp_catalog.url is refused";
const urlRefused = (e: unknown) => said(e).includes(URL_REFUSED);

/** The `data.reason` of a -32021 refusal, else null. */
export function reasonOf(e: unknown): CatalogRefusal | null {
  if (!(e instanceof RpcError) || e.code !== -32021) return null;
  return ((e.data as { reason?: CatalogRefusal } | undefined)?.reason ?? null) as CatalogRefusal | null;
}

/** The host's own sentence (already escaped there; the view escapes it again). */
const said = (e: unknown) => (e instanceof RpcError || e instanceof Error ? e.message : String(e));

/** A refused `catalog/*` call in words (MC4's `refusalText`): what happened and what to do. */
export function refusalWords(e: unknown): string {
  const reason = reasonOf(e);
  const message = said(e);
  switch (reason) {
    case "disabled":
      return 'The registry is off: turn on "Look for servers in the registry" in Settings › Connections. Nothing was sent.';
    case "not_paired":
      return "This window cannot add servers: only a paired browser window a person reads can. Open a new link from hae serve.";
    case "get_required":
    case "too_soon":
      return "The record was not on screen long enough before adding. It has been read again: read it to the end, then add.";
    case "stale_recipe":
      return "The registry changed this record after you read it. What is below is the record as it is now: read it again before adding.";
    case "not_addable":
      return `This server cannot be added from here: ${message}.`;
    case "bad_name":
      return message.includes("was not added from the catalog") // the host's words name a terminal command
        ? "This server is no longer as the registry added it. Open it by its name in Connections and use Remove there."
        : "That name cannot be used: letters, digits, - and _, 32 at most.";
    case "name_taken":
      return "That name is taken in your settings: choose another.";
    case "bad_variable":
      return `${message}.`;
    case "file_refused":
      return `Nothing was written: ${message}.`;
    case "registry":
      if (urlRefused(e)) return `${message.slice(message.indexOf("mcp_catalog.url"))}.`;
      return `The registry did not answer as expected: ${message}.`;
    default:
      return message;
  }
}

/** The publisher's account or domain and its kind, from the host's `verified_by` ("GitHub account acme",
 * "domain example.org"); anything else is shown whole. */
export function ownerOf(verifiedBy: string): { owner: string; kind: string } {
  const m = /^(GitHub account|domain) (.+)$/.exec(verifiedBy);
  return m ? { owner: m[2]!, kind: m[1]! } : { owner: verifiedBy, kind: "" };
}

/** What the registry checked about a name, as the host builds `verified_by` (MC1): `io.github.<user>/…` is that
 * GitHub account, any other reverse-DNS namespace that domain. Shown, never used to decide anything. */
export function verifiedOf(name: string): { owner: string; kind: string } {
  const ns = name.split("/")[0] ?? name;
  if (ns.startsWith("io.github.")) return { owner: ns.slice("io.github.".length), kind: "GitHub account" };
  return { owner: ns.split(".").reverse().join("."), kind: "domain" };
}

/** How long ago `iso` was, in words; "" when it is not a date. */
export function ago(iso: string | null | undefined, now = Date.now()): string {
  const t = iso ? Date.parse(iso) : NaN;
  if (Number.isNaN(t)) return "";
  const days = Math.max(0, Math.floor((now - t) / 86_400_000));
  if (days === 0) return "today";
  if (days === 1) return "yesterday";
  if (days < 60) return `${days} days ago`;
  if (days < 730) return `${Math.round(days / 30)} months ago`;
  return `${Math.round(days / 365)} years ago`;
}

/** T54-008: two local names clash when they read the same without ASCII case, or one is the other and `_` (the host's `names_clash`). */
export function namesClash(a: string, b: string): boolean {
  const lower = (s: string) => s.replace(/[A-Z]+/g, (m) => m.toLowerCase());
  const x = lower(a);
  const y = lower(b);
  return x === y || x.startsWith(`${y}_`) || y.startsWith(`${x}_`);
}

/** The local name the page proposes: the registry name's last part, made a valid name, `-2`… when it clashes. */
export function localNameFor(name: string, taken: string[]): string {
  const base = (name.split("/").pop() ?? "").replace(/[^A-Za-z0-9_-]/g, "-").slice(0, 32) || "server";
  const free = (c: string) => !taken.some((t) => namesClash(t, c));
  if (free(base)) return base;
  for (let i = 2; i < 100; i++) {
    const next = `${base.slice(0, 32 - String(i).length - 1)}-${i}`;
    if (free(next)) return next;
  }
  return base;
}

/** Why a local name cannot be used, in words; null when it can (the host checks again: `bad_name`, `name_taken`). */
export function localNameProblem(name: string, taken: string[]): string | null {
  if (!LOCAL_NAME.test(name)) return "Letters, digits, - and _, 32 at most";
  if (taken.some((t) => namesClash(t, name))) return `${name} is taken in your settings`;
  return null;
}

/** The variables an entry names (`{env:NAME}`) whose value is not set where hae serve runs (`set` of the get). */
export function unsetVars(vars: Record<string, string>, set: Record<string, boolean>): string[] {
  return [...new Set(Object.values(vars).filter((v) => v && !set[v]))];
}

/** The address's relation to the publisher, in words (MOCKS-031 decision 5). */
export function addressWords(host: string, inNamespace: boolean, name: string): string {
  const v = verifiedOf(name);
  if (inNamespace) return `${host}, under ${v.owner}`;
  if (v.kind === "GitHub account") return `${host}: a GitHub account does not show who runs it`;
  return `${host}, outside ${v.owner}`;
}

/** The add button's reason in words: the gesture gate's (TrustGate, worded for adding), then the person's choices. */
export function addReason(gateReason: string | null, problems: string[]): string | null {
  if (gateReason) return gateReason.replace("of the details to approve", "to add").replace("Approving", "Adding");
  return problems[0] ?? null;
}
