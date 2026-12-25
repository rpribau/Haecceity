// T78-001: the scope's repositories are on the team map, and New card says the card was created.
import { act } from "react";
import { describe, expect, it, vi } from "vitest";
import { createMockWire, MOCK_DEFAULTS } from "../e2e/mock-wire";
import { ChatSheetHost, openSheet } from "../src/dialogs/ChatSheets";
import { connection } from "../src/state/store";
import { start } from "../src/start";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";
import { KnowledgeTree } from "../src/pages/knowledge/tree";
import { parseStatus } from "../src/pages/team/data";
import { teamMap, TEAM_SET } from "../src/pages/team/map";
import { teamFixture } from "../e2e/team-fixtures";

// jsdom makes no trusted click; the gesture rule itself is tested in chats.test.tsx.
vi.mock("../src/dialogs/gesture", async (real) => ({ ...(await real<object>()), trustedOk: () => true }));

const frame = () => new Promise((r) => setTimeout(r, 30));
const settle = async () => {
  for (let i = 0; i < 12; i++) await act(async () => void (await frame()));
};

describe("T78-001", () => {
  it("lists a repository of the scope that has no card, session or proposal", () => {
    const status = parseStatus({ ...teamFixture().status, repositories: ["repo:github.com/alice/site", 3, "not one"] })!;
    expect(status.repositories).toEqual(["repo:github.com/alice/site"]);
    const t = new KnowledgeTree(teamMap({ status, board: null, triage: null, ontology: null }), TEAM_SET);
    expect(t.children("set:repositories")).toContain("repo:github.com/alice/site");
  });

  it("New card says the card was created, and the board is read again", async () => {
    const mock = createMockWire({ knowledge: true, chats: {} });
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
    await mount(<ChatSheetHost />);
    const reload = vi.fn();
    act(() => openSheet({ kind: "card", note: null, done: reload }));
    await settle();
    const sheet = () => document.querySelector<HTMLElement>(".ch-dlg")!;
    const input = sheet().querySelector<HTMLInputElement>("#ch-card-title")!;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "Upload limits");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await settle();
    const button = (text: string) => [...sheet().querySelectorAll("button")].find((b) => b.textContent === text)!;
    await act(async () => button("Put it on the board").click());
    await settle();
    expect(sheet().querySelector('[role="status"]')!.textContent).toBe("Card created: it is on the team board.");
    expect(reload).toHaveBeenCalledOnce();
    expect(mock.chats.writes).toEqual(["card new Upload limits"]);
    await act(async () => button("Close").click());
    await settle();
    expect(document.querySelector(".ch-dlg")).toBeNull();
  });
});
