// UID-W6: the knowledge explorer. The hand-written types against the engine's JSON (query.rs, commands/knowledge.rs),
// the tree built from `/knowledge` and `open`/`more`, the pure layout (stable positions, the draw budget of Design
// §9.6), and the page against the mock wire: the five concepts, opening in place, the keys, hostile labels and lines
// as text, a script's click on Reject doing nothing, the engine's error in words.
import { act } from "react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import { HOSTILE, HOSTILE_LINE, K, knowledgeStore } from "../e2e/knowledge-fixtures";
import { classify } from "../src/commands";
import { Explorer } from "../src/pages/knowledge/Explorer";
import { count, parseAnswer, parseMap, parseShow, parseStatus, plural, provOf, relWords, when, whereText, type Opened } from "../src/pages/knowledge/data";
import { boxOf, fitCam, labelSpots, layout, MAXK, memberLayout, ring, settleLabels } from "../src/pages/knowledge/layout";
import { fileKey, learned, mapKeyOf, turnLinks } from "../src/pages/knowledge/links";
import { CONCEPTS, KnowledgeTree } from "../src/pages/knowledge/tree";
import type { ToolBlock } from "../src/state/slot";
import { knowledgeUpdates } from "../src/state/app";
import { openNode, openPage, pages } from "../src/state/dialogs";
import { emptySlot } from "../src/state/slot";
import { connection, slot, useStore } from "../src/state/store";
import { controller, start } from "../src/start";

/** The Knowledge place as App mounts it: the explorer on `pages.node`. */
function KnowledgeTab() {
  const node = useStore(pages, (s) => s.node);
  return <Explorer node={node} />;
}
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

const R = {
  id: 7,
  key: "sym:src/a.rs::run",
  kind: "symbol",
  label: "run",
  display: null,
  origin: "det",
  evidence: { path: "src/a.rs", start: 3, end: 9, session: null, turn: null, message: null, commit: null },
  score: 1.5,
};

describe("the engine's JSON", () => {
  it("reads every Answer kind, `more` and `display` included", () => {
    expect(parseAnswer({ kind: "found", text: "run", hits: [R], searched: 4 })).toEqual({ kind: "found", text: "run", hits: [R], searched: 4 });
    expect(parseAnswer({ kind: "path", from: R, to: R, hops: [[R, "same_as", true]] })).toEqual({ kind: "path", from: R, to: R, hops: [[R, "same_as", true]] });
    expect(parseAnswer({ kind: "not_found", name: "x" })).toEqual({ kind: "not_found", name: "x" });
    // T100: a card's state is on the opened node, a proposed link and a teammate on their rows.
    const team = { state: "lane done · issue open" };
    expect(parseAnswer({ kind: "opened", node: R, team, parents: [], groups: [{ relation: "links", outgoing: false, total: 1, nodes: [{ ...R, link: "proposed", by: "acct:h/bob", state: 3 }] }], evidence: [], notes: [] })).toMatchObject({
      node: team,
      groups: [{ nodes: [{ ...R, link: "proposed", by: "acct:h/bob" }] }],
    });
    expect(parseAnswer({ kind: "ambiguous", name: "x", candidates: [] })).toEqual({ kind: "ambiguous", name: "x", candidates: [] });
    const shown = { ...R, display: "run (src)" };
    expect(parseAnswer({ kind: "more", node: R, group: { relation: "defines", outgoing: true, total: 124, nodes: [shown] }, offset: 32 })).toEqual({
      kind: "more",
      node: R,
      group: { relation: "defines", outgoing: true, kind: null, total: 124, nodes: [shown] },
      offset: 32,
    });
    const opened = parseAnswer({
      kind: "opened",
      node: { ...R, level: 2, text: "pub fn run()", source: "tree-sitter", confidence: 1, observed_at: 9, first_seen_at: 5, added_session: "ses_1", extra: { language: "rust", symbol_kind: "function" } },
      parents: [],
      groups: [
        { relation: "contains", outgoing: true, kind: "dependency", total: 20, nodes: [] },
        { relation: 3, outgoing: true, total: 1, nodes: [] },
      ],
      evidence: [],
      notes: [],
    }) as Opened;
    expect(opened.node).toMatchObject({ level: 2, source: "tree-sitter", first_seen_at: 5, added_session: "ses_1", language: "rust", symbolKind: "function" });
    expect(opened.groups).toEqual([{ relation: "contains", outgoing: true, kind: "dependency", total: 20, nodes: [] }]);
  });

  it("drops what is not an answer, and malformed rows inside one", () => {
    expect(parseAnswer(null)).toBeNull();
    expect(parseAnswer({ kind: "grep" })).toBeNull();
    expect(parseAnswer({ kind: "found" })).toBeNull();
    expect(parseAnswer({ kind: "found", text: "x", hits: [R, { id: "8" }, { ...R, origin: "root" }, 3], searched: 1 })).toEqual({ kind: "found", text: "x", hits: [R], searched: 1 });
  });

  it("reads the map with its sizes, links and nesting; show; status", () => {
    const map = { nodes: 3, edges: 2, files: 1, sessions: 0, model_nodes: 0, last_build_at: null, bytes_on_disk: 4096 };
    expect(parseMap({ map, top: [R], sizes: { "pkg:a": 4, bad: "x" }, links: [{ from: "a", to: "b", relation: "touches", count: 2 }, { from: 1 }], within: { "docarea:a/b": "docarea:a", x: 2 } })).toEqual({
      map,
      top: [R],
      sizes: { "pkg:a": 4 },
      links: [{ from: "a", to: "b", relation: "touches", count: 2 }],
      within: { "docarea:a/b": "docarea:a" },
    });
    expect(parseMap({ top: [] })).toBeNull();
    expect(parseShow({ show: { key: "k", path: "a.rs", start: 3, end: 4, lines: [{ n: 3, text: "x" }, { n: "4" }], truncated: false } })).toEqual({
      key: "k",
      path: "a.rs",
      start: 3,
      end: 4,
      lines: [{ n: 3, text: "x" }],
      truncated: false,
    });
    expect(parseShow({ answer: {} })).toBeNull();
    expect(parseStatus({ stats: map })?.tier.state).toBe("off");
  });

  it("says things in words", () => {
    expect(relWords("touches", false)).toBe("touched by");
    expect(relWords("supports", true)).toBe("cites");
    expect(relWords("odd_one", false)).toBe("odd one, incoming");
    expect(whereText(R.evidence)).toBe("src/a.rs:3–9");
    expect(whereText({ ...R.evidence, path: null, commit: "0123456789abcdef" })).toBe("commit 0123456");
    expect(whereText({ ...R.evidence, path: null, session: "ses_1", turn: 4 })).toBe("session ses_1 · turn 4");
    expect(when(1765843200)).toBe("2025-12-16 00:00 UTC");
    expect([plural("dependency", 2), plural("symbol", 1), plural("key", 3), count(18800)]).toEqual(["dependencies", "symbol", "keys", "18,800"]);
    expect(provOf({ kind: "symbol", origin: "model", evidence: R.evidence })).toBe("model");
    expect(provOf({ kind: "turn", origin: "det", evidence: R.evidence })).toBe("conv");
    expect(provOf({ kind: "commit", origin: "det", evidence: R.evidence })).toBe("git");
    expect(provOf({ kind: "file", origin: "det", evidence: R.evidence, source: "walk" })).toBe("files");
  });
});

/** A tree over the fixture store, with `open` answered for the given keys. */
function fixtureTree(...open: string[]) {
  const s = knowledgeStore();
  const tree = new KnowledgeTree(s.mapData());
  for (const k of open) tree.applyOpened(s.openAnswer(k) as Opened);
  return { s, tree };
}

describe("the tree", () => {
  it("groups the top level into the five concepts", () => {
    const { tree } = fixtureTree();
    expect(CONCEPTS.map((c) => c.label)).toEqual(["Code", "Documents", "Conversations", "History", "Fixtures and examples"]);
    expect(tree.children("concept:code")).toEqual([K.core, K.tui, K.serve, K.evil]);
    // a nested area sits in its parent area, not beside it
    expect(tree.children("concept:docs")).toEqual([K.docs]);
    expect(tree.children(K.docs)).toEqual([K.design]);
    expect(tree.children("conv:.")).toEqual([K.topic]);
    expect(tree.mapLinks).toEqual([
      [K.tui, K.core],
      [K.serve, K.core],
    ]);
    expect(tree.conceptLinks).toContainEqual({ a: "concept:code", b: "history:.", count: 3, relation: "touches" });
    expect(tree.get("concept:code")!.size).toBeGreaterThan(40);
  });

  it("an open puts the structure first and the dependencies in one group after it", () => {
    const { tree } = fixtureTree(K.core);
    const kids = tree.children(K.core);
    expect(kids.slice(0, -1).map((k) => tree.get(k)!.kind)).toEqual(["module", "module", "module"]);
    expect(kids.at(-1)).toBe(`deps:${K.core}`);
    expect(tree.children(`deps:${K.core}`).map((k) => tree.get(k)!.label)).toEqual(["serde", "tokio"]);
    expect(tree.total(K.core)).toBe(4);
    expect(tree.ancestors(`deps:${K.core}`)).toEqual(["concept:code", K.core]);
  });

  it("climbs from a symbol to its concept through the opens, and pages a ring with more", () => {
    const { s, tree } = fixtureTree(K.modeRules, K.perm, K.src);
    expect(tree.ancestors(K.modeRules)).toEqual(["concept:code", K.core, K.src, K.perm]);
    expect(tree.rooted(K.modeRules)).toBe(true);
    expect(tree.total(K.perm)).toBe(41);
    expect(tree.children(K.perm)).toHaveLength(8);
    const more = s.moreAnswer(K.perm, "defines", true, null, 0, MAXK);
    if (more.kind !== "more") throw new Error("more");
    tree.applyMore(K.perm, more.group);
    expect(tree.children(K.perm)).toHaveLength(MAXK);
    expect(tree.moreArgs(K.perm)).toEqual({ owner: K.perm, relation: "defines", kind: null });
    // rejected things leave every list
    tree.rejected.add(tree.children(K.perm)[0]!);
    expect(tree.children(K.perm)).toHaveLength(MAXK - 1);
  });
});

describe("the layout", () => {
  it("is stable: the same store gives the same positions", () => {
    const a = layout({ tree: fixtureTree(K.core).tree, chain: ["concept:code", K.core], sel: K.core, path: null, narrow: false });
    const b = layout({ tree: fixtureTree(K.core).tree, chain: ["concept:code", K.core], sel: K.core, path: null, narrow: false });
    expect(a.placed.map((p) => [p.key, Math.round(p.x), Math.round(p.y)])).toEqual(b.placed.map((p) => [p.key, Math.round(p.x), Math.round(p.y)]));
  });

  it("the first screen is the five concepts and the lines between them", () => {
    const v = layout({ tree: fixtureTree().tree, chain: [], sel: null, path: null, narrow: false });
    expect(v.placed.map((p) => p.key)).toEqual(CONCEPTS.map((c) => c.key));
    expect(v.concepts.length).toBeGreaterThan(0);
    expect(v.frame).toEqual(CONCEPTS.map((c) => c.key));
  });

  it("a package open: its parts on a ring, its neighbours named, the rest faint, only its dependency lines", () => {
    const { tree } = fixtureTree(K.core);
    const v = layout({ tree, chain: ["concept:code", K.core], sel: K.core, path: null, narrow: false });
    expect(v.mode).toBe("map");
    expect(v.at.get(K.tui)!.neighbour).toBe(true);
    expect(v.at.get(K.serve)!.neighbour).toBe(true);
    expect(v.at.get(K.evil)!.faint).toBe(true);
    expect(v.at.get(K.evil)!.labelled).toBe(false);
    expect(v.at.get(K.src)!.parent).toBe(K.core);
    expect(v.map.every(([a, b]) => a === K.core || b === K.core)).toBe(true);
    expect(v.frame).toContain(K.src);
    expect(v.frame).not.toContain(K.evil);
  });

  it("below the package: spine of ancestors, siblings, a ring of at most 32 and one +N more", () => {
    const { s, tree } = fixtureTree(K.modeRules, K.perm, K.src, K.core);
    const more = s.moreAnswer(K.perm, "defines", true, null, 0, MAXK);
    if (more.kind === "more") tree.applyMore(K.perm, more.group);
    const v = layout({ tree, chain: ["concept:code", K.core, K.src, K.perm], sel: K.perm, path: null, narrow: false });
    expect(v.mode).toBe("deep");
    const ring_ = v.placed.filter((p) => p.parent === K.perm);
    expect(ring_).toHaveLength(MAXK + 1);
    expect(ring_.at(-1)).toMatchObject({ key: `more:${K.perm}`, more: 41 - MAXK });
    expect(v.placed.filter((p) => p.spine).map((p) => p.key)).toEqual([K.src, K.core, "concept:code"]);
    expect(v.at.get(K.run)!.sibling).toBe(K.src);
    // the selection stays on the ring even when it is past the first 32
    const last = tree.children(K.perm).at(-1)!;
    expect(ring(tree, K.perm, last).keys).toContain(last);
  });

  it("never draws more than the budget, whatever the store's size", () => {
    const big = knowledgeStore().mapData();
    for (let i = 0; i < 600; i++) big.top.push({ ...big.top[0]!, id: 10_000 + i, key: `pkg:crates/p${i}`, label: `p${i}` });
    const tree = new KnowledgeTree(big);
    const ring_ = ring(tree, "concept:code", null);
    expect(ring_.keys).toHaveLength(MAXK);
    expect(ring_.more).toBe(604 - MAXK);
    const v = layout({ tree, chain: ["concept:code"], sel: "concept:code", path: null, narrow: false });
    expect(v.placed.length).toBeLessThanOrEqual(400);
    expect(v.tree.length + v.map.length + v.concepts.length).toBeLessThanOrEqual(600);
    // the member layout is cached per member list
    expect(memberLayout(tree, "concept:code", ring_.keys)).toBe(memberLayout(tree, "concept:code", ring_.keys));
  });

  it("a path reads top to bottom with its relations", () => {
    const { tree } = fixtureTree();
    const v = layout({ tree, chain: [], sel: K.perm, path: { nodes: [K.ses, K.turn], rels: ["contains"] }, narrow: false });
    expect(v.mode).toBe("path");
    expect(v.placed.map((p) => [p.x, p.y])).toEqual([
      [0, 0],
      [0, 96],
    ]);
    expect(v.path).toEqual([{ a: K.ses, b: K.turn, rel: "contains" }]);
  });
});

describe("the map's labels (T46-007)", () => {
  const H = 560;
  const label = (key: string) => CONCEPTS.find((c) => c.key === key)?.label ?? key;
  const long = "with a much longer name than any concept has today";
  for (const names of ["fixture", "long"] as const)
    for (const w of [260, 290, 480, 900, 1600])
      it(`never cross and stay inside a ${w} px pane (${names} names)`, () => {
        const v = layout({ tree: fixtureTree().tree, chain: [], sel: null, path: null, narrow: w < 860 });
        const cam = fitCam(v, v.frame, w, H, 50)!;
        const P = new Map(v.placed.map((p) => [p.key, { x: p.x, y: p.y }]));
        const spots = labelSpots(v, P, cam, {
          name: (k) => (names === "long" ? `${label(k)} ${long}` : label(k)),
          sub: () => (names === "long" ? "2,356 · 12,434 inside and a great deal more" : "20 · 11,715 inside"),
          link: (i) => (names === "long" ? `${2356 + i} · touched by every one of these files` : `${21 + i} · touched`),
          on: () => true,
          first: () => false,
        });
        const out = settleLabels(spots, w, H);
        const shown = spots.filter((s) => out.get(s.id)!.shown).map((s) => ({ id: s.id, b: boxOf(out.get(s.id)!, s.size) }));
        // Every concept is named, whatever the width; only words on lines may wait for a hover.
        for (const c of CONCEPTS) expect(shown.map((s) => s.id)).toContain(c.key);
        for (const { id, b } of shown) {
          expect(b.x0, id).toBeGreaterThanOrEqual(0);
          expect(b.y0, id).toBeGreaterThanOrEqual(0);
          expect(b.x1, id).toBeLessThanOrEqual(w);
          expect(b.y1, id).toBeLessThanOrEqual(H);
        }
        for (let i = 0; i < shown.length; i++)
          for (let j = i + 1; j < shown.length; j++) {
            const [a, b] = [shown[i]!.b, shown[j]!.b];
            const cross = a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1;
            expect(cross, `${shown[i]!.id} × ${shown[j]!.id}`).toBe(false);
          }
        if (names === "long") expect([...out.values()].some((s) => s.text.endsWith("…"))).toBe(w <= 480);
        if (w >= 900 && names === "fixture") expect(shown.length).toBe(spots.length);
        // A hover on a concept brings back the words on its lines first.
        const hovered = labelSpots(v, P, cam, { name: label, sub: () => null, link: (i) => `${21 + i} · touched`, on: () => true, first: (k) => k === "history:." });
        const lines = v.concepts.flatMap((l, i) => (l.a === "history:." || l.b === "history:." ? [`link:${i}`] : []));
        expect(hovered.slice(0, lines.length + 1).map((s) => s.id).sort()).toEqual(["history:.", ...lines].sort());
      });

  it("leaves a concept's count directly under its name (T147-003)", () => {
    const v = layout({ tree: fixtureTree().tree, chain: [], sel: null, path: null, narrow: false });
    const cam = fitCam(v, v.frame, 900, H, 50)!;
    const P = new Map(v.placed.map((p) => [p.key, { x: p.x, y: p.y }]));
    const spots = labelSpots(v, P, cam, { name: label, sub: () => "55 inside", link: () => "", on: () => true, first: () => false });
    const out = settleLabels(spots, 900, H);
    for (const s of spots.filter((s) => s.id.startsWith("sub:"))) expect(out.get(s.id)!.y, s.id).toBe(s.y);
  });
});

describe("the chat's links into the map", () => {
  const tool = (id: string, name: string, args: object, more: Partial<ToolBlock> = {}): ToolBlock => ({ kind: "tool", id, name, args: JSON.stringify(args), status: "done", waiting: false, ...more });

  it("keys a file by its path in the project, and nothing outside it", () => {
    expect(fileKey("src/a.rs")).toBe("file:src/a.rs");
    expect(fileKey("./src/a.rs")).toBe("file:src/a.rs");
    expect(fileKey("/home/p/proj/src/a.rs", "/home/p/proj/")).toBe("file:src/a.rs");
    expect(fileKey("/etc/passwd", "/home/p/proj")).toBeNull();
    expect(fileKey("../secret", "/home/p/proj")).toBeNull();
    expect(mapKeyOf({ name: "edit", args: '{"filePath":"src/a.rs"}' }, "/x")).toBe("file:src/a.rs");
    expect(mapKeyOf({ name: "bash", args: '{"command":"ls"}' }, "/x")).toBeUndefined();
  });

  it("lists what a turn changed, then what it read, once each; not what failed", () => {
    const turn = {
      key: "t",
      items: [
        { kind: "group" as const, key: "g", tools: [tool("r1", "read", { filePath: "README.md" }), tool("r2", "read", { filePath: "src/a.rs" })] },
        { kind: "tool" as const, key: "e", tool: tool("e1", "edit", { filePath: "src/a.rs" }) },
        { kind: "tool" as const, key: "x", tool: tool("e2", "edit", { filePath: "src/b.rs" }, { isError: true, status: "error" }) },
      ],
    };
    expect(turnLinks(turn, "/x").map((l) => l.key)).toEqual(["file:src/a.rs", "file:README.md"]);
  });

  it("keeps what the model named by session from knowledge_updated", async () => {
    knowledgeUpdates.setState({
      last: { type: "knowledge_updated", nodes: 1, edges: 1, model_nodes: 1, building: false, rejected_items: 0, added: [{ key: "fact:s:1:x", kind: "fact", label: "X <b>", origin: "model", session: "ses_9" }] },
    });
    await new Promise((r) => setTimeout(r, 40));
    expect(learned.getState().bySession.ses_9).toEqual([{ key: "fact:s:1:x", kind: "fact", label: "X <b>", origin: "model" }]);
  });
});

const frame = () => new Promise((r) => setTimeout(r, 30));

async function connect(options: MockWireOptions) {
  const mock = createMockWire(options);
  await act(async () => {
    await start({
      location: { hash: `#pair=${MOCK_DEFAULTS.secret}`, pathname: "/", search: "", host: "127.0.0.1:53817" },
      history: { replaceState: () => {} },
      fetch: (async (_url: string, init: RequestInit) => {
        const { status, body } = mock.pair(String(init.body));
        return new Response(body, { status });
      }) as unknown as typeof fetch,
      socket: mockFactory(mock),
    });
    for (let i = 0; i < 50 && connection.getState().status !== "ready"; i++) await frame();
    await frame();
  });
  return mock;
}

async function settle(n = 6) {
  for (let i = 0; i < n; i++) {
    await act(async () => {
      await frame();
    });
  }
}

const key = (el: Element, k: string, init: KeyboardEventInit = {}) => act(() => void el.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, ...init })));
const crumbs = (root: Element) => [...root.querySelectorAll(".kg-crumbs .crumb")].map((c) => c.textContent);
const inspector = (root: Element) => root.querySelector('aside[aria-label="Selected"]')!;

describe("the explorer against the mock wire", () => {
  beforeEach(() => {
    localStorage.clear();
    slot.setState(emptySlot);
    knowledgeUpdates.setState({ last: null });
  });
  afterEach(() => {
    controller?.stop();
    act(() => openPage(null));
    document.body.innerHTML = "";
  });

  it("draws the five concepts with their sizes; the outline is a tree; hostile labels are text", async () => {
    await connect({ knowledge: true });
    const root = await mount(<KnowledgeTab />);
    await settle();
    const nodes = [...root.querySelectorAll(".kg-svg [data-key]")].map((g) => g.getAttribute("data-key"));
    expect(nodes).toEqual(CONCEPTS.map((c) => c.key));
    expect(root.querySelector(".kg-svg")!.getAttribute("role")).toBe("application");
    expect(root.querySelector(".kg-status")!.textContent).toBe("5 drawn of 18,800 in the store");
    const tree = root.querySelector('[role="tree"]')!;
    expect([...tree.querySelectorAll('[aria-level="1"]')].map((t) => t.getAttribute("data-key"))).toEqual(CONCEPTS.map((c) => c.key));
    expect(tree.querySelector(`[data-key="concept:code"]`)!.getAttribute("aria-expanded")).toBe("true");
    expect(tree.textContent).toContain("evil <script>x</script> \\u{202e}gnp.exe");
    expect(inspector(root).textContent).toContain("18,800 things and 89,757 connections");
    expect(root.querySelectorAll("script, img, a")).toHaveLength(0);
  });

  it("keys: Enter opens Code in place, Down and Right walk, Up goes out, Esc closes; the breadcrumb follows", async () => {
    await connect({ knowledge: true });
    const root = await mount(<KnowledgeTab />);
    await settle();
    const svg = root.querySelector(".kg-svg")!;
    key(svg, "Enter");
    await settle();
    expect(crumbs(root)).toEqual(["Map", "Code"]);
    expect(root.querySelectorAll(".kg-svg [data-key]").length).toBe(5 + 4);
    key(svg, "ArrowDown");
    await settle();
    expect(crumbs(root)).toEqual(["Map", "Code", "hae-core"]);
    key(svg, "Enter");
    await settle();
    expect(root.querySelector(`.kg-svg [data-key="${K.src}"]`)).not.toBeNull();
    expect(inspector(root).textContent).toContain("3 modules, 2 dependencies");
    expect(inspector(root).textContent).toContain("Used by 2");
    key(svg, "ArrowRight");
    await settle();
    expect(crumbs(root)).toEqual(["Map", "Code", "hae-tui"]);
    key(svg, "ArrowUp");
    await settle();
    expect(crumbs(root)).toEqual(["Map", "Code"]);
    key(svg, "Escape");
    await settle();
    expect(crumbs(root)).toEqual(["Map", "Code"]);
    expect(root.querySelector(`.kg-svg [data-key="${K.core}"]`)).toBeNull();
    // Back walks the selection history
    key(svg, "ArrowLeft", { altKey: true });
    await settle();
    expect(crumbs(root)).toEqual(["Map", "Code", "hae-tui"]);
  });

  it("a link from the chat lands on a symbol in its place, with the spine and its lines", async () => {
    await connect({ knowledge: true });
    act(() => openNode(K.modeRules));
    const root = await mount(<KnowledgeTab />);
    await settle(10);
    expect(crumbs(root)).toEqual(["Map", "Code", "hae-core", "src", "permission.rs", "mode_rules"]);
    expect(inspector(root).textContent).toContain("crates/hae-core/src/permission.rs:323–357");
    expect(inspector(root).textContent).toContain("Extracted from the files (tree-sitter)");
    expect(root.querySelector(".kg-status")!.textContent).toMatch(/^\d+ drawn of 18,800/);
    const open = [...inspector(root).querySelectorAll("button")].find((b) => b.textContent?.includes("Open lines"))!;
    act(() => open.click());
    await settle();
    const dialog = root.querySelector('[role="dialog"]')!;
    expect(dialog.getAttribute("aria-label")).toBe("Source lines, crates/hae-core/src/permission.rs:323–357");
    expect(dialog.querySelector(".l")!.textContent).toContain("323    pub fn mode_rules");
  });

  it("hostile lines and texts stay text: no markup, no link", async () => {
    await connect({ knowledge: true });
    act(() => openNode(K.evilSym));
    const root = await mount(<KnowledgeTab />);
    await settle(10);
    expect(inspector(root).textContent).toContain(HOSTILE_LINE);
    const open = [...inspector(root).querySelectorAll("button")].find((b) => b.textContent?.includes("Open lines"))!;
    act(() => open.click());
    await settle();
    expect(root.querySelector('[role="dialog"]')!.textContent).toContain(HOSTILE_LINE);
    expect(root.querySelectorAll("script, img, a, iframe")).toHaveLength(0);
    expect(root.textContent).toContain(HOSTILE.replace("‮", "\\u{202e}"));
    expect(root.textContent).not.toContain("‮");
  });

  it("a script's click on Reject sends nothing; the model's node stays", async () => {
    const mock = await connect({ knowledge: true });
    act(() => openNode(K.decision));
    const root = await mount(<KnowledgeTab />);
    await settle(10);
    expect(inspector(root).textContent).toContain("Proposed by the model");
    const reject = [...inspector(root).querySelectorAll("button")].find((b) => b.textContent === "Reject")!;
    act(() => reject.click());
    await settle();
    expect(root.querySelector(".kg-undo")).toBeNull();
    expect(inspector(root).querySelector("h2")!.textContent).toBe("Ask for knowledge files in every mode");
    void mock;
  });

  it("KRET: the expired entries' line, its Delete behind a confirm, a script's click deleting nothing", async () => {
    const mock = await connect({ knowledge: true });
    mock.knowledge.expired.n = 1234;
    const root = await mount(<KnowledgeTab />);
    await settle();
    const line = root.querySelector(".kg-expired")!;
    expect(line.textContent).toContain("1,234 expired entries, deleted on their own 90 days after they expired.");
    const del = [...line.querySelectorAll("button")].find((b) => b.textContent === "Delete…")!;
    expect(del.className).toBe("btn btn-ghost btn-sm");
    act(() => del.click());
    const confirm = line.querySelector('[role="group"][aria-label="Delete the expired entries"]')!;
    expect(confirm.textContent).toContain("Delete them now?");
    const yes = [...confirm.querySelectorAll("button")].find((b) => b.textContent === "Delete")!;
    expect(yes.className).toBe("btn btn-danger btn-sm");
    act(() => yes.click()); // a script's click: isTrusted false
    await settle();
    expect(mock.knowledge.expired.n).toBe(1234);
    const keep = [...root.querySelectorAll<HTMLButtonElement>(".kg-expired button")].find((b) => b.textContent === "Keep them")!;
    act(() => keep.click());
    expect(root.querySelector(".kg-expired [role=group]")).toBeNull();
    // None left (the retention pass or a purge elsewhere): the line goes with the next map.
    mock.knowledge.expired.n = 0;
    act(() => knowledgeUpdates.setState({ last: { type: "knowledge_updated", nodes: 1, edges: 1, model_nodes: 0, building: false, rejected_items: 0 } as never }));
    await settle();
    expect(root.querySelector(".kg-expired")).toBeNull();
  });

  it("KRET: no expired entries, no line", async () => {
    await connect({ knowledge: true });
    const root = await mount(<KnowledgeTab />);
    await settle();
    expect(root.querySelector(".kg-expired")).toBeNull();
    expect(parseMap({ map: knowledgeStore().mapData().map, expired: 3 })?.expired).toBe(3);
    expect(parseMap({ map: knowledgeStore().mapData().map, expired: "3" })?.expired).toBeUndefined();
  });

  it("shows the engine's error in words", async () => {
    await connect({ knowledge: { error: "the knowledge core is off (the web page turns it on: Settings › Knowledge and chats)" } });
    const root = await mount(<KnowledgeTab />);
    await settle();
    expect(root.querySelector('[role="alert"]')?.textContent).toContain("the knowledge core is off");
    expect(root.textContent).toContain("No knowledge map for this project yet.");
  });

  it("a bare /knowledge opens the page; with arguments it is the engine's", () => {
    expect(classify("/knowledge", [])).toEqual({ kind: "web", name: "knowledge", args: "" });
    expect(classify("/knowledge open run", [])).toEqual({ kind: "op", op: { type: "command", name: "knowledge", args: "open run" }, echo: true });
  });
});
