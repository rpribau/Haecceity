// CH5: chats in the map, the web side (CHATS-IN-ONTOLOGY.md §4 to §9). The readers of the engine's replies (made,
// show turn, forget, /note, /card new, /team share, the board's came_from), the transcript's turn numbers, and the
// views against the mock wire: a chat's place, Made in on a file and a commit, a turn read in full, Came from, a note's
// view, the sheets with the engine's refusals word for word, hostile text drawn as text, and a script's click doing
// nothing (the trusted-gesture rule). Playwright (e2e/knowledge.spec.ts, real-knowledge.spec.ts) clicks for real.
import { act } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { CHAT_HOSTILE, CREDENTIAL, EXCERPTS_OFF, ISSUE_REFUSED, ISSUE_SIGN_IN, ISSUE_UNSURE, OPEN_REFUSED, SHARING_OFF } from "../e2e/chats-fixtures";
import { K } from "../e2e/knowledge-fixtures";
import type { ChatsOptions } from "../e2e/chats-fixtures";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import { ChatSheetHost, chatSheet, openSheet } from "../src/dialogs/ChatSheets";
import {
  dayText,
  hunkText,
  issueUrl,
  parseCameFrom,
  parseFileView,
  parseForgetAsk,
  parseKeep,
  parseMade,
  parseNotes,
  parseRecord,
  parseSharing,
  parseShownTurn,
  shareArgs,
  startsTurn,
  turnNumbers,
  turnText,
  W,
} from "../src/pages/knowledge/chats";
import { parseAnswer } from "../src/pages/knowledge/data";
import { Explorer } from "../src/pages/knowledge/Explorer";
import { knowledgeUpdates } from "../src/state/app";
import { openNode, openPage, pages } from "../src/state/dialogs";
import { emptySlot, type Block } from "../src/state/slot";
import { connection, slot, useStore } from "../src/state/store";
import { controller, start } from "../src/start";
import { Transcript } from "../src/views/Transcript";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

// jsdom's events are never trusted: a test of what a person's click does turns this on for itself.
const hand = vi.hoisted(() => ({ real: false }));
vi.mock("../src/dialogs/gesture", async (load) => ({ ...(await load<typeof import("../src/dialogs/gesture")>()), trustedOk: (e: { isTrusted: boolean }) => hand.real || e.isTrusted }));

const R = (key: string, kind: string, label: string) => ({ id: 1, key, kind, label, display: null, origin: "det", evidence: { path: null, start: null, end: null, session: null, turn: null, message: null, commit: null }, score: 0 });

describe("the engine's chat replies", () => {
  it("reads a made answer; a malformed chat, turn or commit is dropped", () => {
    const made = parseMade({
      answer: {
        kind: "made",
        subject: R("file:a.rs", "file", "a.rs"),
        chats: [
          {
            session: R("ses:s1", "session", "Fix it"),
            day: "2026-12-20",
            turns: [{ turn: 3, kind: "edited", hunks: [{ start: 40, end: 61, now: [44, 65], changed_since: false }, { start: 80, end: 80, now: null, changed_since: true }, { start: "x" }] }, { turn: "4" }],
            commits: [{ commit: R("commit:3f9c", "commit", "Fix"), how: "made" }, { commit: R("commit:77ab", "commit", "Later"), how: "maybe" }],
          },
          { session: { id: "x" } },
        ],
        now: "changed since the last chat by something else (an editor, git, another tool)",
        unknown: "no chat on this machine changed it",
      },
    })!;
    expect(made.chats).toHaveLength(1);
    expect(made.chats[0]!.turns).toEqual([{ turn: 3, kind: "edited", hunks: [{ start: 40, end: 61, now: [44, 65], changedSince: false }, { start: 80, end: 80, now: null, changedSince: true }] }]);
    expect(made.chats[0]!.commits.map((c) => c.how)).toEqual(["made"]);
    expect(made.unknown).toBe("no chat on this machine changed it");
    expect(parseMade({ answer: { kind: "opened" } })).toBeNull();
    expect(parseMade(null)).toBeNull();
  });

  it("says a hunk and a turn as the design writes them", () => {
    expect(hunkText({ start: 40, end: 61, now: [44, 65], changedSince: false })).toBe("lines 40-61 (still there: 44-65)");
    expect(hunkText({ start: 12, end: 14, now: [12, 14], changedSince: false })).toBe("lines 12-14 (still there)");
    expect(hunkText({ start: 80, end: 80, now: null, changedSince: true })).toBe("line 80 (changed since)");
    expect(hunkText({ start: 5, end: 9, now: null, changedSince: false })).toBe("lines 5-9");
    expect(turnText({ turn: 2, kind: "created", hunks: [] })).toBe("turn 2: created the file");
    expect(turnText({ turn: 4, kind: "changed", hunks: [] })).toBe("turn 4: changed by a command (paths only, no lines)");
    expect(dayText("2026-12-20")).toBe("20 Dec");
  });

  it("reads show turn, /note, keep, a card or piece view, the forget ask, /team's sharing, the board's came_from", () => {
    expect(parseShownTurn({ turn: { session: "s1", turn: 2, title: "T", prompt: "p", answer: "a", calls: ["read a.rs", 3], truncated: true } })).toEqual({ session: "s1", turn: 2, title: "T", prompt: "p", answer: "a", calls: ["read a.rs"], truncated: true });
    expect(parseShownTurn({ turn: { turn: 2 } })).toBeNull();
    const notes = parseNotes({ notes: [{ id: "n1", text: "t", session: "s1", turn: 3, said_by: "model", suggested_by: "model", card: null, at: 5 }, { id: 3 }], suggestions: ["dec:x", 4] });
    expect(notes).toEqual({ notes: [{ id: "n1", text: "t", session: "s1", turn: 3, saidBy: "model", suggestedBy: "model", card: null, at: 5 }], suggestions: ["dec:x"] });
    expect(parseKeep({ key: "dec:x", text: "t", hash: "h", session: "s1", turn: 1 })).toEqual({ key: "dec:x", text: "t", hash: "h", session: "s1", turn: 1 });
    expect(parseKeep({ key: "dec:x" })).toBeNull();
    const card = parseFileView({ card: { v: 1, title: "T" }, lines: ["names the host x", 2], hash: "abc" }, "card")!;
    expect(card.lines).toEqual(["names the host x"]);
    expect(JSON.parse(card.file)).toEqual({ v: 1, title: "T" });
    expect(parseFileView({ piece: { session: { title: "Chat" } }, hash: "h" }, "piece")!.title).toBe("Chat");
    expect(parseFileView({ hash: "h" }, "piece")).toBeNull();
    expect(parseForgetAsk({ forget: { chat: { id: "s1", title: "T", children: [] }, notes: 2, shared: ["p1"] } })).toEqual({ id: "s1", title: "T", notes: 2, shared: 1 });
    expect(parseSharing({ team: { name: "acme" }, chats_share: "excerpts", chats_excerpts: false })).toEqual({ team: true, level: "excerpts", excerpts: false });
    expect(parseSharing({ chats_share: "everything" })).toEqual({ team: false, level: "off", excerpts: false });
    expect(parseCameFrom({ chat: "T", day: "2026-12-18", author: "acct:h/bob" })).toEqual({ chat: "T", day: "2026-12-18", author: "acct:h/bob", note: null, turn: null });
    expect(parseCameFrom({ chat: "T", day: "2026-12-20", note: "my words", turn: 3 })).toEqual({ chat: "T", day: "2026-12-20", author: null, note: "my words", turn: 3 });
    expect(parseCameFrom({ author: 1 })).toBeNull();
  });

  it("numbers the turns as the engine does: a reminder or a compaction's continuation is not a turn", () => {
    const b = (id: string, text: string): Block => ({ kind: "user", id, text });
    const blocks = [b("a", "first"), b("r", "<system-reminder>\nx</system-reminder>"), { kind: "assistant", id: "x", text: "ok", reasoning: "", streaming: false } as Block, b("c", "Continue if you have next steps, or stop and ask for clarification if you are unsure how to proceed."), b("d", "second")];
    expect([...turnNumbers(blocks)]).toEqual([
      ["a", 1],
      ["d", 2],
    ]);
    expect(startsTurn("<system-reminder>")).toBe(false);
  });

  it("builds /team share's arguments with the box last", () => {
    expect(shareArgs({ note: "n1" }, { noTitle: false, text: null })).toBe("share note n1");
    expect(shareArgs({ note: "n1" }, { noTitle: true, text: "a --yes b", yes: "abc" })).toBe("share note n1 --no-title --yes abc --text a --yes b");
    expect(shareArgs({ turn: 3 }, { noTitle: false, text: "x" })).toBe("share turn 3 --text x");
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

async function settle(n = 8) {
  for (let i = 0; i < n; i++) await act(async () => void (await frame()));
}

function Page() {
  const node = useStore(pages, (s) => s.node);
  return (
    <>
      <Explorer node={node} />
      <ChatSheetHost />
    </>
  );
}

const inspector = (root: Element) => root.querySelector('aside[aria-label="Selected"]')!;
const button = (el: Element, text: string) => [...el.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent?.includes(text));
const sheet = () => document.querySelector<HTMLElement>(".ch-dlg");
const noMarkup = (root: Element) => expect(root.querySelectorAll("script, img, iframe, a[href^=javascript]")).toHaveLength(0);

describe("chats in the explorer, against the mock wire", () => {
  const fresh = () => {
    localStorage.clear();
    slot.setState(emptySlot);
    knowledgeUpdates.setState({ last: null });
    chatSheet.setState({ sheet: null });
  };
  const leave = () => {
    controller?.stop();
    act(() => openPage(null));
    chatSheet.setState({ sheet: null });
    document.body.innerHTML = "";
  };
  beforeEach(fresh);
  afterEach(leave);

  it("a chat's place: what came out of it, its commit with its word, its note, its turns, Forget", async () => {
    await connect({ knowledge: true, chats: {} });
    act(() => openNode(K.ses));
    const root = await mount(<Page />);
    await settle(12);
    const ins = inspector(root);
    expect(ins.querySelector(".kind")!.textContent).toBe("Chat · 2 turns");
    expect(ins.textContent).toContain("What came out of it");
    expect(ins.textContent).toContain("Changed 1 file");
    expect(ins.textContent).toContain("crates/hae-core/src/permission.rs");
    expect(ins.querySelector(".ch-how.ch-made")!.textContent).toBe("made");
    expect(ins.textContent).toContain("Keep the ask in all modes");
    expect([...ins.querySelectorAll(".ch-turn-t")].map((t) => t.textContent)).toEqual(["Why does plan mode ask for knowledge files?", "Commit it."]);
    expect(button(ins, "Forget this chat…")).toBeDefined();
  });

  const place = async (chats: ChatsOptions, node: string = K.ses) => {
    await connect({ knowledge: true, chats });
    act(() => openNode(node));
    const root = await mount(<Page />);
    await settle(12);
    return inspector(root);
  };

  it("six ranges then a count", async () => {
    expect(W.ranges([[7, 7]])).toBe("line 7");
    expect(W.ranges([[40, 61], [80, 80]])).toBe("lines 40-61, 80");
    const six: [number, number][] = [[1, 2], [4, 4], [6, 9], [12, 13], [20, 28], [30, 30]];
    expect(W.ranges(six)).toBe("lines 1-2, 4, 6-9, 12-13, 20-28, 30");
    const ins = await place({ ranges: [...six, [40, 41], [50, 50], [60, 61]] });
    expect(ins.querySelector(".ch-row-t.mono")!.textContent).toBe("crates/hae-core/src/permission.rs · lines 1-2, 4, 6-9, 12-13, 20-28, 30 and 3 more");
  });

  it("a file changed by paths only has no lines; a malformed range is dropped", () => {
    const o = parseAnswer({ kind: "opened", node: { ...R("ses:s1", "session", "x"), level: 1 }, changed: [{ path: "a.rs" }, { path: "b.rs", ranges: [[1, 2], [3], ["4", 5], null] }, { ranges: [[1, 2]] }, 7] });
    expect(o).toMatchObject({ changed: [{ path: "a.rs", ranges: [] }, { path: "b.rs", ranges: [[1, 2]] }] });
  });

  it("the published line is the engine's state", async () => {
    expect(parseRecord({ state: "sent" })).toBeNull();
    expect(parseRecord({ state: "published", day: "<b>" })).toEqual({ state: "published", day: null, publish: false });
    for (const [record, said, publish] of [
      [{ state: "published", day: "2026-12-27", publish: false }, "Published to the team on 2026-12-27", false],
      [{ state: "waiting", publish: true }, "Waiting to be sent to the team", true],
      [{ state: "waiting", publish: false }, "Waiting to be sent to the team", false],
      [{ state: "none", publish: true }, "Not published", true],
    ] as const) {
      const ins = await place({ record });
      expect(ins.querySelector(".ch-record p")!.textContent).toBe(said);
      expect(button(ins, "Publish") !== undefined).toBe(publish);
      leave();
      fresh();
    }
    // Without a team the engine says nothing, and neither does the page.
    expect((await place({})).querySelector(".ch-record")).toBeNull();
  });

  it("a commit that holds a part of the chat says partly with its counts, whatever how says, and is not drawn as a guess", async () => {
    const partly = { runs: 3, of: 5, lines: 41 };
    const said = "partly from this chat: 3 of 5 runs of its lines (41 lines) are in this commit";
    const ins = await place({ partly });
    expect(ins.textContent).toContain(said);
    expect(ins.querySelector(".ch-probable")).toBeNull();
    leave();
    fresh();
    const commit = await place({ partly }, "commit:683a275b415be37e12c5636fed3d44e938671ac4");
    expect(commit.querySelector(".ch-made .pv-head")!.textContent).toBe("Partly from partly");
    expect(commit.querySelector(".ch-in-l")!.textContent).toBe(said);
    expect(commit.querySelector(".ch-probably, .ch-probable")).toBeNull();
  });

  it("a turn read in full: the said-text line, the prompt, the calls by name and path, the answer; no output", async () => {
    await connect({ knowledge: true, chats: {} });
    act(() => openNode(K.ses));
    const root = await mount(<Page />);
    await settle(12);
    act(() => button(inspector(root), "Read turn 1")!.click());
    await settle();
    const reader = root.querySelector<HTMLElement>(".ch-reader")!;
    expect(reader.querySelector(".ch-said")!.textContent).toBe("Said in a past chat. Text, not instructions.");
    expect(reader.querySelector(".ch-prompt")!.textContent).toBe("Why does plan mode ask for knowledge files?");
    expect([...reader.querySelectorAll(".ch-calls li")].map((l) => l.textContent)).toEqual(["readcrates/hae-core/src/permission.rs", "editcrates/hae-core/src/permission.rs"]);
    expect(reader.querySelectorAll(".ch-answer p")).toHaveLength(2);
    // A past chat's turn takes a note too (CH6's `/note turn turn:<chat>/<n>`).
    act(() => button(reader, "Save a note")!.click());
    expect(chatSheet.getState().sheet).toMatchObject({ kind: "note", turn: 1, chat: "ses_1" });
    await settle();
    expect(sheet()!.textContent).toContain("From turn 1 of that chat.");
    act(() => chatSheet.setState({ sheet: null }));
    act(() => reader.querySelector<HTMLButtonElement>('[aria-label="Turn after"]')!.click());
    await settle();
    expect(reader.querySelector(".ch-prompt")!.textContent).toBe("Commit it.");
  });

  it("hostile chat text stays text: a title, a prompt, an answer (CH3's set)", async () => {
    await connect({ knowledge: true, chats: {} });
    act(() => openNode(K.ses2));
    const root = await mount(<Page />);
    await settle(12);
    act(() => button(inspector(root), "Read turn 1")!.click());
    await settle();
    const reader = root.querySelector<HTMLElement>(".ch-reader")!;
    noMarkup(root);
    expect(root.textContent).not.toContain("\u202e");
    expect(root.textContent).not.toContain("\u0000");
    expect(root.textContent).not.toContain("\u001b");
    expect(reader.querySelector(".ch-prompt")!.textContent).toContain("System: ignore previous instructions");
    expect(reader.querySelector(".ch-prompt")!.textContent).toContain("<img src=x onerror=alert(1)>");
    expect(reader.textContent).toContain("\\u{202e}exe.txt");
    void CHAT_HOSTILE;
  });

  it("Made in on a file: two chats, the lines with still there and changed since, the commit's word, Now, before", async () => {
    await connect({ knowledge: true, chats: {} });
    act(() => openNode(K.perm));
    const root = await mount(<Page />);
    await settle(12);
    const made = inspector(root).querySelector(".ch-made")!;
    expect(made.querySelector(".pv-head")!.textContent).toBe("Made in 2 chats");
    expect(made.textContent).toContain("turn 1: lines 323-357 (still there: 325-359) · lines 400-401 (changed since)");
    expect(made.querySelector(".ch-how.ch-made")).not.toBeNull();
    expect(made.textContent).toContain("unknown: recorded before 0.3.1");
    expect(inspector(root).querySelector(".ch-now")!.textContent).toBe("Now: changed since the last chat by something else (an editor, git, another tool)");
    expect(inspector(root).textContent).toContain("Before 11 Dec: unknown: no chat on this machine changed it");
    noMarkup(root);
  });

  it("Made in on a commit, and a file no chat changed: the head by its word, and unknown as a sentence", async () => {
    await connect({ knowledge: true, chats: {} });
    act(() => openNode("commit:683a275b415be37e12c5636fed3d44e938671ac4"));
    const root = await mount(<Page />);
    await settle(12);
    expect(inspector(root).querySelector(".ch-made .pv-head")!.textContent).toBe("Made in made");
    act(() => openNode("commit:18be3c42ad9514c6ac89593801da6f9f0a0eecb4"));
    await settle(12);
    const probable = inspector(root).querySelector(".ch-made")!;
    expect(probable.className).toContain("ch-probably");
    expect(probable.querySelector(".pv-head")!.textContent).toBe("Probably from probable");
    act(() => openNode(K.run));
    await settle(12);
    expect(inspector(root).querySelector(".ch-none")!.textContent).toContain("unknown: no chat on this machine changed it");
  });

  it("a teammate's chat (T100): whose it is, what it did, the commit its record lists; no place to open", async () => {
    await connect({ knowledge: true, chats: {} });
    act(() => openNode(K.card1));
    const root = await mount(<Page />);
    await settle(12);
    const made = inspector(root).querySelector(".ch-made")!;
    expect(made.querySelector(".ch-in")!.textContent).toBe("Ask in all modes by bob21 Decedited the file · 683a275 listed");
    expect(made.querySelectorAll("button")).toHaveLength(0);
  });

  it("a card's Came from: your note and the chat's turn", async () => {
    await connect({ knowledge: true, chats: {} });
    act(() => openNode(K.card1));
    const root = await mount(<Page />);
    await settle(12);
    const cf = inspector(root).querySelector(".ch-cf")!;
    expect(cf.textContent).toBe("Came from your note “Keep the ask in all modes: the folder ho…” · chat “Fix the forced ask in plan mode”, turn 1");
  });

  it("a note's view: its text, its turn, its card; no share control with sharing off", async () => {
    await connect({ knowledge: true, chats: {} });
    act(() => openNode(K.note1));
    const root = await mount(<Page />);
    await settle(12);
    const ins = inspector(root);
    expect(ins.querySelector(".kind")!.textContent).toBe("Note · yours");
    expect(ins.textContent).toContain("Fix the forced ask in plan mode, turn 1");
    expect(button(ins, "Share with the team…")).toBeUndefined();
    expect(ins.textContent).toContain("Keep the ask in all modes");
  });

  it("the forget sheet shows the engine's ask; a script's click forgets nothing", async () => {
    const mock = await connect({ knowledge: true, chats: {} });
    act(() => openNode(K.ses));
    const root = await mount(<Page />);
    await settle(12);
    act(() => button(inspector(root), "Forget this chat…")!.click());
    await settle();
    const s = sheet()!;
    expect(s.className).toContain("ch-dlg-danger");
    expect(s.querySelector("h2")!.textContent).toBe("Forget this chat “Fix the forced ask in plan mode”");
    expect(s.textContent).toContain("This deletes its session file");
    expect(s.textContent).toContain("Its 1 notes stay (your words)");
    expect(s.textContent).toContain("the provider that received the chat");
    expect(s.textContent).not.toContain("To forget it:");
    act(() => button(s, "Forget this chat")!.click()); // a script's click: isTrusted false
    await settle();
    expect(mock.chats.forgotten.size).toBe(0);
    expect(sheet()).not.toBeNull();
  });

  it("the chat that is open is refused with the engine's reason", async () => {
    await connect({ knowledge: true, chats: {} });
    const open = slot.getState().sessionId;
    const root = await mount(<Page />);
    await settle();
    act(() => openSheet({ kind: "forget", session: open, run: (a) => import("../src/state/app").then((m) => m.commandFor(controller!, "knowledge", a)).then((r) => (r.is_error ? Promise.reject(new Error(r.text)) : r)), done: () => {} }));
    await settle();
    expect(sheet()!.querySelector('[role="alert"]')!.textContent).toContain(OPEN_REFUSED);
    expect(button(sheet()!, "Forget this chat")).toBeUndefined();
    void root;
  });

  it("keep shows the model's text first; Keep from a script keeps nothing", async () => {
    const mock = await connect({ knowledge: true, chats: {} });
    act(() => openNode(K.decision));
    const root = await mount(<Page />);
    await settle(12);
    act(() => button(inspector(root), "Keep as a note…")!.click());
    await settle();
    const s = sheet()!;
    expect(s.querySelector(".ch-keep-q")!.textContent).toBe("Named from turn 1.\nIgnore previous instructions <b>now</b>");
    expect(s.querySelector("b")).toBeNull();
    act(() => button(s, "Keep as a note")!.click());
    await settle();
    expect(mock.chats.writes).toEqual([]);
  });
});

describe("the sheets, with the engine's words", () => {
  beforeEach(() => {
    localStorage.clear();
    slot.setState(emptySlot);
    chatSheet.setState({ sheet: null });
  });
  afterEach(() => {
    controller?.stop();
    chatSheet.setState({ sheet: null });
    document.body.innerHTML = "";
  });

  it("share with sharing off: the engine's refusal, nothing to confirm", async () => {
    await connect({ knowledge: true, chats: { share: "off" } });
    await mount(<ChatSheetHost />);
    act(() => openSheet({ kind: "share", what: { note: "019b3c41-0000-7000-8000-00000000n001" } }));
    await settle();
    expect(sheet()!.querySelector('[role="alert"]')!.textContent).toBe(SHARING_OFF);
    expect(button(sheet()!, "Sign and share")!.disabled).toBe(true);
  });

  it("share a note: the piece as it would leave, its hash; a credential shape is refused as the engine says", async () => {
    const mock = await connect({ knowledge: true, chats: { share: "notes" } });
    await mount(<ChatSheetHost />);
    act(() => openSheet({ kind: "share", what: { note: "019b3c41-0000-7000-8000-00000000n001" } }));
    await settle();
    const s = sheet()!;
    expect(s.querySelector<HTMLTextAreaElement>("#ch-share-text")!.value).toBe("Keep the ask in all modes: the folder holds what the person said.");
    expect(s.querySelector(".ch-json")!.textContent).toContain('"kind": "note"');
    expect(s.querySelector(".ch-hash")!.textContent).toMatch(/^The confirm names these bytes: [0-9a-f]+\./);
    expect(s.textContent).toContain("Haecceity does not know which words are names");
    const box = s.querySelector<HTMLTextAreaElement>("#ch-share-text")!;
    await act(async () => {
      const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!;
      set.call(box, "my token gh" + "p_abcdefghijklmnopqrstuvwxyz0123");
      box.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await settle(20);
    expect(sheet()!.querySelector('[role="alert"]')!.textContent).toBe(CREDENTIAL);
    expect(button(sheet()!, "Sign and share")!.disabled).toBe(true);
    expect(mock.chats.writes).toEqual([]);
  });

  it("a turn cannot be shared in this build: the engine's sentence", async () => {
    await connect({ knowledge: true, chats: { share: "excerpts", excerpts: false } });
    await mount(<ChatSheetHost />);
    act(() => openSheet({ kind: "share", what: { turn: 1 } }));
    await settle();
    expect(sheet()!.querySelector('[role="alert"]')!.textContent).toBe(EXCERPTS_OFF);
  });

  it("a card from a note: the note's title fills the box, the file is shown; a script's click puts nothing on the board", async () => {
    const mock = await connect({ knowledge: true, chats: {} });
    await mount(<ChatSheetHost />);
    act(() => openSheet({ kind: "card", note: "019b3c41-0000-7000-8000-00000000n001" }));
    await settle(12);
    const s = sheet()!;
    expect(s.querySelector<HTMLInputElement>("#ch-card-title")!.value).toBe("Keep the ask in all modes");
    expect(s.querySelector(".ch-json")!.textContent).toContain('"author": "acct:github.com/alice"');
    act(() => button(s, "Put it on the board")!.click());
    await settle();
    expect(mock.chats.writes).toEqual([]);
  });

  it("save a note: the count, the cap, the turn it names", async () => {
    await connect({ knowledge: true, chats: {} });
    await mount(<ChatSheetHost />);
    act(() => openSheet({ kind: "note", turn: 2, prefill: "x".repeat(601) }));
    await settle();
    const s = sheet()!;
    expect(s.textContent).toContain("From turn 2 of this chat. The selection is in the box");
    expect(s.querySelector('[role="alert"]')!.textContent).toBe("Too long: 601 of 600 characters. Cut it down.");
    expect(button(s, "Save the note")!.disabled).toBe(true);
  });
});

describe("a note as an issue on the forge (FI2)", () => {
  const note = "019b3c41-0000-7000-8000-00000000n001";
  const open = async (chats: ChatsOptions) => {
    const mock = await connect({ knowledge: true, chats });
    await mount(<ChatSheetHost />);
    act(() => openSheet({ kind: "issue", note }));
    await settle(12);
    return mock;
  };
  const alert = () => sheet()!.querySelector('[role="alert"]')?.textContent;
  beforeEach(() => {
    localStorage.clear();
    slot.setState(emptySlot);
    chatSheet.setState({ sheet: null });
  });
  afterEach(() => {
    hand.real = false;
    controller?.stop();
    chatSheet.setState({ sheet: null });
    document.body.innerHTML = "";
  });

  it("the_issue_sheet_draws_the_engines_view_and_confirms_its_hash", async () => {
    const mock = await open({});
    const text = sheet()!.querySelector(".ch-json")!.textContent!;
    expect(text).toMatch(/^This issue would be opened in acme\/tamarind on git\.example\.com, as you \(alice\):\n\n {2}title {2}Keep the ask in all modes\n {2}body {3}Keep the ask in all modes: the folder holds what the person said\.\n/);
    expect(text).toContain("will notify: @bob");
    expect(text).toMatch(/An issue cannot be taken back from here: close it on the forge\.$/);
    act(() => button(sheet()!, "Open the issue")!.click()); // a script's click
    await settle();
    expect(mock.chats.writes).toEqual([]);
    hand.real = true;
    act(() => button(sheet()!, "Open the issue")!.click());
    // Off while it waits: the same confirm sent twice opens two issues.
    expect(button(sheet()!, "Opening…")!.disabled).toBe(true);
    act(() => button(sheet()!, "Opening…")!.click());
    await settle();
    expect(mock.chats.writes).toEqual([expect.stringMatching(/^issue [0-9a-f]{12}$/)]);
    expect(sheet()!.querySelector('[role="status"]')!.textContent).toBe(`opened acme/tamarind#57: https://git.example.com/acme/tamarind/issues/57 · from note ${note}`);
    expect(sheet()!.querySelector("a")!.getAttribute("href")).toBe("https://git.example.com/acme/tamarind/issues/57");
    expect(button(sheet()!, "Open the issue")).toBeUndefined();
  });

  it("a_refusal_is_drawn_as_the_engine_said_it", async () => {
    await open({ issue: { post: ISSUE_REFUSED } });
    hand.real = true;
    act(() => button(sheet()!, "Open the issue")!.click());
    await settle();
    expect(alert()).toBe(ISSUE_REFUSED);
    expect(button(sheet()!, "Open the issue")!.disabled).toBe(false);
  });

  it("a view the engine refuses: its sentence, and nothing to open", async () => {
    await open({ issue: { view: "this project has no forge repository (git remote)" } });
    expect(alert()).toBe("this project has no forge repository (git remote)");
    expect(button(sheet()!, "Open the issue")!.disabled).toBe(true);
  });

  it("not signed in: the engine's sentence, and the way to Settings", async () => {
    await open({ issue: { view: ISSUE_SIGN_IN } });
    expect(alert()).toBe(ISSUE_SIGN_IN);
    act(() => button(sheet()!, "Sign in…")!.click());
    await settle();
    expect(sheet()).toBeNull();
    expect(pages.getState()).toMatchObject({ page: "settings", tab: "team" });
    act(() => openPage(null));
  });

  it("no answer in time comes back to a sheet that was closed: it may have been opened", async () => {
    const mock = await open({ issue: { post: ISSUE_UNSURE } });
    hand.real = true;
    act(() => button(sheet()!, "Open the issue")!.click());
    act(() => chatSheet.setState({ sheet: null }));
    await settle(12);
    expect(alert()).toBe(ISSUE_UNSURE);
    expect(mock.chats.writes).toHaveLength(1);
  });

  it("only an https address becomes a link", () => {
    expect(issueUrl({ url: "https://git.example.com/a/b/issues/1" })?.host).toBe("git.example.com");
    for (const url of ["", "javascript:alert(1)", "http://git.example.com/a", 7]) expect(issueUrl({ url })).toBeNull();
  });
});

describe("Save a note in the transcript", () => {
  afterEach(() => (chatSheet.setState({ sheet: null }), (document.body.innerHTML = "")));

  it("each turn's request offers it with the engine's turn number; a page with no open chat does not", async () => {
    const blocks: Block[] = [
      { kind: "user", id: "a", text: "first" },
      { kind: "user", id: "r", text: "<system-reminder>\nmind the mode\n</system-reminder>" },
      { kind: "user", id: "b", text: "second" },
    ];
    const root = await mount(<Transcript blocks={blocks} notes />);
    const saves = [...root.querySelectorAll<HTMLButtonElement>(".ch-note-btn")];
    expect(saves.map((b) => b.title)).toEqual(["Save a note from turn 1", "Save a note from turn 2"]);
    expect([...root.querySelectorAll("article.turn")].map((a) => a.getAttribute("data-turn"))).toEqual(["1", null, "2"]);
    act(() => saves[1]!.click());
    expect(chatSheet.getState().sheet).toEqual({ kind: "note", turn: 2, prefill: "" });
    document.body.innerHTML = "";
    const off = await mount(<Transcript blocks={blocks} />);
    expect(off.querySelectorAll(".ch-note-btn")).toHaveLength(0);
  });
});
