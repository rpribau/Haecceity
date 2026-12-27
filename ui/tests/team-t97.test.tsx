// T97: what the team's map and a person's page show of published work. The map draws the links the engine worked out
// (person to card, repository to repository, concept), not a retired concept; a published session, its files and their
// symbols, a pull request, a branch, an account and the organization open in it; a person's page lists their cards,
// files and decisions past the eight an `open` answers; the Me map draws the links between projects.
import { act } from "react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createMockWire, MOCK_DEFAULTS } from "../e2e/mock-wire";
import { teamFixture } from "../e2e/team-fixtures";
import { labelSpots, layout } from "../src/pages/knowledge/layout";
import { applyMe, ME, parseMe, withMe } from "../src/pages/knowledge/me";
import { KnowledgeTree, PROJECT_SET } from "../src/pages/knowledge/tree";
import { parseBoard, parseOntology, parseStatus, parseTriage } from "../src/pages/team/data";
import { TEAM_SET, teamMap } from "../src/pages/team/map";
import { showTeam, team } from "../src/pages/team/state";
import { Team } from "../src/pages/team/Team";
import { teamUpdates } from "../src/state/app";
import { openPage } from "../src/state/dialogs";
import { emptySlot } from "../src/state/slot";
import { connection, slot } from "../src/state/store";
import { controller, start } from "../src/start";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

const BILLING = "repo:github.com/acme/billing";
const TAX = "repo:github.com/acme/tax";
const ALICE = "person:github.com/alice";
const card = (n: number) => `card:github.com/acme/billing#${n}`;

const frame = () => new Promise((r) => setTimeout(r, 30));
async function until(what: () => unknown) {
  for (let i = 0; i < 60 && !what(); i++)
    await act(async () => {
      await frame();
    });
  expect(what()).toBeTruthy();
}

describe("the team map's links (T97-003, T97-006)", () => {
  const f = teamFixture();
  const status = parseStatus({
    ...f.status,
    repositories: [BILLING, TAX],
    links: [
      { from: ALICE, to: card(42), relation: "works_on", count: 1 },
      { from: ALICE, to: BILLING, relation: "works_on", count: 5 },
      { from: card(42), to: card(7), relation: "references", count: 1 },
      { from: BILLING, to: TAX, relation: "references", count: 2 },
      { from: BILLING, to: "concept:invoice-export", relation: "about", count: 3 },
      { from: BILLING, to: "concept:tax", relation: "about", count: 1 },
      { from: 7, to: null },
    ],
  })!;
  const ontology = parseOntology({ ...f.ontology, concepts: f.ontology.concepts.map((c) => (c.slug === "tax" ? { ...c, status: "retired" } : c)) });
  const map = teamMap({ status, board: parseBoard(f.board), triage: parseTriage(f.triage), ontology });
  const tree = new KnowledgeTree(map, TEAM_SET);

  it("joins people and cards, concepts and repositories, card and card, repository and repository", () => {
    const joined = tree.conceptLinks.map((l) => [l.a, l.b].map((k) => k.slice(4)).join(" "));
    expect(joined).toEqual(expect.arrayContaining(["cards people", "people repositories", "concepts repositories"]));
    expect(tree.mapLinks).toEqual([
      [card(42), card(7)],
      [BILLING, TAX],
    ]);
    const view = layout({ tree, chain: ["set:repositories"], sel: "set:repositories", path: null, narrow: false, pinned: new Map() });
    expect(view.map).toEqual([[BILLING, TAX]]);
    // the engine's count, not counted again from the sessions the views list
    expect(map.links.find((l) => l.from === ALICE && l.to === BILLING)?.count).toBe(5);
  });

  it("T101-006: does not draw the team's own repository as one of the work", () => {
    const own = "repo:git.lab/hae-lab/team-knowledge";
    for (const url of ["https://git.lab:3000/hae-lab/team-knowledge.git", "git@git.lab:hae-lab/team-knowledge.git", "ssh://git@git.lab:22/hae-lab/Team-Knowledge"]) {
      const scoped = { ...status, team: { ...status.team!, repository: url }, repositories: [BILLING, own] };
      const drawn = teamMap({ status: scoped, board: null, triage: null, ontology: null }).top.filter((r) => r.kind === "repository");
      expect(drawn.map((r) => r.key)).toContain(BILLING);
      expect(drawn.map((r) => r.key)).not.toContain(own);
    }
  });

  it("keeps a line's words off a concept the line passes", () => {
    const view = layout({ tree, chain: [], sel: null, path: null, narrow: false, pinned: new Map() });
    const P = new Map(view.placed.map((p) => [p.key, p]));
    const text = { name: String, sub: () => null, link: String, on: () => true, first: () => false };
    const people = P.get("set:people")!;
    for (const s of labelSpots(view, P, { x: 0, y: 0, k: 1 }, text).filter((s) => s.id.startsWith("link:")))
      expect(Math.hypot(s.x - people.x, s.y - people.y)).toBeGreaterThan(people.r + 30);
  });

  it("does not draw a concept the lead retired", () => {
    expect(tree.children("set:concepts")).toEqual(["concept:invoice-export"]);
  });
});

describe("the Me map's links (T97-007)", () => {
  it("draws what one project uses of another, not a library both declare", () => {
    const p = (hash: string, name: string, display?: string) => ({ hash, name, display, repository: null, nodes: 1 });
    const me = parseMe({
      projects: [p("a", "orders", "work/orders"), p("b", "contracts"), p("c", "orders", "lab/orders")],
      repositories: [],
      cards: [],
      links: [
        { from: "a", to: "b", why: "uses", label: "contracts.Line, contracts.Order, contracts.Tax", count: 5 },
        { from: "a", to: "b", why: "mentions", label: "README.md", count: 1 },
        { from: "b", to: "c", why: "dependency", label: "pypi:requests", count: 1 },
      ],
    })!;
    const empty = { nodes: 0, edges: 0, files: 0, sessions: 0, model_nodes: 0, last_build_at: null, bytes_on_disk: 0 };
    const tree = new KnowledgeTree({ map: empty, top: [], sizes: {}, links: [], within: {} }, withMe(PROJECT_SET));
    applyMe(tree, me);
    expect(tree.children(ME).map((k) => tree.name(k))).toEqual(["work/orders", "contracts", "lab/orders"]);
    expect(tree.mapLinks).toEqual([
      ["project:a", "project:b"],
    ]);
    expect(tree.linkWords.get("project:a project:b")).toBe("uses contracts.Line, contracts.Order, contracts.Tax and 2 more; named in README.md");
    const view = layout({ tree, chain: [ME], sel: ME, path: null, narrow: false, pinned: new Map() });
    expect(view.map).toHaveLength(1);
  });
});

describe("the Me map's repositories (T101-003)", () => {
  it("lists a repository once with its folders under it, and links repositories", () => {
    const p = (hash: string, display: string, repository: string | null) => ({ hash, name: "orders", display, repository, nodes: 1 });
    const [orders, contracts] = ["repo:g/hae/orders", "repo:g/hae/contracts"];
    const me = parseMe({
      projects: [p("a", "work/orders", orders), p("b", "lab/orders", orders), p("c", "contracts", contracts), p("d", "scratch", null)],
      repositories: [
        { key: contracts, label: "hae/contracts", projects: ["c"], branches: [] },
        { key: orders, label: "hae/orders", projects: ["b", "a"], branches: ["main"] },
      ],
      cards: [],
      links: [{ from: orders, to: contracts, why: "uses", label: "contracts.Order", count: 1 }],
    })!;
    const empty = { nodes: 0, edges: 0, files: 0, sessions: 0, model_nodes: 0, last_build_at: null, bytes_on_disk: 0 };
    const tree = new KnowledgeTree({ map: empty, top: [], sizes: {}, links: [], within: {} }, withMe(PROJECT_SET));
    applyMe(tree, me);
    const names = (key: string) => tree.children(key).map((k) => tree.name(k));
    expect(names(ME)).toEqual(["hae/contracts", "hae/orders", "scratch"]);
    expect(names(orders)).toEqual(["lab/orders", "work/orders", "main"]);
    expect(tree.mapLinks).toEqual([[orders, contracts]]);
    expect(tree.linkWords.get(`${orders} ${contracts}`)).toBe("uses contracts.Order");
  });
});

describe("published work in the Team place", () => {
  beforeEach(async () => {
    localStorage.clear();
    slot.setState(emptySlot);
    teamUpdates.setState({ last: null });
    team.setState({ status: null, start: null, view: "map", person: null, node: null });
    const mock = createMockWire({ team: teamFixture() });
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
  });
  afterEach(() => {
    controller?.stop();
    act(() => openPage(null));
    document.body.innerHTML = "";
  });

  for (const [key, name] of [
    ["ses:s:0a", "Export retries"],
    ["branch:github.com/acme/billing@fix-export", "fix-export"],
    ["pr:github.com/acme/billing#88", "Retry the export"],
    ["acct:github.com/alice", "alice"],
    ["org:github.com/acme", "acme"],
    ["file:github.com/acme/billing:src/export.rs", "export.rs"],
    ["sym:github.com/acme/billing:src/export.rs::export", "export"],
  ] as const)
    it(`T97-001: ${key} opens in the map`, async () => {
      team.setState({ status: null, start: null, view: "map", person: null, node: key });
      const m = await mount(<Team />);
      await until(() => m.querySelector(".crumb.cur")?.textContent === name);
      await until(() => !m.querySelector('[aria-busy="true"]'));
      expect(m.querySelector(".page-error")?.textContent ?? "").toBe("");
      expect(m.textContent).not.toMatch(/not found|not in the map any more/);
    });

  it("T101-001, T101-005: a concept lists what names it with the words, and a directive its cards", async () => {
    team.setState({ status: null, start: null, view: "map", person: null, node: "concept:invoice-export" });
    const m = await mount(<Team />);
    await until(() => m.querySelector(".ref .rw"));
    expect(m.querySelector(".ref .rw")!.textContent).toBe('its title says "Invoice export"');
    expect(TEAM_SET.opensTo?.directive).toContain("card");
  });

  it("T97-004: a person's page lists repositories, cards, every file and decisions", async () => {
    const m = await mount(<Team />);
    await until(() => m.querySelector(".team-name"));
    act(() => showTeam("map", { person: ALICE }));
    await until(() => m.querySelectorAll('section[aria-label="Files"] li').length === 12);
    for (const [title, n] of [
      ["Repositories", 1],
      ["Cards", 1],
      ["Decisions", 1],
    ] as const)
      expect(m.querySelectorAll(`section[aria-label="${title}"] li`)).toHaveLength(n);
    expect(m.querySelector('section[aria-label="Files"] li')!.textContent).toBe("export.rsacme/billing · src/export.rs");
  });
});
