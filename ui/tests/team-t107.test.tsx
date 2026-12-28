// T107: the team map's side panel says what that map is read from, never "Not built yet" of a store that has no build
// (T107-005); a concept's other names are listed and a lead takes one away (T107-004); a file made in more chats than
// one answer holds says how many (T107-001).
import { act } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockWire, MOCK_DEFAULTS } from "../e2e/mock-wire";
import { teamFixture } from "../e2e/team-fixtures";
import { parseMade, W } from "../src/pages/knowledge/chats";
import { showTeam, team } from "../src/pages/team/state";
import { Team } from "../src/pages/team/Team";
import { teamUpdates } from "../src/state/app";
import { openPage } from "../src/state/dialogs";
import { emptySlot } from "../src/state/slot";
import { connection, slot } from "../src/state/store";
import { controller, start } from "../src/start";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

// jsdom's clicks are not a person's.
vi.mock("../src/dialogs/gesture", async (real) => ({ ...(await real<object>()), trustedOk: () => true }));

const frame = () => new Promise((r) => setTimeout(r, 30));
async function until(what: () => unknown) {
  for (let i = 0; i < 60 && !what(); i++) await act(async () => void (await frame()));
  expect(what()).toBeTruthy();
}

describe("T107", () => {
  beforeEach(async () => {
    localStorage.clear();
    slot.setState(emptySlot);
    teamUpdates.setState({ last: null });
    team.setState({ status: null, start: null, view: "map", person: null, node: null });
    const mock = createMockWire({ team: teamFixture("lead") });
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

  it("T107-005: the map's panel is the team's, not a project that was never built", async () => {
    const m = await mount(<Team />);
    await until(() => m.querySelector('section[aria-label="Groups"]'));
    const panel = m.querySelector('section[aria-label="Groups"]')!.parentElement!;
    expect(panel.textContent).toContain("from the work the team published");
    expect(panel.textContent).not.toMatch(/Not built yet|0 files|0 sessions/);
    expect(panel.querySelector("h2")!.textContent).toBe("The team");
  });

  it("T107-004: a lead takes another name from a concept", async () => {
    const m = await mount(<Team />);
    await until(() => m.querySelector(".team-name"));
    act(() => showTeam("ontology"));
    await until(() => m.textContent?.includes("also invoice csv"));
    const button = (text: string) => [...m.querySelectorAll("button")].find((b) => b.textContent === text);
    act(() => button("Other names")!.click());
    act(() => button("Remove invoice csv")!.click());
    await until(() => !m.textContent?.includes("also invoice csv"));
  });

  it("T107-001: the head counts every chat, also those past the answer", () => {
    const subject = { id: 1, key: "file:a.py", kind: "file", label: "a.py", origin: "det", evidence: {}, score: 0 };
    expect(parseMade({ answer: { kind: "made", subject, chats: [], more: 6 } })?.more).toBe(6);
    expect(W.madeIn(20, 6)).toBe("Made in 26 chats, the newest 20 read");
    expect(W.madeIn(2)).toBe("Made in 2 chats");
  });
});
