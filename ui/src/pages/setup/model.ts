// The guided set-up's rules as plain functions (V0.3.1.md §5.1, §5.6; the mock docs/design/ui-mock-3/setup.js): the
// rows of step 1 in their order with "Ready now" first, each row's state in words (presence only: no character of a
// key ever reaches the page), the host a check goes to, the key prefixes of other providers, and the model step's
// list. Everything a provider, a local server or the config sent is shown through `visible` by the caller.
import type { ModelChoice, Reading, SetupModelsResult, SetupProvider } from "../../gen";

/** The row "A local server" stands for the keyless built-ins on this machine. */
export const LOCAL_ROW = "local";

export type Row = { kind: "provider"; p: SetupProvider } | { kind: "local"; servers: SetupProvider[] };

/** Step 1's rows (§5.1): the four key providers, one row for the local servers, the Claude plan (last of the
 * built-ins), then the providers of the person's own config that need a key. */
export function rows(providers: SetupProvider[]): Row[] {
  const locals = providers.filter((p) => p.local);
  const claude = providers.filter((p) => p.cli != null);
  // a keyless provider elsewhere than this machine is set in the config file, not here
  const keyed = providers.filter((p) => !p.local && p.cli == null && p.key !== "not_needed");
  return [
    ...keyed.slice(0, 4).map((p): Row => ({ kind: "provider", p })),
    ...(locals.length ? [{ kind: "local", servers: locals } as Row] : []),
    ...claude.map((p): Row => ({ kind: "provider", p })),
    ...keyed.slice(4).map((p): Row => ({ kind: "provider", p })),
  ];
}

/** Usable now, before anything is asked: a key from any source, or a found `claude`. A local server is never ready
 * before the person asked to look. */
export const ready = (r: Row): boolean =>
  r.kind === "provider" && (r.p.cli != null ? r.p.cli === "found" : r.p.key === "set");

/** "Ready now" first, the rest in their order (the Claude plan stays last of the rest). */
export function grouped(providers: SetupProvider[]): { now: Row[]; rest: Row[] } {
  const all = rows(providers);
  return { now: all.filter(ready), rest: all.filter((r) => !ready(r)) };
}

const DAY = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short" });
/** `21 Dec`: when a key in the key file was saved. */
export const savedOn = (ms: number) => DAY.format(new Date(ms));

/** The variable(s) a key is read from, as the person would write them. */
export const varsOf = (p: SetupProvider) => p.key_vars.join(" or ");

/** A row's state in words (§5.1 "State shown before anything is asked"). */
export function stateWords(p: SetupProvider): { text: string; code?: string; after?: string } {
  if (p.cli != null) return { text: p.cli === "found" ? "claude found" : "claude not found" };
  if (p.key === "not_needed") return { text: "No key needed" };
  switch (p.key_source) {
    case "env":
      return { text: "Key provided by this computer (", code: varsOf(p), after: ")" };
    case "config":
      return { text: "Key written in your settings file" };
    case "file":
      return { text: p.saved_at_ms ? `Key saved ${savedOn(p.saved_at_ms)}` : "Key saved" };
  }
  if (p.key === "set") return { text: "Key set" };
  // A provider of your own that names no variable is used without a key.
  return { text: p.key_vars.length ? "Needs a key" : "No key saved" };
}

/** The host a check or a saved key's requests go to, as a person reads it (`api.openai.com`; a plain `http` origin
 * keeps its scheme, so it is never mistaken for an encrypted one). */
export function hostOf(p: SetupProvider): string {
  const h = p.host ?? "";
  return h.startsWith("https://") ? h.slice("https://".length) : h || p.label;
}

/** Public prefixes of keys of other providers (FR3's table): a key that starts like one is pointed out before it is
 * sent. Never a key, only how keys of that company begin. */
export const PREFIXES: [prefix: string, provider: string, label: string][] = [
  ["nvapi-", "nvidia", "NVIDIA"],
  ["sk-ant-", "anthropic", "Anthropic"],
  ["sk-or-", "openrouter", "OpenRouter"],
];

/** The provider label a key looks like it belongs to, when that is another provider than `provider`. */
export function looksLike(key: string, provider: string): string | null {
  const hit = PREFIXES.find(([pre]) => key.startsWith(pre));
  return hit && hit[1] !== provider ? hit[2] : null;
}

/** The failures after which "Save anyway" is offered: the network kinds and 429, never a refused key (§5.5). */
export const SAVE_ANYWAY = new Set(["no_network", "proxy", "tls", "rate_limited"]);

/** A check's error: the kind's words, then what the provider said (FR2 deviation 12: one `\n` between them). */
export function failure(result: SetupModelsResult): { words: string; said: string | null } {
  const text = result.error ?? "The check failed.";
  const at = text.indexOf("\n");
  return at < 0 ? { words: text, said: null } : { words: text.slice(0, at), said: text.slice(at + 1) || null };
}

/** How the config reads a reference (`Config::parse_model_ref`): `provider/model` when the first segment is a
 * provider id, else the whole string on NVIDIA; on NVIDIA a remainder without `/` keeps its vendor segment. */
function parseRef(reference: string, ids: string[]): [string, string] {
  const at = reference.indexOf("/");
  const first = reference.slice(0, at);
  const rest = reference.slice(at + 1);
  if (at > 0 && rest && ids.includes(first)) return first === "nvidia" && !rest.includes("/") ? [first, reference] : [first, rest];
  return ["nvidia", reference];
}

/** The model reference saved as `model`: the shortest one the config reads back as this provider and id
 * (`Config::model_ref`): `nvidia/nemotron-…` on NVIDIA stays as it is, `openai/gpt-5` on OpenRouter becomes
 * `openrouter/openai/gpt-5`. `ids` are the provider ids the config knows. */
export function refOf(provider: string, id: string, ids: string[]): string {
  const [p, m] = parseRef(id, ids);
  return provider === "nvidia" && p === provider && m === id ? id : `${provider}/${id}`;
}

/** Step 4's list: where it came from and how many leading ids are measured ones. */
export interface ModelList {
  models: string[];
  measured: number;
  /** Who listed it, for the count line ("listed by NVIDIA now", "built in"). */
  from: "provider" | "builtin" | "local";
}

/** The built-in list of a provider (the picker's `models/list`), when the person skipped the check. */
export function builtinList(provider: string, models: ModelChoice[], ids: string[]): ModelList {
  // a choice's id is its reference: the provider's own id is what `refOf` turns back into it
  const own = (ref: string) => (refOf(provider, ref, ids) === ref ? ref : ref.slice(provider.length + 1));
  return { models: models.filter((m) => m.provider === provider).map((m) => own(m.id)), measured: 0, from: "builtin" };
}

/** What the model list shows for a filter: the hits (at most `cap` drawn), and whether the text is offered as an id
 * of its own (nothing matches it). */
export function filtered(list: ModelList, filter: string, cap = 60) {
  const f = filter.trim().toLowerCase();
  const hits = list.models.map((id, i) => ({ id, measured: i < list.measured })).filter((m) => !f || m.id.toLowerCase().includes(f));
  return { shown: hits.slice(0, cap), more: Math.max(0, hits.length - cap), total: hits.length, typed: f && !hits.length ? filter.trim() : null };
}

/** The reading phases a line is drawn for, and their words; `done` and `off` draw nothing. */
export const PHASE_WORDS: Partial<Record<Reading["phase"], string>> = {
  files: "Files",
  history: "Git history",
  memory: "Memory files",
  sessions: "Past sessions",
};

/** Still reading: the page polls `setup/status` every 2 s while this holds. */
export const reading = (r: Reading | undefined) => !!r && r.phase in PHASE_WORDS;
