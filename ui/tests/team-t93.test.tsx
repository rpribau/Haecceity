// T93-002: a moved card is drawn in its new lane at the drop, goes back with the refusal when the engine refuses, and
// after the reply only the board is read again.
import { act } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockWire, MOCK_DEFAULTS } from "../e2e/mock-wire";
import { teamFixture } from "../e2e/team-fixtures";
import { showTeam, team } from "../src/pages/team/state";
import { Team } from "../src/pages/team/Team";
import { controller, start } from "../src/start";
import { emptySlot } from "../src/state/slot";
import { connection, slot } from "../src/state/store";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

// jsdom makes no trusted drop; the gesture rule itself is tested in team.test.tsx.
vi.mock("../src/dialogs/gesture", async (real) => ({ ...(await real<object>()), trustedOk: () => true }));

const frame = () => new Promise((r) => setTimeout(r, 20));
const settle = async (n = 15) => {
  for (let i = 0; i < n; i++) await act(frame);
};
const CARD = "card:github.com/acme/billing#42";

async function board(view: "board" | "ontology" = "board", fixture = teamFixture()) {
  const mock = createMockWire({ team: fixture });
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
  act(() => showTeam(view));
  const root = await mount(<Team />);
  await settle();
  const lane = () => root.querySelector(`[data-key="${CARD}"]`)!.closest("section")!.getAttribute("aria-labelledby");
  const dropOn = (i: number) => {
    const drop = new Event("drop", { bubbles: true, cancelable: true }) as Event & { dataTransfer: unknown };
    drop.dataTransfer = { getData: () => CARD, types: ["text/x-hae-card"] };
    act(() => void root.querySelectorAll(".lane")[i]!.dispatchEvent(drop));
  };
  return { mock, root, lane, dropOn };
}

describe("T93-002: moving a card", () => {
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

  it("is drawn at the drop, and only the board is read again", async () => {
    const { mock, lane, dropOn } = await board();
    const before = mock.team!.sent.length;
    dropOn(4);
    expect(lane()).toBe("lane-done");
    await settle();
    expect(lane()).toBe("lane-done");
    // The mock then says `team_updated`, which reads everything again; the board is read first either way.
    expect(mock.team!.sent.slice(before, before + 2)).toEqual([`/card pin ${CARD} done`, "/kanban --all"]);
  });

  it("goes back, with the refusal shown, when the engine refuses", async () => {
    const { mock, root, lane, dropOn } = await board();
    const run = mock.team!.run;
    mock.team!.run = (name, args) => (name === "card" ? { text: "not pinned: queued (offline)", error: true } : run(name, args));
    dropOn(4);
    expect(lane()).toBe("lane-done");
    await settle();
    expect(lane()).toBe("lane-review");
    expect(root.querySelector('[role="alert"]')!.textContent).toBe("not pinned: queued (offline)");
  });
});

describe("T93-003: a slow action of the place", () => {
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

  // Ends with the held command answered: the lines of `commandInTurn` outlive the page.
  it("says it is working and holds no card move", async () => {
    const { mock, root, lane, dropOn } = await board();
    const send = controller!.send.bind(controller!);
    let release = () => {};
    vi.spyOn(controller!, "send").mockImplementation((op) =>
      op.type === "command" && op.args === "publish ses_01" ? new Promise<void>((done) => (release = () => done(void send(op)))) : send(op),
    );
    const publish = [...root.querySelectorAll("button")].find((b) => b.textContent!.startsWith("Publish"))!;
    act(() => publish.click());
    await settle(3);
    expect(publish.getAttribute("aria-busy")).toBe("true");
    expect(root.textContent).toContain("Publishing…");
    dropOn(4);
    await settle();
    expect(mock.team!.sent).toContain(`/card pin ${CARD} done`);
    expect(lane()).toBe("lane-done");
    act(() => release());
    await settle();
    expect(publish.isConnected && publish.getAttribute("aria-busy")).toBeFalsy();
    expect(mock.team!.sent).toContain("/team publish ses_01");
  });
});

describe("T93-004: a push that failed", () => {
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

  const button = (root: Element, text: string) => [...root.querySelectorAll("button")].find((b) => b.textContent!.startsWith(text))!;

  it("keeps saying a record waits after the last pending session leaves the list", async () => {
    const { mock, root } = await board();
    const run = mock.team!.run;
    const kept = "not published yet: packet 019b is kept on this machine and the next sync sends it";
    mock.team!.run = (name, args) => (args === "publish ses_01" ? { ...run(name, args)!, text: kept } : run(name, args));
    act(() => button(root, "Publish").click());
    await settle();
    expect(button(root, "Publish it")).toBeUndefined();
    expect(root.textContent).toContain(kept);
  });

  it("keeps what was typed when a concept is refused", async () => {
    const { mock, root } = await board();
    const run = mock.team!.run;
    mock.team!.run = (name, args) => (name === "ontology" && args ? { text: "not done: nothing was changed", error: true } : run(name, args));
    act(() => showTeam("ontology"));
    await settle();
    const input = root.querySelector<HTMLInputElement>("form.dir-form input")!;
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "Exports");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    act(() => button(root.querySelector("form.dir-form")!, "").click());
    await settle();
    expect(root.querySelector('[role="alert"]')!.textContent).toBe("not done: nothing was changed");
    expect(input.value).toBe("Exports");
  });
});

describe("T98-009: a retired concept", () => {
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

  it.each([true, false])("is restored where it is listed, by a lead only (lead: %s)", async (lead) => {
    const f = teamFixture();
    f.ontology.lead = lead;
    f.ontology.concepts[1]!.status = "retired";
    const { mock, root } = await board("ontology", f);
    expect(root.textContent).toContain("1 retired concept");
    const restore = root.querySelector<HTMLButtonElement>('button[aria-label="Restore Tax"]');
    expect(restore !== null).toBe(lead);
    if (!restore) return;
    act(() => restore.click());
    await settle();
    expect(mock.team!.sent).toContain("/ontology restore tax");
    expect(root.textContent).not.toContain("retired concept");
  });
});

describe("T102-003: a record of another folder", () => {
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

  it("is named with its folder, and Publish sends this folder's newest", async () => {
    const f = teamFixture();
    const [here] = f.status.pending_publish;
    const there = { ...here!, session: "ses_02", title: "Ledger totals", folder: "/work/ledger" };
    f.status.pending_publish.push(there);
    const { mock, root } = await board("board", f);
    expect(root.textContent).toContain("1 session waits for your answer");
    expect(root.textContent).toContain("open Haecceity there to publish: Ledger totals (/work/ledger)");
    act(() => [...root.querySelectorAll("button")].find((b) => b.textContent === "Publish it")!.click());
    await settle();
    expect(mock.team!.sent).toContain("/team publish ses_01");
  });
});
