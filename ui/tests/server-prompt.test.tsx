// 0.3.2 MP1 (V0.3.2-PART-B.md §5.2): a server's prompts in the `/` list, the ask before one is sent, and the message
// after.
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { serverOffers, serverPromptAsk } from "../e2e/attach-fixtures";
import { askSummary } from "../src/dialogs/Cards";
import type { AgentEvent, PermissionReply } from "../src/gen";
import { emptySlot, fromHistory, reduce, serverPrompt, type SlotState } from "../src/state/slot";
import { slashRows, withServerPrompts } from "../src/commands";
import { slot } from "../src/state/store";
import { openPage, type Opened } from "./composer-helpers";

let page: Opened | undefined;
afterEach(async () => {
  await page?.close();
  page = undefined;
});

const ask = serverPromptAsk();
const { typed, text } = ask.metadata as { typed: string; text: string };
const fold = (events: AgentEvent[], from: SlotState = emptySlot) => events.reduce((s, event, i) => reduce(s, { seq: from.seq + i + 1, event }), from);
const users = (s: SlotState) => s.blocks.filter((b) => b.kind === "user");
const resolved = (reply: PermissionReply): AgentEvent[] => [
  { type: "permission_requested", request: ask },
  { type: "permission_resolved", request_id: ask.id, reply },
];
const emit = async (...events: AgentEvent[]) => {
  await act(async () => events.forEach((e) => page!.mock.emit("s1", e)));
  await page!.wait(60);
};

describe("a server's prompts", () => {
  it("are rows only while the server is connected, and never under a name the catalog has", () => {
    const s = fold(serverOffers);
    const rows = slashRows(withServerPrompts([], s.offers, s.mcp), "/lin");
    expect(rows.map((r) => [r.name, r.args, r.takes_args, r.server])).toEqual([
      ["linear:standup", "", false, "linear"],
      ["linear:triage", "<issue> [note]", true, "linear"],
    ]);
    const mine = { ...rows[0]!, server: undefined, summary: "mine" };
    expect(withServerPrompts([mine], s.offers, s.mcp).filter((r) => r.name === mine.name)).toEqual([mine]);
    expect(withServerPrompts([], s.offers, { linear: { type: "disabled" } })).toEqual([]);
    expect(withServerPrompts([], fold([{ type: "mcp_offers", server: "linear", prompts: [], resources: 0 }], s).offers, s.mcp)).toEqual([]);
  });

  it("a sent one is the typed line with the server's text under it, live and from history", () => {
    const own = { ...emptySlot, blocks: [{ kind: "user" as const, id: "u", text: typed }] };
    const from = { server: "linear", text };
    expect(users(fold(resolved({ type: "once" }), own))).toMatchObject([{ id: "u", text: typed, from }]);
    // A window that did not type it draws it too.
    expect(users(fold(resolved({ type: "once" })))).toMatchObject([{ text: typed, from }]);
    expect(fromHistory([{ role: "user", content: `${typed}\n\n${text}` }]).blocks).toMatchObject([{ text: typed, from }]);
    // Pasted text and another server's block are the person's own.
    for (const content of [`see\n\n${text}`, `/other:triage\n\n${text}`, text, typed]) expect(serverPrompt(content)).toBeNull();
  });

  it("a cancelled one leaves no message, and takes no other one away", () => {
    const own = { ...emptySlot, blocks: [{ kind: "user" as const, id: "a", text: "hello" }, { kind: "user" as const, id: "u", text: typed }] };
    const no = resolved({ type: "reject", feedback: null });
    expect(users(fold(no, own)).map((b) => b.id)).toEqual(["a"]);
    expect(users(fold(no, { ...own, blocks: own.blocks.slice(0, 1) })).map((b) => b.id)).toEqual(["a"]);
    expect(fold(no, own).blocks.at(-1)).toMatchObject({ kind: "notice", text: "Nothing was sent." });
  });

  it("the ask shows the whole text as text, with two answers and no always", async () => {
    page = await openPage({ attach: {} });
    const hostile = { ...ask, always: ["*"], metadata: { ...(ask.metadata as object), text: "**b** <img src=x>\u202e" } };
    await emit({ type: "permission_requested", request: hostile });
    const card = page.box.querySelector<HTMLElement>("section.ask")!;
    expect(card.querySelector(".ask-q")!.textContent).toBe('The server "linear" wants to send this as your message');
    expect(card.querySelector("pre")!.textContent).toBe("**b** <img src=x>\\u{202e}");
    expect(card.querySelectorAll("img, b, strong")).toHaveLength(0);
    expect([...card.querySelectorAll("button")].map((b) => b.textContent)).toEqual(["Send", "Cancel"]);
    // A script's click answers nothing.
    await page.click(".ask-btn.primary");
    expect(slot.getState().pending).toHaveLength(1);
    expect(askSummary(ask)).toBe('the server "linear" wants to send this as your message');
  });
});
