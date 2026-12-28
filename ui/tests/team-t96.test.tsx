// T96: the board holds every repository in the team's scope (its cards say which), a pin is taken back from the card,
// and a team-only card is never shown or asked about by its key.
import { act } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockWire, MOCK_DEFAULTS } from "../e2e/mock-wire";
import { teamFixture } from "../e2e/team-fixtures";
import { teamMap } from "../src/pages/team/map";
import { parseBoard, parseStatus } from "../src/pages/team/data";
import { showTeam, team } from "../src/pages/team/state";
import { Team } from "../src/pages/team/Team";
import { controller, start } from "../src/start";
import { cardQuestion, cardWords } from "../src/state/app";
import { emptySlot } from "../src/state/slot";
import { connection, slot } from "../src/state/store";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

// jsdom makes no trusted click; the gesture rule itself is tested in team.test.tsx.
vi.mock("../src/dialogs/gesture", async (real) => ({ ...(await real<object>()), trustedOk: () => true }));

const frame = () => new Promise((r) => setTimeout(r, 20));
const settle = async (n = 15) => {
  for (let i = 0; i < n; i++) await act(frame);
};
const ORDERS = "card:github.com/acme/orders#42";
const TEAM_CARD = "card:0123456789abcdef/019b2c4e-5a00-7000-8000-000000000001";

/** What `/kanban --all` answers: the fixture's repository, the same number in another one, and a team-only card. */
function everywhere() {
  const f = teamFixture();
  const backlog = f.board.lanes.find((l) => l.lane === "backlog")!.cards;
  const like = f.board.lanes.flatMap((l) => l.cards)[0]!;
  const card = { ...like, lane: "backlog", assignees: [], maybe: 0, pull_requests: [], pinned_open: false };
  backlog.push({ ...card, key: ORDERS, repository: "repo:github.com/acme/orders", number: 42, title: "Place an order", status_by: `pin:${f.status.account}` });
  backlog.push({ ...card, key: TEAM_CARD, number: null as never, title: "Plan the week", status_by: "default" });
  Object.assign(f.board, { repository: null });
  return f;
}

describe("T96: the team's board", () => {
  beforeEach(() => {
    localStorage.clear();
    slot.setState(emptySlot);
    connection.setState({ status: "connecting" });
    team.setState({ status: null, start: null, view: "map", person: null, node: null });
  });
  afterEach(() => {
    controller?.stop();
    document.body.innerHTML = "";
  });

  it("asks for every repository, says whose card each is, and unpins", async () => {
    const mock = createMockWire({ team: everywhere() });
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
    });
    act(() => showTeam("board"));
    const root = await mount(<Team />);
    await settle();
    expect(mock.team!.sent).toContain("/kanban --all");
    expect(mock.team!.sent).not.toContain("/kanban");
    const card = (key: string) => root.querySelector(`[data-key="${key}"]`)!;
    const ref = (key: string) => card(key).querySelector(".tcard-ref")!.textContent;
    expect(ref(ORDERS)).toBe("acme/orders#42");
    expect(ref("card:github.com/acme/billing#42")).toBe("acme/billing#42");
    expect(ref(TEAM_CARD)).toBe("Team card");

    act(() => card(TEAM_CARD).querySelector<HTMLButtonElement>(".tcard-title")!.click());
    expect(card(TEAM_CARD).textContent).toContain("Open in the team repository");
    expect(card(TEAM_CARD).textContent).not.toContain("019b2c4e");
    const unpin = (key: string) => [...card(key).querySelectorAll("button")].find((b) => b.textContent === "Unpin");
    expect(unpin(TEAM_CARD)).toBeUndefined();

    act(() => card(ORDERS).querySelector<HTMLButtonElement>(".tcard-title")!.click());
    act(() => unpin(ORDERS)!.click());
    await settle();
    expect(mock.team!.sent).toContain(`/card unpin ${ORDERS}`);
    expect(unpin(ORDERS)).toBeUndefined();
  });

  it("puts every repository's cards on the map", () => {
    const f = everywhere();
    const map = teamMap({ status: parseStatus(f.status)!, board: parseBoard(f.board), ontology: null, triage: null });
    const keys = map.top.map((n) => n.key);
    expect(keys).toContain(ORDERS);
    expect(keys).toContain("repo:github.com/acme/orders");
  });
});

describe("T96-011: the card question", () => {
  it("names a team-only card by its title, and a command the engine takes", () => {
    expect(cardWords(TEAM_CARD, "Plan\nthe week")).toEqual({ name: '"Plan the week"', number: null, command: `/card ${TEAM_CARD}` });
    expect(cardQuestion(TEAM_CARD, "Plan the week")).toBe(
      `On card "Plan the week"? Type /card ${TEAM_CARD} to link this chat to it; otherwise it stays a "maybe".`,
    );
  });
});
