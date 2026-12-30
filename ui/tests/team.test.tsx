// TK5: the Team place (KNOWLEDGE-CORE-2 §10.3, §12 row "Web UI"). The hand-written readers against TK0's pinned JSON
// (crates/hae-team/tests/contract.rs, copied here verbatim), the command text the place sends (`/card pin`,
// `/team triage confirm|none`, `/directive new`), the team map's concept set and the Me concept, and the place against
// the mock wire: the sidebar entry where the build has /team, hostile titles and bodies as text, a script's click or drop
// sending nothing.
import { act } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import { HOSTILE_BODY, HOSTILE_TITLE, teamFixture } from "../e2e/team-fixtures";
import { startFixture } from "../e2e/team-start-fixtures";
import { classify } from "../src/commands";
import type { CommandInfo } from "../src/gen";
import { parseAnswer } from "../src/pages/knowledge/data";
import { applyMe, ME, parseMe, withMe } from "../src/pages/knowledge/me";
import { CONCEPTS, KnowledgeTree, PROJECT_SET } from "../src/pages/knowledge/tree";
import { layout } from "../src/pages/knowledge/layout";
import {
  directiveArgs,
  LANES,
  parseBoard,
  parseOntology,
  parseStatus,
  parseTriage,
  pinArgs,
  statusBy,
  triageConfirm,
  triageNone,
} from "../src/pages/team/data";
import { TEAM_SET, teamMap } from "../src/pages/team/map";
import { showTeam, team } from "../src/pages/team/state";
import { Team } from "../src/pages/team/Team";
import { app, teamUpdates } from "../src/state/app";
import { openPage, pages } from "../src/state/dialogs";
import { emptySlot } from "../src/state/slot";
import { connection, slot } from "../src/state/store";
import { controller, start } from "../src/start";
import { Sidebar } from "../src/views/Sidebar";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

// crates/hae-team/tests/contract.rs, verbatim.
const STATUS = {
  team: {
    key: "team:0123456789abcdef",
    name: "billing",
    repository: "https://github.com/acme/team-knowledge",
    organization: "org:github.com/acme",
    roster_version: 3,
    vocabulary_version: 7,
  },
  role: "lead",
  account: "acct:github.com/alice",
  publish: "ask",
  level: "work",
  last_sync: 1700049600,
  syncing: false,
  offline: false,
  packets_published: 12,
  pending_publish: [{ session: "ses_01", title: "Fix the invoice export timeout", files: 3, commits: 2, card: "card:github.com/acme/billing#42" }],
  outbox: 1,
  withheld: [{ login: "mallory", file: "people/mallory/packets/2026/12/019b.json", reason: "unverified" }],
  directives: [
    {
      key: "directive:019b2c4e-5a00-7000-8000-000000000001",
      title: "Use the shared error type for every new crate",
      priority: "important",
      author: "acct:github.com/lead",
      valid_from: "2026-12-18",
      valid_to: null,
      state: "new",
      applies: true,
    },
  ],
  unplanned: [{ repository: "repo:github.com/acme/billing", sessions: 3 }],
  evaluation: { top1: 0.625, top3: 0.875, links: 40, at: 1700049600, dropped: false },
};
const NO_TEAM = {
  team: null,
  role: "none",
  account: null,
  publish: "ask",
  level: "work",
  last_sync: null,
  syncing: false,
  offline: false,
  packets_published: 0,
  pending_publish: [],
  outbox: 0,
  withheld: [],
  directives: [],
  unplanned: [],
  evaluation: null,
};
const CARD = {
  key: "card:github.com/acme/billing#42",
  title: "Invoice export timeout",
  repository: "repo:github.com/acme/billing",
  number: 42,
  is_pull: false,
  url: "https://github.com/acme/billing/issues/42",
  state: "open",
  lane: "review",
  status_by: "inferred:pr",
  since: 1699990400,
  stalled: false,
  pinned_open: false,
  assignees: ["alice"],
  labels: ["bug"],
  iteration: "Sprint 12",
  sessions: 3,
  maybe: 2,
  pull_requests: [88],
  history: [
    { lane: "review", cause: "PR #88 opened by bob", at: 1699990400 },
    { lane: "doing", cause: "branch feat/42-export-timeout", at: 1699890400 },
  ],
};
const BOARD = {
  repository: "repo:github.com/acme/billing",
  cached_age: 120,
  lanes: [
    { lane: "backlog", cards: [] },
    { lane: "next", cards: [] },
    { lane: "doing", cards: [] },
    { lane: "review", cards: [CARD] },
    { lane: "done", cards: [] },
  ],
  unplanned: [
    {
      repository: "repo:github.com/acme/billing",
      sessions: [{ key: "ses:s:9f2a0b1c2d3e4f50", title: "Try the new parser", day: "2026-12-18", author: "acct:github.com/alice", branch: "spike/parser" }],
    },
  ],
};
const TRIAGE = {
  scope: "team",
  groups: [
    {
      repository: "repo:github.com/acme/billing",
      branch: "fix-export",
      sessions: [{ key: "ses:s:9f2a0b1c2d3e4f50", title: "Export retries", day: "2026-12-18", author: "acct:github.com/alice", branch: "fix-export" }],
      proposals: [
        {
          card: "card:github.com/acme/billing#42",
          title: "Invoice export timeout",
          share: 0.75,
          score: 2.5,
          reasons: ["same folder crates/billing/src", "title matches export"],
        },
      ],
    },
  ],
  topics: [{ label: "invoice csv export", sessions: 4 }],
  concept_proposals: [{ v: 1, id: "019b", label: "Payments", author: "acct:github.com/alice", created: "2026-12-18T10:00:00Z" }],
  evaluation: null,
};
const ONTOLOGY = {
  version: 7,
  lead: true,
  concepts: [
    {
      slug: "invoice-export",
      label: "Invoice export",
      definition: "How invoices leave",
      status: "active",
      locked: true,
      aliases: ["invoice csv"],
      since: "2026-12-18",
      author: "acct:github.com/lead",
      sessions: 9,
    },
  ],
  proposals: [],
};

describe("the engine's JSON (TK0's pinned shapes)", () => {
  it("reads /team, with and without a team", () => {
    const s = parseStatus(STATUS)!;
    expect(s.team?.name).toBe("billing");
    expect(s.role).toBe("lead");
    expect(s.directives[0]).toMatchObject({ state: "new", priority: "important", applies: true, valid_to: null });
    expect(s.pending_publish[0]!.card).toBe("card:github.com/acme/billing#42");
    expect(s.withheld[0]!.reason).toBe("unverified");
    expect(s.evaluation).toEqual({ top1: 0.625, top3: 0.875, links: 40, at: 1700049600, dropped: false });
    const none = parseStatus(NO_TEAM)!;
    expect(none.team).toBeNull();
    expect(none.role).toBe("none");
    expect(parseStatus({ role: "boss" })).toBeNull();
  });

  it("reads /kanban: five lanes in board order, every chip's field", () => {
    const b = parseBoard(BOARD)!;
    expect(b.lanes.map((l) => l.lane)).toEqual([...LANES]);
    const c = b.lanes[3]!.cards[0]!;
    expect(c).toMatchObject({ number: 42, maybe: 2, pull_requests: [88], stalled: false, pinned_open: false, iteration: "Sprint 12" });
    expect(c.history.map((h) => h.cause)).toEqual(["PR #88 opened by bob", "branch feat/42-export-timeout"]);
    expect(b.unplanned[0]!.sessions[0]!.branch).toBe("spike/parser");
    // A lane left out is empty; a malformed card is dropped, never shown.
    const thin = parseBoard({
      repository: null,
      cached_age: null,
      lanes: [
        {
          lane: "doing",
          cards: [
            { key: "x", lane: "doing" },
            { ...CARD, lane: "doing" },
          ],
        },
      ],
      unplanned: [],
    })!;
    expect(thin.lanes.map((l) => l.cards.length)).toEqual([0, 0, 1, 0, 0]);
  });

  it("reads /team triage and /ontology", () => {
    const t = parseTriage(TRIAGE)!;
    expect(t.scope).toBe("team");
    expect(t.groups[0]!.proposals[0]!.reasons).toHaveLength(2);
    expect(t.topics[0]).toEqual({ label: "invoice csv export", sessions: 4 });
    expect(t.concept_proposals[0]!.label).toBe("Payments");
    const o = parseOntology(ONTOLOGY)!;
    expect(o.concepts[0]).toMatchObject({ slug: "invoice-export", locked: true, sessions: 9, aliases: ["invoice csv"] });
    expect(o.lead).toBe(true);
  });

  it("the mock's fixtures are the same shapes", () => {
    const f = teamFixture();
    expect(parseStatus(f.status)!.directives).toHaveLength(2);
    expect(parseBoard(f.board)!.lanes.flatMap((l) => l.cards)).toHaveLength(5);
    expect(parseTriage(f.triage)!.groups).toHaveLength(1);
    expect(parseOntology(f.ontology)!.concepts).toHaveLength(2);
  });
});

describe("the command text the place sends", () => {
  const b = parseBoard(BOARD)!;
  const c = b.lanes[3]!.cards[0]!;
  const g = parseTriage(TRIAGE)!.groups[0]!;
  it("a drag or Move to pins with /card pin <card key> <lane>: any card of the team, numbered or not", () => {
    expect(pinArgs(c, "done")).toBe(`pin ${c.key} done`);
    expect(pinArgs({ ...c, number: null, key: "card:0123456789abcdef/019b" }, "next")).toBe("pin card:0123456789abcdef/019b next");
    expect(pinArgs({ ...c, key: "not a card" }, "done")).toBeNull();
  });
  it("triage: confirm and no card name the group", () => {
    expect(triageConfirm(g, "card:github.com/acme/billing#42")).toBe("triage confirm repo:github.com/acme/billing fix-export card:github.com/acme/billing#42");
    expect(triageNone({ ...g, branch: null })).toBe("triage none repo:github.com/acme/billing -");
  });
  it("a new directive: title | body, flags; text the parser would misread is refused", () => {
    expect(directiveArgs({ title: "Use the error type", body: "Every crate.\nNo exceptions.", team: true, important: true })).toEqual({
      args: "new Use the error type | Every crate.\nNo exceptions. --team --important",
    });
    expect(directiveArgs({ title: "a | b", body: "x", team: false, important: false })).toEqual({ error: "The title cannot contain |." });
    expect(directiveArgs({ title: "t", body: "use --team here", team: false, important: false })).toHaveProperty("error");
    expect(directiveArgs({ title: " ", body: "x", team: false, important: false })).toHaveProperty("error");
  });
  it("lane words", () => {
    expect(statusBy("pin:acct:github.com/lead")).toBe("pinned by lead");
    expect(statusBy("inferred:pr")).toBe("inferred from pr");
  });
  it("bare /team and /kanban open the place; with words they are the engine's", () => {
    const catalog: CommandInfo[] = [
      {
        name: "team",
        aliases: [],
        summary: "",
        args: "",
        takes_args: true,
        group: "session",
        run: "engine",
        source: "builtin",
        project: false,
        busy: "wait",
        hidden: false,
      },
      {
        name: "kanban",
        aliases: [],
        summary: "",
        args: "",
        takes_args: true,
        group: "session",
        run: "engine",
        source: "builtin",
        project: false,
        busy: "wait",
        hidden: false,
      },
    ];
    expect(classify("/team", catalog)).toEqual({ kind: "web", name: "team", args: "" });
    expect(classify("/kanban", catalog)).toEqual({ kind: "web", name: "kanban", args: "" });
    expect(classify("/team sync", catalog)).toEqual({ kind: "op", op: { type: "command", name: "team", args: "sync" }, echo: true });
  });
});

describe("the team map and Me", () => {
  it("puts people, repositories, cards, concepts and directives on the pentagon", () => {
    const f = teamFixture();
    const map = teamMap({ status: parseStatus(f.status)!, board: parseBoard(f.board), triage: parseTriage(f.triage), ontology: parseOntology(f.ontology) });
    const t = new KnowledgeTree(map, TEAM_SET);
    expect(t.concepts.map((c) => c.label)).toEqual(["People", "Repositories", "Cards", "Concepts", "Directives"]);
    expect(t.children("set:people").sort()).toEqual(["person:github.com/alice", "person:github.com/bob", "person:github.com/lead"]);
    expect(t.children("set:repositories")).toEqual(["repo:github.com/acme/billing"]);
    expect(t.children("set:cards")).toHaveLength(5);
    // The team's Concept is a node of its own kind, not one of the map's concepts.
    expect(t.children("set:concepts")).toEqual(["concept:invoice-export", "concept:tax"]);
    expect(t.get("concept:tax")!.kind).toBe("lead_concept");
    expect(t.openable("concept:tax")).toBe(true);
    expect(t.children("set:directives")).toHaveLength(2);
    expect(t.conceptLinks.some((l) => [l.a, l.b].sort().join() === "set:cards,set:repositories")).toBe(true);
    const v = layout({ tree: t, chain: [], sel: null, path: null, narrow: false, pinned: new Map() });
    expect(v.placed.map((p) => p.key)).toEqual(TEAM_SET.concepts.map((c) => c.key));
  });

  it("People lists the whole roster, a member who published nothing too (TK6)", () => {
    const f = teamFixture();
    const status = parseStatus({ ...f.status, people: [
      { account: "acct:github.com/lead", role: "lead", status: "active", since: 1 },
      { account: "acct:github.com/quiet", role: "member", status: "active", since: 2 },
      { account: "not an account", role: "member", status: "active", since: 3 },
    ] })!;
    expect(status.people.map((p) => p.account)).toEqual(["acct:github.com/lead", "acct:github.com/quiet"]);
    const t = new KnowledgeTree(teamMap({ status, board: null, triage: null, ontology: null }), TEAM_SET);
    expect(t.children("set:people")).toContain("person:github.com/quiet");
  });

  it("a person opens to repositories and cards, whatever the relation; files and decisions stay in the inspector", () => {
    const f = teamFixture();
    const t = new KnowledgeTree(teamMap({ status: parseStatus(f.status)!, board: parseBoard(f.board), triage: null, ontology: null }), TEAM_SET);
    const opened = parseAnswer({
      kind: "opened",
      node: { id: 1, key: "person:github.com/alice", kind: "person", label: "Alice", display: null, origin: "det", evidence: {}, level: 1 },
      parents: [],
      groups: [
        {
          relation: "works_on",
          outgoing: true,
          kind: null,
          total: 1,
          nodes: [{ id: 10, key: "repo:github.com/acme/billing", kind: "repository", label: "acme/billing", origin: "det", evidence: {} }],
        },
        {
          relation: "links",
          outgoing: true,
          kind: null,
          total: 1,
          nodes: [{ id: 42, key: "card:github.com/acme/billing#42", kind: "card", label: "Invoice export timeout", origin: "det", evidence: {} }],
        },
        {
          relation: "touches",
          outgoing: true,
          kind: null,
          total: 1,
          nodes: [{ id: 60, key: "file:a.rs", kind: "file", label: "a.rs", origin: "det", evidence: {} }],
        },
      ],
      evidence: [],
      notes: [],
    });
    expect(opened?.kind).toBe("opened");
    t.applyOpened(opened as never);
    expect(t.children("person:github.com/alice")).toEqual(["repo:github.com/acme/billing", "card:github.com/acme/billing#42"]);
    expect(t.moreArgs("person:github.com/alice")).toBeNull();
  });

  it("Me: a sixth concept with the person's projects, only for more than one project", () => {
    const me = parseMe({
      projects: [
        {
          hash: "aaaa000000000000",
          name: "billing",
          root: "/w/billing",
          repository: "repo:github.com/acme/billing",
          default_branch: "main",
          last_session_at: 1,
          nodes: 10,
        },
        { hash: "bbbb000000000000", name: "tax", root: "/w/tax", repository: null, default_branch: null, last_session_at: null, nodes: 3, missing: true },
      ],
      repositories: [{ key: "repo:github.com/acme/billing", label: "acme/billing", projects: ["aaaa000000000000"], branches: ["main", "fix-export"] }],
      cards: [],
      links: [{ from: "aaaa000000000000", to: "bbbb000000000000", why: "dependency", label: "serde", count: 1 }],
    })!;
    const t = new KnowledgeTree(
      { map: { nodes: 0, edges: 0, files: 0, sessions: 0, model_nodes: 0, last_build_at: null, bytes_on_disk: 0 }, top: [], sizes: {}, links: [], within: {} },
      withMe(PROJECT_SET),
    );
    applyMe(t, me);
    expect(t.concepts.map((c) => c.key)).toEqual([...CONCEPTS.map((c) => c.key), ME]);
    // T101-003: the repository, then the folder without one.
    expect(t.children(ME)).toEqual(["repo:github.com/acme/billing", "project:bbbb000000000000"]);
    expect(t.name("project:bbbb000000000000")).toBe("tax (folder gone)");
    expect(t.children("repo:github.com/acme/billing")).toEqual(["project:aaaa000000000000", "branch:github.com/acme/billing@main", "branch:github.com/acme/billing@fix-export"]);
    // The page's own nodes are never asked of the store.
    expect(t.openable("project:aaaa000000000000")).toBe(false);
    expect(t.openable("repo:github.com/acme/billing")).toBe(false);
    expect(parseMe({ projects: "x" })).toBeNull();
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

const button = (root: Element, name: string) => [...root.querySelectorAll("button")].find((b) => b.textContent?.trim().startsWith(name))!;

describe("the Team place against the mock wire", () => {
  beforeEach(() => {
    localStorage.clear();
    slot.setState(emptySlot);
    teamUpdates.setState({ last: null });
    team.setState({ status: null, start: null, view: "map", person: null, node: null });
  });
  afterEach(() => {
    controller?.stop();
    act(() => openPage(null));
    document.body.innerHTML = "";
  });

  it("the sidebar has no Team in a build without /team (with /team it is always there: team-start.test.tsx)", async () => {
    await connect({});
    const bare = await mount(<Sidebar ready project="p" />);
    await settle();
    expect(button(bare, "Team")).toBeUndefined();
  });

  it("the sidebar lists Team when a team is configured, and opens it", async () => {
    await connect({ team: teamFixture() });
    const side = await mount(<Sidebar ready project="p" />);
    await settle();
    expect(button(side, "Team")).toBeDefined();
    act(() => button(side, "Team").click());
    expect(pages.getState().page).toBe("team");
  });

  it("the head says the state; the tabs move with the arrow keys; hostile titles are text", async () => {
    const data = teamFixture();
    Object.assign(data.status, { refused: ['comment acme/billing#9: "hello": the forge refused it (not found); not kept'] });
    const mock = await connect({ team: data });
    act(() => showTeam("directives"));
    const root = await mount(<Team />);
    await settle(10);
    expect(root.querySelector(".team-name")!.textContent).toBe("billing");
    expect(root.textContent).toContain("1 session waits for your answer");
    expect(root.textContent).toContain("1 file withheld");
    // T106-002: what the forge refused is said with its text
    expect(root.textContent).toContain('Not sent: comment acme/billing#9: "hello"');
    // `/team` first (the sidebar may ask it too), then the three views.
    expect(mock.team!.sent.filter((c) => c !== "/team")).toEqual(["/kanban --all", "/team triage", "/ontology"]);
    const tabs = [...root.querySelectorAll('[role="tab"]')].map((t) => t.textContent);
    expect(tabs).toEqual(["Map", "Board", "Triage1 to triage", "Directives1 new", "Ontology"]);
    expect(root.textContent).toContain(HOSTILE_TITLE.replace("‮", "\\u{202e}"));
    expect(root.querySelectorAll("script, img, a")).toHaveLength(0);
    const sel = root.querySelector('[role="tab"][aria-selected="true"]')!;
    await act(async () => void sel.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true })));
    expect(team.getState().view).toBe("ontology");
  });

  it("says so when the team history has merge commits (T48-019), and only then", async () => {
    const f = teamFixture();
    expect(parseStatus(f.status)!.merged).toBe(false);
    const status = { ...f.status, merged: true };
    await connect({ team: { ...f, status } });
    act(() => showTeam("directives"));
    const root = await mount(<Team />);
    await settle(10);
    expect(root.querySelector('[role="status"]')!.textContent).toContain(
      "The team history has merge commits: which record came first across merged branches is not guaranteed.",
    );
  });

  it("a directive opens as text: its body is never markup", async () => {
    await connect({ team: teamFixture() });
    act(() => showTeam("directives"));
    const root = await mount(<Team />);
    await settle(10);
    const opens = [...root.querySelectorAll("button")].filter((b) => b.textContent === "Open as text");
    act(() => opens[1]!.click());
    await settle(4);
    const pre = root.querySelector(".dir-text pre")!;
    expect(pre.textContent).toContain(HOSTILE_BODY.split("\n")[0]);
    expect(root.querySelectorAll("script, img, strong")).toHaveLength(0);
  });

  it("the board: lane counts and chips; a script's click or drop pins nothing", async () => {
    const mock = await connect({ team: teamFixture() });
    act(() => showTeam("board"));
    const root = await mount(<Team />);
    await settle(10);
    expect([...root.querySelectorAll(".lane-head")].map((h) => h.textContent)).toEqual(["Backlog 1", "Next 1", "Doing 1", "Review 1", "Done 1"]);
    const review = root.querySelector('[data-key="card:github.com/acme/billing#42"]')!;
    expect([...review.querySelectorAll(".chip")].map((c) => c.textContent)).toEqual(["maybe 2", "PR #88", "3 sessions"]);
    expect(root.querySelector('[data-key="card:github.com/acme/billing#40"] .chip-warn')!.textContent).toBe("stalled");
    expect(root.querySelector('[data-key="card:github.com/acme/billing#30"]')!.textContent).toContain("pinned by lead");
    expect(root.textContent).toContain("Try the new parser");
    const before = mock.team!.sent.length;
    // A synthesised drop (isTrusted false) on Done.
    const done = root.querySelectorAll(".lane")[4]!;
    const drop = new Event("drop", { bubbles: true, cancelable: true }) as Event & { dataTransfer: unknown };
    drop.dataTransfer = { getData: () => "card:github.com/acme/billing#42", types: ["text/x-hae-card"] };
    act(() => void done.dispatchEvent(drop));
    // The card opens in place; Move to + Pin by a script's submit sends nothing either.
    act(() => (review.querySelector(".tcard-title") as HTMLButtonElement).click());
    const select = review.querySelector("select")!;
    act(() => {
      select.value = "done";
      select.dispatchEvent(new Event("change", { bubbles: true }));
    });
    act(() => button(review, "Pin").click());
    await settle(3);
    expect(mock.team!.sent.length).toBe(before);
    expect(review.textContent).toContain("PR #88 opened by bob");
  });

  it("export_saves_what_the_host_returned", async () => {
    const file = { name: "hae-board-billing-2026-12-28.html", html: "<!doctype html><title>billing</title>" };
    const mock = await connect({ team: teamFixture(), attach: {}, boardExport: file });
    act(() => showTeam("board"));
    const root = await mount(<Team />);
    await settle(10);
    const blobs: Blob[] = [];
    const saved: [string, string][] = [];
    const made = vi.spyOn(URL, "createObjectURL").mockImplementation((b) => `blob:${blobs.push(b as Blob)}`);
    const click = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (this: HTMLAnchorElement) {
      saved.push([this.href, this.download]);
    });
    act(() => button(root, "Export the board…").click());
    await settle(4);
    expect(saved).toEqual([["blob:1", file.name]]);
    expect(blobs[0]!.type).toBe("text/html");
    expect(await blobs[0]!.text()).toBe(file.html);
    const repository = teamFixture().board.repository;
    expect(mock.boardExports).toEqual([repository ? { repository } : {}]);
    expect(root.querySelector(".board-saved")!.textContent).toMatch(/^wrote hae-board-billing-2026-12-28\.html \(5 cards in 5 lanes; the forge was read .+ ago\)$/);
    made.mockRestore();
    click.mockRestore();
  });

  it("the board's export: the host's refusal is said; a window that may not write has no way in", async () => {
    await connect({ team: teamFixture(), attach: {}, boardExport: [-32603, "the board was not saved: <b>no</b>"] });
    act(() => showTeam("board"));
    const root = await mount(<Team />);
    await settle(10);
    act(() => button(root, "Export the board…").click());
    await settle(4);
    expect(root.querySelector('[role="alert"]')!.textContent).toContain("the board was not saved: <b>no</b>");
    expect(root.querySelector(".board-saved")).toBeNull();
    app.setState({ attach: null });
    await settle(2);
    expect(button(root, "Export the board…").disabled).toBe(true);
    expect(root.textContent).toContain("this tab may not write");
  });

  it("triage: reasons, the accuracy words, actions that need a person's click", async () => {
    const mock = await connect({ team: teamFixture() });
    act(() => showTeam("triage"));
    const root = await mount(<Team />);
    await settle(10);
    expect(root.textContent).toContain("same folder crates/billing/src");
    expect(root.textContent).toContain("75 % of the vote");
    const before = mock.team!.sent.length;
    act(() => button(root, "Confirm").click());
    act(() => button(root, "No card").click());
    await settle(3);
    expect(mock.team!.sent.length).toBe(before);
  });

  it("no team: the place is the start page (V0.3.1 §12; its states in team-start.test.tsx)", async () => {
    await connect({ teamStart: startFixture() });
    const root = await mount(<Team />);
    await settle(4);
    expect(root.querySelector("h2")!.textContent).toBe("Start a team for acme/tamarind");
  });
});

describe("the card question (TK6)", () => {
  it("names the card and the /card command that answers it, on one line", async () => {
    const { cardQuestion } = await import("../src/state/app");
    expect(cardQuestion("card:github.com/acme/billing#42", "Export\ntimeout")).toBe(
      'On card #42 "Export timeout"? Type /card 42 to link this chat to it; otherwise it stays a "maybe".',
    );
  });
});
