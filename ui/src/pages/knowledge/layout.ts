// Where everything the explorer draws goes (UI-DESIGN-2 §9.3, §9.6). Pure: the same tree, chain and selection give the
// same positions, so the map is a place a person learns. Never more than the budget: the five concepts, the members of
// an opened concept, the opened node's children (MAXK, then one "+N more"), and below the package level the spine of
// ancestors with the siblings of the opened node.
import type { KnowledgeTree, TNode } from "./tree";

/** Children drawn per ring before "+N more". */
export const MAXK = 32;
/** Children labelled at once (the rest on hover, focus or zoom). */
export const LABELS = 14;
export const LABELS_NARROW = 8;
/** Siblings fanned around the parent on the spine. */
export const SIBLINGS = 16;

export type Shape = "concept" | "circle" | "square" | "diamond" | "ring" | "more";

export interface Placed {
  key: string;
  x: number;
  y: number;
  r: number;
  shape: Shape;
  /** The node it unfolded from (children come out of it when they appear). */
  parent?: string;
  /** The direction its label reads, for a node on a ring. */
  a?: number;
  /** The concept it is a member of (the stable concept layout). */
  member?: string;
  /** Another package, neither used by nor using the open one: a faint dot. */
  faint?: boolean;
  /** A package the open one uses or is used by. */
  neighbour?: boolean;
  spine?: boolean;
  /** Fanned around this ancestor on the spine. */
  sibling?: string;
  focus?: boolean;
  openConcept?: boolean;
  /** "+N more": how many. */
  more?: number;
  labelled: boolean;
}

export interface View {
  mode: "map" | "deep" | "path";
  placed: Placed[];
  at: Map<string, Placed>;
  /** Lines of the open tree (parent to child, the spine, the siblings). */
  tree: [string, string][];
  /** Package to package by dependency (the map level only). */
  map: [string, string][];
  /** Between two concepts, with a count (the first screen only). */
  concepts: { a: string; b: string; count: number; relation: string }[];
  /** A path's hops with their relation words. */
  path: { a: string; b: string; rel: string }[];
  /** What the camera frames after this change. */
  frame: string[];
}

export interface LayoutInput {
  tree: KnowledgeTree;
  /** The opened nodes from the concept down (the selection's ancestors, and the selection when it is open). */
  chain: string[];
  sel: string | null;
  path: { nodes: string[]; rels: string[] } | null;
  narrow: boolean;
  /** Nodes the person dragged out of the way. */
  pinned?: ReadonlyMap<string, { x: number; y: number }>;
}

/** The concepts' places on a stable pentagon (Code in the middle). */

export function shapeOf(t: TNode): Shape {
  if (t.kind === "concept") return "concept";
  if (t.kind === "more") return "more";
  if (t.kind === "doc_area" || t.kind === "document" || t.kind === "heading") return "square";
  if (t.kind === "commit") return "diamond";
  if (t.kind === "dependency" || t.kind === "bucket") return "ring";
  return "circle";
}

export function radius(t: TNode, tree: KnowledgeTree): number {
  if (t.kind === "concept") return 14 + Math.min(34, Math.sqrt(t.size || 1) * 0.28);
  if (t.kind === "more" || t.kind === "bucket") return 6;
  if (t.level === 0) return 5 + Math.min(22, Math.sqrt(t.size || 1) * 0.42);
  if (t.level === 1) return 4 + Math.min(12, Math.sqrt(tree.total(t.key) || 1) * 0.6);
  return t.kind === "file" ? 4.5 : 3.5;
}

export const moreKey = (parent: string) => `more:${parent}`;

/** The children drawn for `key`: the first MAXK (the selection kept in when it is further down), and how many more. */
export function ring(tree: KnowledgeTree, key: string, sel: string | null): { keys: string[]; more: number } {
  const kids = tree.children(key);
  let keys = kids.slice(0, MAXK);
  if (sel && !keys.includes(sel) && kids.includes(sel)) keys = [...keys.slice(0, MAXK - 1), sel];
  return { keys, more: Math.max(0, tree.total(key) - keys.length) };
}

/** A small, stable number from a key (the jitter that keeps two members from starting on the same spot). */
function seed(key: string): number {
  let h = 2166136261;
  for (let i = 0; i < key.length; i++) h = Math.imul(h ^ key.charCodeAt(i), 16777619);
  return ((h >>> 0) % 1000) / 1000;
}

const memberCache = new Map<string, Map<string, { x: number; y: number }>>();

/** The stable places of a concept's members around its centre: a short force layout (collisions, dependency links
 * pulling packages together, a pull to the centre), seeded by index and key, cached by the member list. */
export function memberLayout(tree: KnowledgeTree, concept: string, members: string[]): Map<string, { x: number; y: number }> {
  const id = `${concept}|${members.join(",")}`;
  const hit = memberCache.get(id);
  if (hit) return hit;
  const [cx, cy] = tree.concepts.find((c) => c.key === concept)?.center ?? [0, 0];
  const idx = new Map(members.map((m, i) => [m, i]));
  const links = tree.mapLinks.filter(([a, b]) => idx.has(a) && idx.has(b)).map(([a, b]) => [idx.get(a)!, idx.get(b)!] as const);
  const spread = 50 + Math.sqrt(members.length) * 46;
  const P = members.map((m, i) => {
    const a = (i / Math.max(1, members.length)) * Math.PI * 2 + concept.length * 0.7 + seed(m) * 0.2;
    return { x: cx + Math.cos(a) * spread, y: cy + Math.sin(a) * spread, r: radius(tree.get(m)!, tree) };
  });
  const N = 300;
  for (let it = 0; it < N; it++) {
    const cool = 1 - it / N;
    for (let i = 0; i < P.length; i++) {
      for (let j = i + 1; j < P.length; j++) {
        const pi = P[i]!;
        const pj = P[j]!;
        const dx = pj.x - pi.x;
        const dy = pj.y - pi.y;
        const d = Math.hypot(dx, dy) || 0.01;
        const want = pi.r + pj.r + 58;
        if (d < want * 2.2) {
          const f = ((want * 2.2 - d) / d) * 0.04 * cool;
          pi.x -= dx * f;
          pi.y -= dy * f;
          pj.x += dx * f;
          pj.y += dy * f;
        }
        if (d < want) {
          const f = ((want - d) / d) * 0.5;
          pi.x -= dx * f;
          pi.y -= dy * f;
          pj.x += dx * f;
          pj.y += dy * f;
        }
      }
    }
    for (const [a, b] of links) {
      const pa = P[a]!;
      const pb = P[b]!;
      const dx = pb.x - pa.x;
      const dy = pb.y - pa.y;
      const d = Math.hypot(dx, dy) || 0.01;
      const f = ((d - 150) / d) * 0.012 * cool;
      pa.x += dx * f;
      pa.y += dy * f;
      pb.x -= dx * f;
      pb.y -= dy * f;
    }
    for (const p of P) {
      p.x += (cx - p.x) * 0.006;
      p.y += (cy - p.y) * 0.006;
    }
  }
  const out = new Map(members.map((m, i) => [m, { x: P[i]!.x, y: P[i]!.y }]));
  if (memberCache.size > 64) memberCache.clear();
  memberCache.set(id, out);
  return out;
}

/** The whole picture for one state of the explorer. */
export function layout(input: LayoutInput): View {
  const { tree, chain, sel, path, narrow } = input;
  const at = new Map<string, Placed>();
  const placed: Placed[] = [];
  const place = (key: string, x: number, y: number, extra: Partial<Placed> = {}) => {
    const t = tree.get(key);
    const p: Placed = {
      key,
      x,
      y,
      r: t ? radius(t, tree) : 6,
      shape: t ? shapeOf(t) : "more",
      labelled: false,
      ...extra,
    };
    at.set(key, p);
    placed.push(p);
    return p;
  };
  const view = (mode: View["mode"], frame: string[]): View => {
    for (const [k, p] of input.pinned ?? []) {
      const q = at.get(k);
      if (q && !q.member) Object.assign(q, p);
    }
    const tree_ = treeEdges(tree, placed, at, mode === "deep" ? chain : null);
    const openPkg = chain.find((k) => tree.get(k)?.kind === "package");
    const map =
      mode === "map"
        ? tree.mapLinks.filter(([a, b]) => at.has(a) && at.has(b) && (!openPkg || a === openPkg || b === openPkg))
        : [];
    const concepts = mode === "map" && chain.length === 0 ? tree.conceptLinks.filter((l) => at.has(l.a) && at.has(l.b)) : [];
    const pathEdges = path ? path.nodes.slice(1).map((b, i) => ({ a: path.nodes[i]!, b, rel: path.rels[i] ?? "" })) : [];
    return { mode, placed, at, tree: tree_, map, concepts, path: pathEdges, frame: frame.filter((k) => at.has(k)) };
  };

  // A path reads top to bottom, like the list beside it.
  if (path) {
    path.nodes.forEach((k, i) => place(k, 0, i * 96, { labelled: true }));
    return view("path", path.nodes);
  }

  const focus = chain[chain.length - 1];
  const ft = focus ? tree.get(focus) : undefined;
  const deep = !!ft && ft.kind !== "concept" && !(ft.level === 0 && tree.isConcept(tree.parent.get(focus!) ?? ""));
  if (deep) return deepView(input, place, view);

  // The first screen: five concepts. An opened concept's members take their stable places around it.
  const labelsAt = narrow ? LABELS_NARROW : LABELS;
  for (const c of tree.concepts) {
    const [hx, hy] = c.center;
    if (!chain.includes(c.key)) {
      place(c.key, hx, hy, { labelled: true });
      continue;
    }
    const { keys, more } = ring(tree, c.key, sel);
    const mp = memberLayout(tree, c.key, keys);
    const ys = [...mp.values()].map((p) => p.y);
    const xs = [...mp.values()].map((p) => p.x);
    const top = ys.length ? Math.min(...ys) : hy;
    place(c.key, hx, top - 60, { openConcept: true, labelled: true });
    // Every member named when they are few (the packages); the first ones only when many (500 commits).
    const all = keys.length <= 24;
    keys.forEach((k, i) => {
      const p = mp.get(k)!;
      place(k, p.x, p.y, { member: c.key, labelled: all || i < labelsAt || k === sel, parent: c.key });
    });
    if (more) place(moreKey(c.key), hx, (ys.length ? Math.max(...ys) : hy) + 56, { member: c.key, more, parent: c.key, labelled: true });
    const R = (xs.length ? Math.max(...keys.map((k) => Math.hypot(mp.get(k)!.x - hx, mp.get(k)!.y - hy))) : 0) + 90;
    for (const o of tree.concepts) {
      const op = at.get(o.key);
      if (o === c || chain.includes(o.key) || !op) continue;
      const dx = op.x - hx;
      const dy = op.y - hy;
      const d = Math.hypot(dx, dy) || 1;
      const need = R + op.r;
      if (d < need) {
        op.x = hx + (dx / d) * need;
        op.y = hy + (dy / d) * need;
      }
    }
  }
  // An opened member (a package, an area, a topic): its children unfold around it, away from its concept; with a package
  // open, the packages it neither uses nor is used by shrink to faint dots: context, not noise.
  for (const id of chain) {
    if (tree.isConcept(id)) continue;
    const t = tree.get(id);
    const p = at.get(id);
    if (!t || !p) break;
    const { keys, more } = ring(tree, id, sel);
    if (!keys.length && !more) break;
    const count = keys.length + (more ? 1 : 0);
    const R = Math.min(300, Math.max(p.r + 46, (count * 17) / (Math.PI * 2) + p.r + 18));
    const base = -Math.PI / 2;
    keys.forEach((k, i) => {
      const a = base + (i / count) * Math.PI * 2;
      const lift = count > 30 && i % 2 ? 26 : 0;
      place(k, p.x + Math.cos(a) * (R + lift), p.y + Math.sin(a) * (R + lift), { parent: id, a, labelled: i < labelsAt || k === sel });
    });
    if (more) {
      const a = base + (keys.length / count) * Math.PI * 2;
      place(moreKey(id), p.x + Math.cos(a) * R, p.y + Math.sin(a) * R, { parent: id, a, more, labelled: true });
    }
    const linked = new Set(tree.mapLinks.filter(([a, b]) => a === id || b === id).flat());
    for (const [oid, op] of at) {
      if (op.parent === id || oid === id || chain.includes(oid) || op.openConcept || tree.isConcept(oid) || op.member === undefined) continue;
      if (t.kind !== "package" && linked.has(oid)) op.neighbour = true;
      if (t.kind === "package" && op.member === "concept:code") {
        if (linked.has(oid)) op.neighbour = true;
        else {
          op.faint = true;
          op.labelled = false;
        }
      }
      const dx = op.x - p.x;
      const dy = op.y - p.y;
      const d = Math.hypot(dx, dy) || 1;
      const need = R + (op.faint ? 80 : op.neighbour ? 64 : 34) + op.r;
      if (d < need) {
        op.x = p.x + (dx / d) * need;
        op.y = p.y + (dy / d) * need;
      }
    }
  }
  // What the camera frames: a package with its parts and its neighbours, never the concept's label far above; an opened
  // concept with its members; the first screen whole.
  let frame: string[];
  const last = chain[chain.length - 1];
  if (!last) frame = tree.concepts.map((c) => c.key);
  else if (tree.isConcept(last)) frame = placed.filter((p) => p.member === last).map((p) => p.key).concat(sel && sel !== last ? [sel] : []);
  else {
    const kidsOf = placed.filter((p) => p.parent === last).map((p) => p.key);
    frame = tree.get(last)?.kind === "package" ? [last, ...kidsOf, ...placed.filter((p) => p.neighbour).map((p) => p.key)] : [last, ...kidsOf];
  }
  if (sel && !chain.includes(sel) && at.has(sel) && !frame.includes(sel)) frame.push(sel);
  return view("map", frame);
}

/** Below the package level (a module, a file, a document, a session): the opened node in the middle with its children
 * on a ring, and to the left a spine of its ancestors with its siblings fanned around its parent. */
function deepView(
  input: LayoutInput,
  place: (key: string, x: number, y: number, extra?: Partial<Placed>) => Placed,
  view: (mode: View["mode"], frame: string[]) => View,
): View {
  const { tree, chain, sel } = input;
  const labelsAt = input.narrow ? LABELS_NARROW : LABELS;
  const focus = chain[chain.length - 1]!;
  place(focus, 0, 0, { focus: true, labelled: true });
  const { keys, more } = ring(tree, focus, sel);
  const count = keys.length + (more ? 1 : 0);
  const R = Math.max(110, Math.min(340, (count * 40) / (Math.PI * 2)));
  keys.forEach((k, i) => {
    const a = -Math.PI / 2 + (i / Math.max(1, count)) * Math.PI * 2;
    const lift = count > 22 && i % 2 ? 34 : 0;
    place(k, Math.cos(a) * (R + lift), Math.sin(a) * (R + lift), { parent: focus, a, labelled: i < labelsAt || k === sel });
  });
  if (more) {
    const a = -Math.PI / 2 + (keys.length / count) * Math.PI * 2;
    place(moreKey(focus), Math.cos(a) * R, Math.sin(a) * R, { parent: focus, a, more, labelled: true });
  }
  const anc = chain.slice(0, -1);
  let x = -R - 130;
  for (let i = anc.length - 1; i >= 0; i--) {
    const a = anc[i]!;
    place(a, x, 0, { spine: true, labelled: true });
    if (i === anc.length - 1) {
      const sib = tree.children(a).filter((c) => c !== focus).slice(0, SIBLINGS);
      sib.forEach((c, j) => {
        const t = Math.PI / 2 + ((j + 1) / (sib.length + 1)) * Math.PI;
        place(c, x + Math.cos(t) * 84, Math.sin(t) * 84, { sibling: a, a: t, labelled: c === sel });
      });
    }
    x -= 120;
  }
  return view(
    "deep",
    [...chain, ...keys, ...(more ? [moreKey(focus)] : [])].filter((k) => k !== undefined),
  );
}

function treeEdges(tree: KnowledgeTree, placed: Placed[], at: Map<string, Placed>, spine: string[] | null): [string, string][] {
  const out: [string, string][] = [];
  if (spine) for (let i = 1; i < spine.length; i++) if (at.has(spine[i - 1]!) && at.has(spine[i]!)) out.push([spine[i - 1]!, spine[i]!]);
  for (const p of placed) {
    if (p.sibling && at.has(p.sibling)) out.push([p.sibling, p.key]);
    else if (p.parent && !p.member && at.has(p.parent) && !tree.isConcept(p.parent)) out.push([p.parent, p.key]);
  }
  return out;
}

// ------------------------------------------------------------ the camera and the labels (T46-007)

export type Cam = { x: number; y: number; k: number };
type Pt = { x: number; y: number };

/** The camera that frames `keys` in a `w`×`h` pane: between the status line on top and the overlay at the bottom. */
export function fitCam(view: View, keys: string[], w: number, h: number, pad = 60): Cam | null {
  const pts = keys.map((k) => view.at.get(k)).filter((p): p is Placed => !!p);
  if (!pts.length) return null;
  let x0 = Infinity;
  let y0 = Infinity;
  let x1 = -Infinity;
  let y1 = -Infinity;
  for (const p of pts) {
    x0 = Math.min(x0, p.x - p.r);
    y0 = Math.min(y0, p.y - p.r);
    x1 = Math.max(x1, p.x + p.r);
    y1 = Math.max(y1, p.y + p.r);
  }
  const top = 36;
  const bottom = w >= 560 ? 108 : 48;
  const ih = Math.max(80, h - top - bottom);
  // A narrow pane leaves less padding, so the frame is not shrunk to nothing.
  const px = Math.min(pad, w / 8);
  const k = Math.max(0.25, Math.min(2.2, Math.min((w - px * 2) / Math.max(1, x1 - x0), (ih - pad * 2) / Math.max(1, y1 - y0))));
  return { k, x: w / 2 - ((x0 + x1) / 2) * k, y: top + ih / 2 - ((y0 + y1) / 2) * k };
}

export type Anchor = "start" | "middle" | "end";

/** One label as the canvas wants it, in screen space (`y` is the baseline). Earlier in the list wins a spot. */
export interface LabelSpot {
  id: string;
  text: string;
  size: number;
  x: number;
  y: number;
  anchor: Anchor;
}

export interface Settled {
  x: number;
  y: number;
  anchor: Anchor;
  text: string;
  /** False when no free spot was left: it shows on hover or selection (which come first), and in the outline. */
  shown: boolean;
}

/** A label's width without a DOM (a pure function): a generous average advance for the UI font, stroke included. */
export const textWidth = (text: string, size: number) => [...text].length * size * 0.62 + 4;

export interface Box {
  x0: number;
  y0: number;
  x1: number;
  y1: number;
}

/** The box a settled label covers (its 4 px paper stroke included). */
export function boxOf(s: { x: number; y: number; anchor: Anchor; text: string }, size: number): Box {
  const w = textWidth(s.text, size);
  const x0 = s.anchor === "start" ? s.x : s.anchor === "end" ? s.x - w : s.x - w / 2;
  return { x0, y0: s.y - size - 2, x1: x0 + w, y1: s.y + size * 0.3 + 2 };
}

const hits = (a: Box, b: Box) => a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1;

/** Labels that never cross each other and stay inside the `w`×`h` pane: each, in order, takes the first free spot
 * of its wanted place and the places a line or two above and below it, moved inside the pane; a text wider than the
 * pane is cut with "…"; a label with no free spot is not shown. `blocked` is what lies on the pane (hints, legend). */
export function settleLabels(spots: LabelSpot[], w: number, h: number, blocked: Box[] = []): Map<string, Settled> {
  const out = new Map<string, Settled>();
  const taken: Box[] = [...blocked];
  const M = 2;
  for (const s of spots) {
    let text = s.text;
    const chars = [...text];
    while (chars.length > 1 && textWidth(text, s.size) > w - M * 2) {
      chars.pop();
      text = `${chars.join("").trimEnd()}…`;
    }
    const line = s.size * 1.3 + 4;
    let got: Settled | null = null;
    for (const dy of [0, line, -line, 2 * line, -2 * line, 3 * line, -3 * line]) {
      const b = boxOf({ x: s.x, y: s.y + dy, anchor: s.anchor, text }, s.size);
      // Clamp: shift the whole box inside the pane.
      const sx = b.x0 < M ? M - b.x0 : b.x1 > w - M ? w - M - b.x1 : 0;
      const sy = b.y0 < M ? M - b.y0 : b.y1 > h - M ? h - M - b.y1 : 0;
      const c = { x0: b.x0 + sx, y0: b.y0 + sy, x1: b.x1 + sx, y1: b.y1 + sy };
      if (c.x0 < 0 || c.x1 > w || c.y0 < 0 || c.y1 > h || taken.some((t) => hits(t, c))) continue;
      taken.push(c);
      got = { x: s.x + sx, y: s.y + dy + sy, anchor: s.anchor, text, shown: true };
      break;
    }
    out.set(s.id, got ?? { x: s.x, y: s.y, anchor: s.anchor, text, shown: false });
  }
  return out;
}

/** Font sizes of knowledge.css (`.lb`, `.lb-concept`, `.lb-sub`, `.lb-link`). */
export const LABEL_SIZE = { node: 11.5, concept: 15, sub: 11.5, link: 11 } as const;

export interface LabelText {
  name: (key: string) => string;
  sub: (key: string) => string | null;
  /** A line's words: concept links first, then path hops, by index. */
  link: (i: number) => string;
  /** Whether a node's label is showing (labelled, hovered, selected, near the hover). */
  on: (p: Placed) => boolean;
  /** Shown first, whatever else is there: the hover and the selection. */
  first: (key: string) => boolean;
}

/** Every showing label's wanted place for the camera `c` over positions `P`, in the order they claim a spot: the
 * hover and the selection (and the words on their lines), the concepts' names, their second lines, the other names, then the lines' words. Keys:
 * the node key, `sub:<key>`, `link:<i>`. */
export function labelSpots(v: View, P: ReadonlyMap<string, Pt>, c: Cam, t: LabelText): LabelSpot[] {
  const screen = (p: Pt) => ({ x: c.x + p.x * c.k, y: c.y + p.y * c.k });
  const tiers: LabelSpot[][] = [[], [], [], [], []];
  for (const at of v.placed) {
    const p = P.get(at.key);
    if (!p || !t.on(at)) continue;
    const s = screen(p);
    const r = at.r * c.k;
    const concept = at.shape === "concept";
    const size = concept ? LABEL_SIZE.concept : LABEL_SIZE.node;
    let spot: LabelSpot;
    if (at.a !== undefined && !concept) {
      const cos = Math.cos(at.a);
      const sin = Math.sin(at.a);
      const mid = Math.abs(cos) < 0.25;
      spot = { id: at.key, text: t.name(at.key), size, anchor: mid ? "middle" : cos > 0 ? "start" : "end", x: s.x + cos * (r + 5), y: s.y + sin * (r + 5) + (mid ? (sin > 0 ? 10 : -4) : 4) };
    } else spot = { id: at.key, text: t.name(at.key), size, anchor: "middle", x: s.x, y: s.y + r + (concept ? 18 : 13) };
    tiers[t.first(at.key) ? 0 : concept ? 1 : 3]!.push(spot);
    const sub = concept && !at.openConcept ? t.sub(at.key) : null;
    if (sub) tiers[2]!.push({ id: `sub:${at.key}`, text: sub, size: LABEL_SIZE.sub, anchor: "middle", x: s.x, y: s.y + r + 39 }); // below the name's box, or it is pushed a line further (T147-003)
  }
  const mids = [...v.concepts.map(({ a, b }) => [a, b] as const), ...v.path.map(({ a, b }) => [a, b] as const)];
  mids.forEach(([a, b], i) => {
    const pa = P.get(a);
    const pb = P.get(b);
    if (!pa || !pb) return;
    // Halfway between the two circles' edges, so a big concept's own label stays clear.
    const ra = v.at.get(a)?.r ?? 0;
    const rb = v.at.get(b)?.r ?? 0;
    const len = Math.hypot(pb.x - pa.x, pb.y - pa.y) || 1;
    const f = Math.min(0.8, Math.max(0.2, (ra + (len - ra - rb) / 2) / len));
    const on = (f: number) => ({ x: pa.x + (pb.x - pa.x) * f, y: pa.y + (pb.y - pa.y) * f });
    const isPath = i >= v.concepts.length;
    // Not on a third concept the line passes (the team's People, in the middle of the others).
    const passes = v.placed.some((o) => {
      const p = P.get(o.key);
      return p && o.key !== a && o.key !== b && Math.hypot(p.x - on(f).x, p.y - on(f).y) < o.r + 40;
    });
    const m = screen(on(passes && !isPath ? 0.3 : f));
    // A line's words that found no room come back with a hover or selection on either end.
    tiers[t.first(a) || t.first(b) ? 0 : 4]!.push({ id: `link:${i}`, text: t.link(i), size: LABEL_SIZE.link, anchor: isPath ? "end" : "middle", x: m.x - (isPath ? 12 : 0), y: m.y + (isPath ? 4 : -6) });
  });
  return tiers.flat();
}
