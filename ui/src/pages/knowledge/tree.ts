// The part of the store the explorer has loaded, as the tree a person navigates (UI-DESIGN-2 §9.2-9.3): the five
// concepts from `/knowledge` (`top`, `sizes`, `links`, `within`), then whatever `open` and `more` answered. Nothing
// here asks the wire; `Explorer.tsx` does and hands the answers in. Plain data and functions so layout.ts and the
// tests can use it without React.
import type { ChatRecord } from "./chats";
import type { Evidence, KNode, Link, MapData, Opened, Origin, Ref, Stats } from "./data";

export interface Concept {
  key: string;
  label: string;
  text: string;
  /** The store node that holds its members (`open` it), or null when the members come from `top`. */
  store: string | null;
  /** Its place on the first screen. */
  center: [number, number];
}

/** What a map is made of (KNOWLEDGE-CORE-2 §4.3, §10.3): its concepts, which concept a level-0 kind hangs from, and
 * (a team map) which kinds a node opens to, whatever the relation; without `opensTo` a node opens to what it contains
 * and defines. */
export interface ConceptSet {
  concepts: readonly Concept[];
  home: (kind: string) => string | null;
  opensTo?: Record<string, readonly string[]>;
  /** The team store's map: read only, no lines, no sessions of this machine, no path or search on the wire. */
  team?: boolean;
}

/** The five concepts on the first screen, in their pentagon order. Code and Documents are groupings of `top`;
 * the other three are store nodes since UID-W4. */
export const CONCEPTS: readonly Concept[] = [
  { key: "concept:code", label: "Code", text: "Packages, their modules, files and symbols.", store: null, center: [0, 0] },
  { key: "concept:docs", label: "Documents", text: "Markdown documents by folder, with their headings.", store: null, center: [330, -150] },
  { key: "conv:.", label: "Conversations", text: "Sessions with Haecceity, their turns and tool calls, and what the model named from them.", store: "conv:.", center: [-330, -150] },
  { key: "history:.", label: "History", text: "The commits read from git and the files each touched.", store: "history:.", center: [-250, 230] },
  {
    key: "examples:.",
    label: "Fixtures and examples",
    text: "Packages and documents under tests, fixtures, eval starters and bench outputs, kept apart from the real ones.",
    store: "examples:.",
    center: [270, 230],
  },
];

/** The project's map: the five concepts above. */
export const PROJECT_SET: ConceptSet = {
  concepts: CONCEPTS,
  home: (kind) => (kind === "package" ? "concept:code" : kind === "doc_area" ? "concept:docs" : kind === "topic" || kind === "conversations" ? "conv:." : null),
};

export interface TNode {
  key: string;
  /** CH6/CH5: a chat's pieces shared with the team (`open`'s `data.shared`, the piece ids). */
  shared?: string[];
  /** PG3: what the engine says of a chat's work record (`open`'s `data.record`); null without a team. */
  record?: ChatRecord | null;
  /** The store kind, or `concept`, `bucket` (a package's dependencies), `more` (the rest of a ring). */
  kind: string;
  label: string;
  display: string | null;
  /** The store id (what `/knowledge reject` takes); null for the page's own nodes. */
  id: number | null;
  origin: Origin;
  evidence: Evidence;
  /** The store level (0 for packages, areas, topics …); -1 for concepts and buckets. */
  level: number;
  /** The whole node, once `open` answered for it. */
  node: KNode | null;
  /** Its last `open` answer (its connections). */
  opened: Opened | null;
  /** Its children in the tree, in the store's order, as loaded so far. */
  kids: string[];
  /** Whether `open` has answered for it (its first children and the real totals are known). */
  loaded: boolean;
  /** How many children the store has (`contains`/`defines` out, plus one for the dependencies group). */
  total: number;
  /** How many dependencies (for a package) the store has. */
  deps: number;
  /** Descendants, for a level-0 node or a concept (`sizes`); 0 when unknown. */
  size: number;
}

const blank: Evidence = { path: null, start: null, end: null, session: null, turn: null, message: null, commit: null };

/** The structure a person walks down: what a node contains and defines (dependencies apart), and what a topic
 * groups (the decisions, problems and facts the model named under it). */
const structuralOf = (owner: string) => (g: { relation: string; outgoing: boolean; kind: string | null }) =>
  g.outgoing && g.kind === null && (g.relation === "contains" || g.relation === "defines" || (owner === "topic" && g.relation === "groups"));

const bucketKey = (key: string) => `deps:${key}`;

export class KnowledgeTree {
  readonly nodes = new Map<string, TNode>();
  readonly parent = new Map<string, string>();
  /** Keys the person rejected (or is about to: the Undo window): gone from every list and drawing. */
  readonly rejected = new Set<string>();
  /** Keys a session added (`knowledge_updated.added`) since the page opened. */
  readonly added = new Set<string>();
  readonly stats: Stats;
  /** Links drawn between members of one concept: package → package by dependency; in a team's map card → card and
   * repository → repository; in Me project → project. */
  readonly mapLinks: [string, string][];
  /** What a link of the page's own nodes says (Me's projects), by `from to`. */
  readonly linkWords = new Map<string, string>();
  /** Connections between two concepts: the count and the relation that dominates. */
  readonly conceptLinks: { a: string; b: string; count: number; relation: string }[];
  private readonly within: Record<string, string>;
  readonly set: ConceptSet;
  private readonly conceptKeys: Set<string>;
  /** Nodes the page made from a view (Me's projects): never asked of the store. */
  readonly local = new Set<string>();

  constructor(map: MapData, set: ConceptSet = PROJECT_SET) {
    this.set = set;
    this.conceptKeys = new Set(set.concepts.map((c) => c.key));
    this.stats = map.map;
    this.within = map.within;
    for (const c of set.concepts) {
      this.nodes.set(c.key, {
        key: c.key,
        kind: "concept",
        label: c.label,
        display: null,
        id: null,
        origin: "det",
        evidence: blank,
        level: -1,
        node: null,
        opened: null,
        kids: [],
        loaded: c.store === null,
        total: 0,
        deps: 0,
        size: 0,
      });
    }
    for (const r of map.top) {
      if (this.isConcept(r.key)) {
        const c = this.nodes.get(r.key)!;
        c.id = r.id;
        continue;
      }
      this.add(r);
      const p = this.levelZeroParent(r.key, r.kind);
      if (p) this.adopt(p, r.key);
    }
    for (const c of set.concepts) {
      const t = this.nodes.get(c.key)!;
      t.total = t.kids.length;
      t.size = c.store ? (map.sizes[c.store] ?? 0) : t.kids.reduce((s, k) => s + (map.sizes[k] ?? 0) + 1, 0);
      if (c.key === "conv:.") t.size += t.kids.reduce((s, k) => s + (map.sizes[k] ?? 0) + 1, 0);
    }
    for (const [k, n] of Object.entries(map.sizes)) {
      const t = this.nodes.get(k);
      if (t && !this.isConcept(k)) t.size = n;
    }
    const code = new Set(this.nodes.get("concept:code")?.kids ?? []);
    const drawn = (l: Link) =>
      set.team
        ? this.parent.has(l.from) && this.parent.get(l.from) === this.parent.get(l.to)
        : l.relation === "depends_on" && code.has(l.from) && code.has(l.to);
    this.mapLinks = map.links.filter(drawn).map((l) => [l.from, l.to]);
    this.conceptLinks = conceptLinks(map.links, (k) => this.conceptOfKey(k));
  }

  get(key: string): TNode | undefined {
    return this.nodes.get(key);
  }

  get concepts(): readonly Concept[] {
    return this.set.concepts;
  }

  isConcept(key: string): boolean {
    return this.conceptKeys.has(key);
  }

  /** A node the page made itself, under `parent` (Me's projects and their repositories): loaded, never opened. */
  addLocal(parent: string, r: { key: string; kind: string; label: string; text?: string }): TNode {
    const t = this.add({ id: 0, key: r.key, kind: r.kind, label: r.label, display: null, origin: "det", evidence: blank, score: 0 });
    t.id = null;
    t.loaded = true;
    this.local.add(r.key);
    this.adopt(parent, r.key);
    const p = this.nodes.get(parent);
    if (p) p.total = Math.max(p.total, p.kids.length);
    return t;
  }

  /** A link between two of the page's own nodes, drawn on the map; the inspector shows `words`. */
  linkLocal(from: string, to: string, words: string): void {
    const k = `${from} ${to}`;
    const said = this.linkWords.get(k);
    if (!said) this.mapLinks.push([from, to]);
    this.linkWords.set(k, said ? `${said}; ${words}` : words);
  }

  /** The node for `r`, created on first sight; a later sight fills only what was unknown. */
  add(r: Ref): TNode {
    let t = this.nodes.get(r.key);
    if (!t) {
      t = {
        key: r.key,
        // The team's `Concept` (a lead's vocabulary word) would read as one of the map's own concepts.
        kind: r.kind === "concept" ? "lead_concept" : r.kind,
        label: r.label,
        display: r.display,
        id: r.id,
        origin: r.origin,
        evidence: r.evidence,
        level: LEVEL[r.kind] ?? 2,
        node: null,
        opened: null,
        kids: [],
        loaded: false,
        total: 0,
        deps: 0,
        size: 0,
      };
      this.nodes.set(r.key, t);
    } else if (t.id === null && t.kind !== "concept") t.id = r.id;
    return t;
  }

  /** A node a session added (`knowledge_updated.added`): known by key, kind, label and origin until it is opened. */
  addSeen(r: { key: string; kind: string; label: string; origin: string; session?: string | null }): void {
    this.added.add(r.key);
    if (this.nodes.has(r.key)) return;
    const origin: Origin = r.origin === "model" || r.origin === "user" ? r.origin : "det";
    const t = this.add({ id: 0, key: r.key, kind: r.kind, label: r.label, display: null, origin, evidence: { ...blank, session: r.session ?? null }, score: 0 });
    t.id = null;
  }

  private adopt(parent: string, child: string): void {
    if (child === parent || this.parent.has(child)) return;
    this.parent.set(child, parent);
    const p = this.nodes.get(parent);
    if (p && !p.kids.includes(child)) p.kids.push(child);
  }

  /** Where a level-0 node sits: inside its `within` parent (a nested area, `examples:.`), else its concept. */
  private levelZeroParent(key: string, kind: string): string | null {
    const w = this.within[key];
    if (w) return w;
    return this.set.home(kind === "concept" ? "lead_concept" : kind);
  }

  /** The concept a level-0 key belongs to (through `within`). */
  private conceptOfKey(key: string): string | null {
    if (this.isConcept(key)) return key;
    for (let k = key, i = 0; i < 32; i++) {
      const w = this.within[k];
      if (!w) {
        const t = this.nodes.get(k);
        const kind = t?.kind ?? (k.startsWith("pkg:") ? "package" : k.startsWith("docarea:") ? "doc_area" : k.startsWith("topic:") ? "topic" : "");
        return this.levelZeroParent(k, kind);
      }
      if (this.isConcept(w)) return w;
      k = w;
    }
    return null;
  }

  /** Where a node of the team's map hangs when no one walked to it: under its concept, else under a neighbour that
   * opens to its kind (one already in the map first). */
  private teamParent(o: Opened, kind: string): string | null {
    const home = this.set.home(kind);
    if (home) return home;
    const near = o.groups.flatMap((g) => g.nodes).filter((r) => r.key !== o.node.key);
    const opens = (r: Ref) => this.set.opensTo?.[r.kind === "concept" ? "lead_concept" : r.kind]?.includes(kind) ?? false;
    const above = near.filter(opens);
    return (above.find((r) => this.rooted(r.key)) ?? above[0] ?? near.find((r) => this.rooted(r.key)) ?? near[0])?.key ?? null;
  }

  /** An `open` answer: the node in full, its parent, its children (structure first, then its dependencies as one
   * group), its real totals. `via` is the node the person came from (a dependency is listed under every package that
   * names it; its place in the tree is the one they walked). `rest`: in a team's map, the members of its groups that
   * `open` cut. */
  applyOpened(o: Opened, via?: string, rest: Ref[] = []): TNode {
    const key = o.node.key;
    const t = this.isConcept(key) ? this.nodes.get(key)! : this.add({ ...o.node, score: 0 });
    t.node = o.node;
    t.opened = o;
    if (!this.isConcept(key)) {
      t.label = o.node.label;
      t.display = o.node.display ?? t.display;
      t.origin = o.node.origin;
      t.evidence = o.node.evidence;
      t.level = o.node.level;
      t.id = o.node.id;
      if (o.node.kind === "concept") t.kind = "lead_concept";
      if (!this.parent.has(key)) {
        const up = (rel: string) => o.groups.find((g) => !g.outgoing && g.relation === rel && g.kind === null)?.nodes[0];
        const p =
          via ??
          (this.set.team
            ? this.teamParent(o, t.kind)
            : ((o.node.level === 0 ? this.levelZeroParent(key, o.node.kind) : null) ??
              up("contains")?.key ??
              up("defines")?.key ??
              (o.node.evidence.session && o.node.kind !== "session" ? `ses:${o.node.evidence.session}` : null) ??
              (o.node.kind === "session" ? "conv:." : null) ??
              (o.node.kind === "commit" ? "history:." : null)));
        if (p) {
          for (const g of o.groups) for (const r of g.nodes) if (r.key === p) this.add(r);
          this.adopt(p, key);
        }
      }
    }
    const fresh: string[] = [];
    let total = 0;
    const opensTo = this.set.opensTo?.[t.kind];
    if (this.set.opensTo) {
      // A team map: a person opens to repositories and cards, a card to sessions, branches and pull requests (§10.3),
      // whatever relation joins them, never back to what it hangs from.
      const above = new Set([key, ...this.ancestors(key)]);
      const kindOf = (r: Ref) => (r.kind === "concept" ? "lead_concept" : r.kind);
      const kids = [...o.groups.flatMap((g) => g.nodes), ...rest].filter((r) => opensTo?.includes(kindOf(r)) && !above.has(r.key));
      for (const kind of opensTo ?? []) {
        for (const r of kids) {
          if (kindOf(r) !== kind || fresh.includes(r.key)) continue;
          this.add(r);
          if (!this.parent.has(r.key)) this.parent.set(r.key, key);
          fresh.push(r.key);
        }
      }
      t.kids = uniq([...fresh, ...t.kids]);
      t.total = t.kids.length;
      t.loaded = true;
      return t;
    }
    for (const g of o.groups.filter(structuralOf(o.node.kind))) {
      total += g.total;
      for (const r of g.nodes) {
        this.add(r);
        if (!this.parent.has(r.key)) this.parent.set(r.key, key);
        fresh.push(r.key);
      }
    }
    const deps = o.groups.find((g) => g.outgoing && g.relation === "contains" && g.kind === "dependency");
    if (deps && deps.total > 0) {
      const b = this.bucket(key);
      b.total = deps.total;
      b.loaded = true;
      for (const r of deps.nodes) {
        this.add(r);
        if (!this.parent.has(r.key)) this.parent.set(r.key, b.key);
        if (!b.kids.includes(r.key)) b.kids.push(r.key);
      }
      fresh.push(b.key);
      total += 1;
    }
    t.deps = deps?.total ?? 0;
    // A concept that is a store node keeps the members `top` gave it (the topics under Conversations).
    t.kids = uniq([...fresh, ...t.kids]);
    t.total = this.isConcept(key) ? Math.max(total, 0) + t.kids.filter((k) => !fresh.includes(k)).length : total;
    t.loaded = true;
    return t;
  }

  private bucket(owner: string): TNode {
    const key = bucketKey(owner);
    let b = this.nodes.get(key);
    if (!b) {
      b = { key, kind: "bucket", label: "Dependencies", display: null, id: null, origin: "det", evidence: blank, level: -1, node: null, opened: null, kids: [], loaded: false, total: 0, deps: 0, size: 0 };
      this.nodes.set(key, b);
      this.parent.set(key, owner);
    }
    return b;
  }

  /** A `more` page: its members appended to the node's children (or its dependencies). */
  applyMore(owner: string, group: { relation: string; outgoing: boolean; kind: string | null; nodes: Ref[] }): void {
    const isDeps = group.kind === "dependency";
    const into = isDeps ? this.bucket(owner) : this.nodes.get(owner);
    if (!into) return;
    for (const r of group.nodes) {
      this.add(r);
      if (!this.parent.has(r.key)) this.parent.set(r.key, into.key);
      if (!into.kids.includes(r.key)) into.kids.push(r.key);
    }
  }

  /** What to ask `more` for to page `key`'s children: the structure group (or the dependencies of a bucket). */
  moreArgs(key: string): { owner: string; relation: string; kind: string | null } | null {
    const t = this.nodes.get(key);
    if (!t) return null;
    if (t.kind === "bucket") return { owner: this.parent.get(key)!, relation: "contains", kind: "dependency" };
    if (this.set.opensTo) return null;
    const g = t.opened?.groups.find(structuralOf(t.kind));
    return g ? { owner: key, relation: g.relation, kind: null } : null;
  }

  /** Loaded children, without what was rejected. */
  children(key: string): string[] {
    return (this.nodes.get(key)?.kids ?? []).filter((k) => !this.rejected.has(k));
  }

  /** The store's number of children (what the outline and "+N more" count). */
  total(key: string): number {
    const t = this.nodes.get(key);
    if (!t) return 0;
    return Math.max(t.total, this.children(key).length);
  }

  /** From the concept down to the node's parent. */
  ancestors(key: string): string[] {
    const out: string[] = [];
    for (let p = this.parent.get(key); p !== undefined && out.length < 64; p = this.parent.get(p)) {
      if (out.includes(p)) break;
      out.unshift(p);
    }
    return out;
  }

  conceptOf(key: string): string | null {
    if (this.isConcept(key)) return key;
    const a = this.ancestors(key)[0];
    return a && this.isConcept(a) ? a : null;
  }

  /** Whether the tree from `key` up reaches a concept (so the spine and the breadcrumb are whole). */
  rooted(key: string): boolean {
    return this.conceptOf(key) !== null;
  }

  /** Can `open` answer for it (the page's own nodes cannot, except the concepts that are store nodes). */
  openable(key: string): boolean {
    const t = this.nodes.get(key);
    if (!t) return !this.isConcept(key) && (!!this.set.team || !key.startsWith("concept:")) && !key.startsWith("set:") && !key.startsWith("deps:") && !key.startsWith("more:");
    if (t.kind === "concept") return this.concepts.some((c) => c.key === key && c.store !== null);
    if (this.local.has(key)) return false;
    return t.kind !== "bucket" && t.kind !== "more";
  }

  /** The name to show: `display` when the store disambiguated it, the project for the root's own area. */
  name(key: string): string {
    const t = this.nodes.get(key);
    if (!t) return key;
    if (t.kind === "bucket") return "Dependencies";
    return t.display ?? t.label;
  }
}

/** `NodeKind::level` (types.rs). */
export const LEVEL: Record<string, number> = {
  package: 0,
  doc_area: 0,
  conversations: 0,
  topic: 0,
  examples: 0,
  history: 0,
  module: 1,
  document: 1,
  session: 1,
  decision: 1,
  problem: 1,
  file: 2,
  symbol: 2,
  heading: 2,
  config_key: 2,
  dependency: 2,
  commit: 2,
  turn: 2,
  call: 2,
  verdict: 2,
  memory_entry: 2,
  fact: 2,
  span: 3,
  message: 3,
  // The team store's kinds (KNOWLEDGE-CORE-2 §3.2); `lead_concept` is the store's `concept`.
  organization: 0,
  team: 0,
  lead_concept: 0,
  person: 1,
  repository: 1,
  card: 1,
  directive: 1,
  forge: 1,
  account: 2,
  branch: 2,
  pull_request: 2,
  issue: 2,
  project: 0,
  // CHATS-IN-ONTOLOGY §3.1 (CH1).
  mcp_server: 2,
  web_page: 2,
};

function uniq(keys: string[]): string[] {
  return [...new Set(keys)];
}

function conceptLinks(links: Link[], conceptOf: (key: string) => string | null) {
  const by = new Map<string, { a: string; b: string; count: number; rels: Map<string, number> }>();
  for (const l of links) {
    if (l.relation === "depends_on") continue;
    const a = conceptOf(l.from);
    const b = conceptOf(l.to);
    if (!a || !b || a === b) continue;
    const [x, y] = a < b ? [a, b] : [b, a];
    const k = `${x}|${y}`;
    const v = by.get(k) ?? { a: x, b: y, count: 0, rels: new Map<string, number>() };
    v.count += l.count;
    v.rels.set(l.relation, (v.rels.get(l.relation) ?? 0) + l.count);
    by.set(k, v);
  }
  return [...by.values()].map((v) => ({ a: v.a, b: v.b, count: v.count, relation: [...v.rels].sort((p, q) => q[1] - p[1] || p[0].localeCompare(q[0]))[0]![0] }));
}
