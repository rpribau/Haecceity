// The knowledge explorer's data (UI-DESIGN-2 §9.8): the JSON of `/knowledge` and its verbs as the engine sends it in
// the command reply's `data`, written by hand from the Rust contract (crates/hae-knowledge/src/query.rs, types.rs;
// crates/hae-core/src/commands/knowledge.rs) and read defensively: a malformed row is dropped, never shown. Every
// label, text, path and line here is project or model text: the views show it through `visible`.

export type Origin = "det" | "model" | "user";

export interface Evidence {
  path: string | null;
  start: number | null;
  end: number | null;
  session: string | null;
  turn: number | null;
  message: number | null;
  commit: string | null;
}

/** `NodeRef`: a node as a list names it. */
export interface Ref {
  id: number;
  key: string;
  kind: string;
  label: string;
  /** `label (folder)` when another node of the same list has the same label (A-K3). */
  display: string | null;
  origin: Origin;
  evidence: Evidence;
  score: number;
  /** What the team store adds to a row (T100, `hae_knowledge::Team`): where a card or a pull request stands and how
   * old that is; a `links` member that is not a link (`proposed`, `unlinked`, `rejected`); whose a published chat is. */
  state?: string;
  link?: string;
  by?: string;
  /** In a group of an opened node: what the link rests on, when the store says it (T101-001). */
  why?: string;
}

/** `Node` (the fields the page reads). */
export interface KNode extends Omit<Ref, "score"> {
  level: number;
  text: string;
  /** Which extractor made it: `walk`, `tree-sitter`, `markdown`, `git`, `config`, `engine`, `model` … */
  source: string;
  confidence: number;
  observed_at: number;
  /** When the key was first inserted (store format 2; 0 when unknown). */
  first_seen_at: number;
  /** The session whose batch first inserted it; null for what a build read from the files or git. */
  added_session: string | null;
  /** `extra.language`, `extra.symbol_kind` when the extractor set them. */
  language: string | null;
  symbolKind: string | null;
  /** CH4: `model` on a note kept from what the model named (`extra.suggested_by`). */
  suggestedBy: string | null;
}

export interface Group {
  relation: string;
  outgoing: boolean;
  /** `dependency` for a package's dependencies, split out of its `contains` (A-K2). */
  kind: string | null;
  total: number;
  nodes: Ref[];
}

export interface Opened {
  kind: "opened";
  node: KNode;
  parents: Ref[];
  groups: Group[];
  evidence: Evidence[];
  notes: Ref[];
  /** CH3: for a chat, the commits that hold its work, each with its word (`made`, `carried`, `probable`). */
  commits: { commit: Ref; how: string; partly: Partly | null }[];
  /** PG3: for a chat, the line ranges of each file it changed (none: changed by paths only). */
  changed: { path: string; ranges: [number, number][] }[];
}

/** AR1: how much of a chat is proven in a commit it did not make: `runs` of `of` runs of lines, `lines` lines. */
export interface Partly {
  runs: number;
  of: number;
  lines: number;
}

export const partly = (v: unknown): Partly | null =>
  obj(v) && num(v.runs) && num(v.of) && num(v.lines) && v.runs > 0 ? { runs: v.runs, of: v.of, lines: v.lines } : null;

export type Answer =
  | Opened
  | { kind: "found"; text: string; hits: Ref[]; searched: number }
  | { kind: "path"; from: Ref; to: Ref; hops: [Ref, string, boolean][] }
  | { kind: "recent"; name: string; items: Ref[] }
  | { kind: "more"; node: Ref; group: Group; offset: number }
  | { kind: "ambiguous"; name: string; candidates: Ref[] }
  | { kind: "not_found"; name: string };

export interface Stats {
  nodes: number;
  edges: number;
  files: number;
  sessions: number;
  model_nodes: number;
  last_build_at: number | null;
  bytes_on_disk: number;
}

/** A connection counted between two level-0 nodes (`Overview.links`). */
export interface Link {
  from: string;
  to: string;
  relation: string;
  count: number;
}

/** `/knowledge` with no argument. */
export interface MapData {
  map: Stats;
  /** The workspace packages, the document areas, the model's topics, then `examples:.`, `history:.`, `conv:.`. */
  top: Ref[];
  /** Level-0 key → how many nodes it holds. */
  sizes: Record<string, number>;
  links: Link[];
  /** Level-0 key → the level-0 key it sits directly inside (a fixture package in `examples:.`, a nested area). */
  within: Record<string, string>;
  /** Expired entries still in the store (KRET: each deleted 90 days after it expired, or by `/knowledge purge`). */
  expired?: number;
}

/** `/knowledge show <key>`: the node's lines, scrubbed by the engine (at most 200). */
export interface Shown {
  key: string;
  path: string;
  start: number | null;
  end: number | null;
  lines: { n: number; text: string }[];
  truncated: boolean;
}

export type TierState = "on" | "off" | "over_budget" | "stopped";

export interface StatusData {
  stats: Stats;
  budget: { tokens: number; calls: number };
  tier: { state: TierState; last: string | null; rejected_items: number };
}

type Obj = Record<string, unknown>;
const obj = (v: unknown): v is Obj => typeof v === "object" && v !== null && !Array.isArray(v);
const num = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v);
const str = (v: unknown): v is string => typeof v === "string";
const optStr = (v: unknown) => (str(v) ? v : null);
const optNum = (v: unknown) => (num(v) ? v : null);
const orZero = (v: unknown) => (num(v) ? v : 0);

export function evidence(v: unknown): Evidence {
  const e = obj(v) ? v : {};
  return {
    path: optStr(e.path),
    start: optNum(e.start),
    end: optNum(e.end),
    session: optStr(e.session),
    turn: optNum(e.turn),
    message: optNum(e.message),
    commit: optStr(e.commit),
  };
}

const ORIGINS: readonly string[] = ["det", "model", "user"];

export function ref(v: unknown): Ref | null {
  if (!obj(v) || !num(v.id) || !str(v.key) || !str(v.kind) || !str(v.label) || !ORIGINS.includes(v.origin as string)) return null;
  return {
    id: v.id,
    key: v.key,
    kind: v.kind,
    label: v.label,
    display: optStr(v.display),
    origin: v.origin as Origin,
    evidence: evidence(v.evidence),
    score: orZero(v.score),
    ...(str(v.state) && { state: v.state }),
    ...(str(v.link) && { link: v.link }),
    ...(str(v.by) && { by: v.by }),
    ...(str(v.why) ? { why: v.why } : {}),
  };
}

export const refs = (v: unknown): Ref[] => (Array.isArray(v) ? v.map(ref).filter((r): r is Ref => r !== null) : []);

function group(g: Obj): Group | null {
  if (!str(g.relation)) return null;
  return { relation: g.relation, outgoing: g.outgoing === true, kind: optStr(g.kind), total: orZero(g.total), nodes: refs(g.nodes) };
}

function node(n: unknown): KNode | null {
  const head = ref(obj(n) ? { ...n, score: 0 } : null);
  if (!head || !obj(n)) return null;
  const extra = obj(n.extra) ? n.extra : {};
  const { score: _, ...rest } = head;
  return {
    ...rest,
    level: num(n.level) ? n.level : 2,
    text: str(n.text) ? n.text : "",
    source: str(n.source) ? n.source : "",
    confidence: num(n.confidence) ? n.confidence : 1,
    observed_at: orZero(n.observed_at),
    first_seen_at: orZero(n.first_seen_at),
    added_session: optStr(n.added_session),
    language: optStr(extra.language),
    symbolKind: optStr(extra.symbol_kind),
    suggestedBy: optStr(extra.suggested_by),
  };
}

/** An `Answer` from the reply's JSON, or null when it is not one (a malformed row inside is dropped). */
export function parseAnswer(v: unknown): Answer | null {
  if (!obj(v)) return null;
  switch (v.kind) {
    case "opened": {
      const n = node(obj(v.node) && obj(v.team) ? { ...v.node, ...v.team } : v.node);
      if (!n) return null;
      const groups = (Array.isArray(v.groups) ? v.groups : []).filter(obj).map(group).filter((g): g is Group => g !== null);
      const ev = Array.isArray(v.evidence) ? v.evidence.filter(obj).map(evidence) : [];
      const commits = (Array.isArray(v.commits) ? v.commits : []).flatMap((c) => {
        const r = obj(c) ? ref(c.commit) : null;
        return r && obj(c) && str(c.how) ? [{ commit: r, how: c.how, partly: partly(c.partly) }] : [];
      });
      const changed = (Array.isArray(v.changed) ? v.changed : []).flatMap((c) => {
        if (!obj(c) || !str(c.path)) return [];
        const ranges = (Array.isArray(c.ranges) ? c.ranges : []).filter((r): r is [number, number] => Array.isArray(r) && r.length === 2 && r.every(num));
        return [{ path: c.path, ranges }];
      });
      return { kind: "opened", node: n, parents: refs(v.parents), groups, evidence: ev, notes: refs(v.notes), commits, changed };
    }
    case "found":
      return str(v.text) ? { kind: "found", text: v.text, hits: refs(v.hits), searched: orZero(v.searched) } : null;
    case "path": {
      const from = ref(v.from);
      const to = ref(v.to);
      if (!from || !to) return null;
      const hops = (Array.isArray(v.hops) ? v.hops : []).flatMap((h): [Ref, string, boolean][] => {
        const r = Array.isArray(h) ? ref(h[0]) : null;
        return r && Array.isArray(h) && str(h[1]) ? [[r, h[1], h[2] === true]] : [];
      });
      return { kind: "path", from, to, hops };
    }
    case "more": {
      const n = ref(v.node);
      const g = obj(v.group) ? group(v.group) : null;
      return n && g ? { kind: "more", node: n, group: g, offset: orZero(v.offset) } : null;
    }
    case "recent":
      return str(v.name) ? { kind: "recent", name: v.name, items: refs(v.items) } : null;
    case "ambiguous":
      return str(v.name) ? { kind: "ambiguous", name: v.name, candidates: refs(v.candidates) } : null;
    case "not_found":
      return str(v.name) ? { kind: "not_found", name: v.name } : null;
    default:
      return null;
  }
}

function stats(v: unknown): Stats | null {
  if (!obj(v) || !num(v.nodes) || !num(v.edges)) return null;
  return {
    nodes: v.nodes,
    edges: v.edges,
    files: orZero(v.files),
    sessions: orZero(v.sessions),
    model_nodes: orZero(v.model_nodes),
    last_build_at: optNum(v.last_build_at),
    bytes_on_disk: orZero(v.bytes_on_disk),
  };
}

function numbers(v: unknown): Record<string, number> {
  const out: Record<string, number> = {};
  if (obj(v)) for (const [k, n] of Object.entries(v)) if (num(n)) out[k] = n;
  return out;
}

function strings(v: unknown): Record<string, string> {
  const out: Record<string, string> = {};
  if (obj(v)) for (const [k, s] of Object.entries(v)) if (str(s)) out[k] = s;
  return out;
}

export function parseMap(v: unknown): MapData | null {
  const map = obj(v) ? stats(v.map) : null;
  if (!map || !obj(v)) return null;
  const links = (Array.isArray(v.links) ? v.links : []).flatMap((l): Link[] =>
    obj(l) && str(l.from) && str(l.to) && str(l.relation) && num(l.count) ? [{ from: l.from, to: l.to, relation: l.relation, count: l.count }] : [],
  );
  return { map, top: refs(v.top), sizes: numbers(v.sizes), links, within: strings(v.within), ...(num(v.expired) && v.expired > 0 ? { expired: v.expired } : {}) };
}

export function parseShow(v: unknown): Shown | null {
  const s = obj(v) && obj(v.show) ? v.show : null;
  if (!s || !str(s.key) || !str(s.path) || !Array.isArray(s.lines)) return null;
  const lines = s.lines.flatMap((l): Shown["lines"] => (obj(l) && num(l.n) && str(l.text) ? [{ n: l.n, text: l.text }] : []));
  return { key: s.key, path: s.path, start: optNum(s.start), end: optNum(s.end), lines, truncated: s.truncated === true };
}

const TIER_STATES: readonly string[] = ["on", "off", "over_budget", "stopped"];

export function parseStatus(v: unknown): StatusData | null {
  if (!obj(v)) return null;
  const s = stats(v.stats);
  if (!s) return null;
  const budget = obj(v.budget) ? v.budget : {};
  const tier = obj(v.tier) ? v.tier : {};
  return {
    stats: s,
    budget: { tokens: orZero(budget.tokens), calls: orZero(budget.calls) },
    tier: {
      state: TIER_STATES.includes(tier.state as string) ? (tier.state as TierState) : "off",
      last: optStr(tier.last),
      rejected_items: orZero(tier.rejected_items),
    },
  };
}

// ---------------------------------------------------------------- words

/** Who put a thing in the map, as a person can tell them apart (Design §4.3: blue for a conversation, violet dashed
 * for the model; files and git are ink). */
export type Prov = "files" | "git" | "conv" | "model" | "you";

const CONV_KINDS = new Set(["conversations", "session", "turn", "call", "verdict", "message"]);

export function provOf(r: { kind: string; origin: Origin; evidence: Evidence; source?: string }): Prov {
  if (r.origin === "model") return "model";
  if (r.origin === "user") return "you";
  if (r.source === "engine" || CONV_KINDS.has(r.kind)) return "conv";
  if (r.source === "git" || r.kind === "commit" || r.kind === "history") return "git";
  return "files";
}

export const PROV_NAME: Record<Prov, string> = {
  files: "Extracted from the files",
  git: "Read from git",
  conv: "Observed in a conversation",
  model: "Proposed by the model",
  you: "Added by you",
};

export const KIND_NAME: Record<string, string> = {
  concept: "Concept",
  package: "Package",
  doc_area: "Document area",
  conversations: "Conversations",
  topic: "Topic",
  examples: "Fixtures and examples",
  history: "History",
  module: "Module",
  document: "Document",
  session: "Session",
  decision: "Decision",
  problem: "Problem",
  file: "File",
  symbol: "Symbol",
  heading: "Heading",
  config_key: "Config key",
  dependency: "Dependency",
  commit: "Commit",
  turn: "Turn",
  call: "Tool call",
  verdict: "Verdict",
  memory_entry: "Memory entry",
  fact: "Fact",
  span: "Cited lines",
  message: "Message",
  bucket: "Group",
  more: "More",
  // KNOWLEDGE-CORE-2 §3.2 (the team store); `lead_concept` is the store's `concept` (tree.ts).
  organization: "Organization",
  team: "Team",
  lead_concept: "Team concept",
  person: "Person",
  repository: "Repository",
  card: "Card",
  directive: "Directive",
  forge: "Forge",
  account: "Account",
  branch: "Branch",
  pull_request: "Pull request",
  issue: "Issue",
  project: "Project",
  // CHATS-IN-ONTOLOGY §3.1 (CH1).
  mcp_server: "MCP server",
  web_page: "Web page",
};

export const kindName = (kind: string) => KIND_NAME[kind] ?? kind.replace(/_/g, " ");

/** A relation in words, by direction: `[outgoing, incoming]`. */
const REL_NAME: Record<string, [string, string]> = {
  contains: ["contains", "part of"],
  defines: ["defines", "defined in"],
  calls: ["calls", "called by"],
  references: ["mentions", "mentioned by"],
  imports: ["imports", "imported by"],
  configures: ["configures", "configured by"],
  touches: ["touched", "touched by"],
  ran: ["ran", "run by"],
  about: ["about", "talked about in"],
  records: ["records", "recorded in"],
  supports: ["cites", "cited by"],
  groups: ["groups", "grouped in"],
  supersedes: ["supersedes", "superseded by"],
  same_as: ["same as", "same as"],
  depends_on: ["depends on", "used by"],
  member_of: ["member of", "has member"],
  has_account: ["has account", "account of"],
  hosted_on: ["hosted on", "hosts"],
  in_repository: ["in repository", "holds"],
  targets: ["targets", "targeted by"],
  closes: ["closes", "closed by"],
  works_on: ["works on", "worked on by"],
  links: ["linked to card", "linked from"],
  authored: ["authored", "authored by"],
  applies_to: ["applies to", "under directive"],
  pinned: ["pinned", "pinned by"],
  produced: ["produced", "produced in"],
};

export function relWords(relation: string, outgoing: boolean): string {
  const w = REL_NAME[relation];
  return w ? w[outgoing ? 0 : 1] : `${relation.replace(/_/g, " ")}${outgoing ? "" : ", incoming"}`;
}

export const count = (n: number) => n.toLocaleString("en-US");

export function plural(word: string, n: number): string {
  if (n === 1) return word;
  if (word.endsWith("y") && !/[aeiou]y$/.test(word)) return `${word.slice(0, -1)}ies`;
  if (word.endsWith("s")) return word;
  return `${word}s`;
}

/** Unix seconds as `YYYY-MM-DD HH:MM UTC`. */
export function when(seconds: number): string {
  return `${new Date(seconds * 1000).toISOString().slice(0, 16).replace("T", " ")} UTC`;
}

/** Where a thing is, as a short line: `path:start–end`, `commit abc1234`, or the session and turn. */
export function whereText(e: Evidence): string {
  if (e.path) return e.start !== null ? `${e.path}:${e.start}${e.end !== null && e.end !== e.start ? `–${e.end}` : ""}` : e.path;
  if (e.commit) return `commit ${e.commit.slice(0, 7)}`;
  if (e.session) return `session ${e.session}${e.turn !== null ? ` · turn ${e.turn}` : ""}`;
  return "";
}
