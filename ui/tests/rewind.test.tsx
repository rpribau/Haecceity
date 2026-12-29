// RW6 (docs/design/REWIND.md §7, §12.1): going back in a chat on the page, over the mock wire's pretend engine.
import { act } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { CHAT, FORCE, FULL, REFUSED, REWIND_COMMANDS, rewindHost, SIMPLE, type RewindFixture } from "../e2e/rewind-fixtures";
import type { MockWireOptions } from "../e2e/mock-wire";
import type { Message, RewindPlan, RewindTurn } from "../src/gen";
import { classify } from "../src/commands";
import { chatSheet } from "../src/dialogs/ChatSheets";
import { turnNumbers } from "../src/pages/knowledge/chats";
import { app } from "../src/state/app";
import { attach, setChips } from "../src/state/attach";
import { bandWords, clean, saidOf, SAY, wentWords } from "../src/state/rewind";
import { emptySlot, fromHistory, reduce, type SlotState } from "../src/state/slot";
import { slot } from "../src/state/store";
import { rewinding, turnOf } from "../src/views/rewind";
import { openPage, type Opened } from "./composer-helpers";

// jsdom's clicks are a script's: a test says when a person's hand is there.
const hand = vi.hoisted(() => ({ real: true }));
vi.mock("../src/dialogs/gesture", async (load) => ({ ...(await load<typeof import("../src/dialogs/gesture")>()), trustedOk: (e: { isTrusted: boolean }) => hand.real || e.isTrusted }));

let p: Opened;
let fixture: RewindFixture;
async function open(rewind: RewindFixture | null = {}, more: MockWireOptions = {}) {
  hand.real = true;
  fixture = rewind ?? {};
  chatSheet.setState({ sheet: null });
  rewinding.setState({ edit: null, leaving: null, put: null, extra: null });
  p = await openPage({ pace: 1, snapshot: { history: CHAT, title: "The history panel" }, ...(rewind && { rewind }), ...more });
}
afterEach(async () => {
  await p?.close();
  document.querySelectorAll(".ch-sheet").forEach((n) => n.remove());
});

const all = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)];
const button = (words: string, at = 0, within = "body") => all(`${within} button`).filter((b) => b.textContent === words).at(at);
async function press(words: string, at = 0, within = "body") {
  const b = button(words, at, within);
  expect(b, words).toBeTruthy();
  await act(async () => b!.click());
  await p.wait(60);
}
const sheet = () => document.querySelector<HTMLElement>(".rw-dlg");
const said = () => app.getState().toasts.map((t) => t.text);
const commands = () => p.ops().flatMap((o) => (o.type === "command" ? [`${o.name} ${o.args}`.trim()] : o.type === "user_input" ? [`> ${o.text}`] : []));
const sent = () => commands().filter((c) => c.startsWith(">"));
const went = () => commands().filter((c) => c.includes("--is"));
const slotId = () => slot.getState().slot;
const users = () => slot.getState().blocks.flatMap((b) => (b.kind === "user" ? [b.text] : []));

it("the_actions_show_only_when_the_host_has_rewind", async () => {
  await open(null);
  expect(all(".rw-word")).toHaveLength(0);
  expect(all(".request-wrap .msg-actions")).toHaveLength(3);
  await p.close();
  await open();
  expect(all(".request-wrap .rw-word").map((b) => b.textContent)).toEqual(["Edit", "Go back", "Edit", "Go back", "Edit", "Go back"]);
  expect(all(".rw-foot").map((f) => f.textContent)).toEqual(["Branch from here", "Branch from here", "Try againBranch from here"]);
  await p.close();
  // A command of the person's own under the name is not the engine's.
  await open(null, { commands: [{ ...REWIND_COMMANDS[0]!, source: "custom" }] });
  expect(all(".rw-word")).toHaveLength(0);
});

it("edit_puts_the_typed_text_in_the_editor_and_sends_nothing", async () => {
  const history: Message[] = [...CHAT.slice(0, 4), { role: "user", content: "the expanded words of a command", typed: "/review ui/src" }, CHAT[5]!];
  await open({ plan: () => SIMPLE }, { snapshot: { history } });
  await p.type("half a thought");
  await press("Edit", 2);
  expect(p.editor().value).toBe("/review ui/src");
  expect(all(".rw-band p")[0]!.textContent).toBe("Editing an earlier message. When you send, this message and its answer leave the chat, and 4 files go back. There is no Redo after that.");
  expect(all(".rw-cut")).toHaveLength(1);
  expect([sent(), went()]).toEqual([[], []]);
  expect(users()).toHaveLength(3);
  // Esc gives back what was there.
  await p.key({ key: "Escape" });
  expect(p.editor().value).toBe("half a thought");
  expect(all(".rw-band, .rw-cut")).toHaveLength(0);
  expect([sent(), went()]).toEqual([[], []]);
});

it("send_goes_back_then_sends_only_after_went_back", async () => {
  await open({ plan: () => SIMPLE });
  await press("Edit", 1);
  await p.type("Move the width into panel.css");
  await p.key({ key: "Enter" });
  await p.wait(80);
  const after = commands().slice(-2);
  expect(after[0]).toMatch(/^rewind 2 --is [0-9a-f]{8}$/);
  expect(after[1]).toBe("> Move the width into panel.css");
  expect(users()).toEqual([CHAT[0]!.content, "Move the width into panel.css"]);
  expect(p.editor().value).toBe("");
  expect(all(".rw-band, .rw-line")).toHaveLength(0);
});

it("a_refused_going_back_keeps_the_text_and_sends_nothing", async () => {
  await open({ refuse: (line) => (line.includes("--is") ? REFUSED.twenty : null) });
  await press("Edit", 2);
  await p.type("Add two tests");
  await p.key({ key: "Enter" });
  await p.wait(60);
  expect(went()).toHaveLength(1);
  expect(sent()).toEqual([]);
  expect(p.editor().value).toBe("Add two tests");
  expect(p.notes().join()).toContain(SAY.twenty);
  expect(all(".rw-band")).toHaveLength(1);
  expect(users()).toHaveLength(3);
});

it("send_opens_the_sheet_when_something_cannot_be_put_back", async () => {
  await open({ plan: () => FULL });
  await press("Edit", 2);
  await p.type("Add two tests");
  await p.key({ key: "Enter" });
  await p.wait(60);
  expect(sheet()!.textContent).toContain("Not put back (16)");
  expect(sheet()!.querySelector("[role=radiogroup]")).toBeNull();
  expect([sent(), went()]).toEqual([[], []]);
  await press(SAY.goSend);
  await p.wait(80);
  expect(sheet()).toBeNull();
  expect(went()).toHaveLength(1);
  expect(sent()).toEqual(["> Add two tests"]);
});

it("the_sheet_draws_paths_as_text", async () => {
  const evil = "ui/<img src=x onerror=alert(1)>/\u202egpj.exe";
  const plan: Partial<RewindPlan> = {
    back: [{ path: evil, how: "restore", bytes: 1 }], left: [{ path: evil, why: "rule" }], commands: ["echo <b>x</b>\u001b[2J"], commands_count: 1,
    outside: [{ server: "<i>srv</i>", tool: "<u>t</u>", calls: 2 }],
  };
  await open({ plan: () => plan }, { snapshot: { history: [{ role: "user", content: "<script>x</script> \u202eabc" }, CHAT[1]!] } });
  await press("Go back");
  const el = sheet()!;
  expect(el.querySelector("img, script, b, i, u")).toBeNull();
  expect(el.textContent).toContain("<img src=x onerror=alert(1)>");
  expect(el.textContent).toContain("<i>srv</i>");
  expect(el.outerHTML).not.toMatch(/[\u202e\u001b]/);
  expect(el.textContent).toContain("your own rules hold the agent back from this file");
});

it("put_these_back_too_sends_the_plans_hash", async () => {
  await open({ plan: () => FULL });
  await press("Go back", 2);
  expect(button(SAY.showAll(14), 0, ".rw-dlg")).toBeTruthy();
  await act(async () => sheet()!.querySelector<HTMLInputElement>("input[type=checkbox]")!.click());
  expect(sheet()!.textContent).toContain("Put back (6)");
  await press("Go back", 0, ".rw-dlg");
  expect(went()).toEqual([expect.stringMatching(new RegExp(`^rewind 3 --is [0-9a-f]{8} --force ${FORCE}$`))]);
  expect(p.editor().value).toBe(CHAT[4]!.content);
});

it("a file the person's rules hold back is named and has no way to be forced", async () => {
  await open({ plan: () => ({ left: [{ path: "secrets/plan.txt", why: "rule" }] }) });
  await press("Go back", 2);
  expect(sheet()!.textContent).toContain("Not put back (1)");
  expect(sheet()!.textContent).toContain("your own rules hold the agent back from this file");
  expect(sheet()!.querySelector("input[type=checkbox]")).toBeNull();
  await press("Go back", 0, ".rw-dlg");
  expect(went()[0]).not.toContain("--force");
});

it("the_button_needs_a_real_gesture", async () => {
  await open({ plan: () => SIMPLE });
  await press("Go back", 2);
  hand.real = false;
  await press("Go back", 0, ".rw-dlg");
  expect(went()).toEqual([]);
  expect(sheet()).toBeTruthy();
  hand.real = true;
  await press("Go back", 0, ".rw-dlg");
  expect(went()).toHaveLength(1);
  hand.real = false;
  await press(SAY.redo);
  expect(commands()).not.toContain("redo");
});

it("try_again_shows_only_on_the_last_answer", async () => {
  await open();
  const agains = all(".rw-word").filter((b) => b.textContent === "Try again");
  expect(agains).toHaveLength(1);
  expect(agains[0]!.closest("article")!.textContent).toContain(CHAT[4]!.content);
  await press("Try again");
  await p.wait(80);
  expect(commands()).toContain("retry");
  expect(users()).toEqual([CHAT[0]!.content, CHAT[2]!.content, CHAT[4]!.content]);
  expect(all(".rw-replaced")[0]!.textContent).toBe("Asked again. The first answer was replaced.");
  expect(all("article.turn").at(-1)!.textContent).toContain("echo: Add a test at 390 px");
});

it("try again asks first when the answer ran something", async () => {
  await open({ asks: true, plan: () => FULL });
  await press("Try again");
  expect(sheet()!.textContent).toContain("npm run build");
  expect(users()).toHaveLength(3);
  await press("Try again", 0, ".rw-dlg");
  await p.wait(60);
  expect(commands()).toContain("retry --yes");
  expect(all(".rw-replaced")).toHaveLength(1);
});

it("an_echoed_command_is_not_a_turn", async () => {
  await open();
  await p.type("/status");
  await p.key({ key: "Escape" });
  await p.key({ key: "Enter" });
  expect(users().at(-1)).toBe("/status");
  expect(turnNumbers(slot.getState().blocks).size).toBe(3);
  expect(all(".request-wrap .rw-words")).toHaveLength(3);
  await press("Go back", 2);
  expect(sheet()!.textContent).toContain(`Go back to before “${CHAT[4]!.content}”`);
});

it("a_tab_that_did_nothing_sees_the_chat_shorten", async () => {
  await open();
  await p.type("my own words");
  await act(async () =>
    p.mock.emit(slotId(), { type: "session_loaded", session_id: slot.getState().sessionId, title: null, messages: CHAT.slice(0, 2), went_back: { turn: 2, what: "all", turns: 2, back: 4, redo: true, editor: { text: "theirs", attachments: [] } } }),
  );
  await p.wait();
  expect(users()).toEqual([CHAT[0]!.content]);
  expect(all(".rw-line")[0]!.textContent).toContain("2 messages and their answers are out of the chat. 4 files put back.");
  expect(p.editor().value).toBe("my own words");
  expect(button(SAY.useText)).toBeUndefined();
});

it("redo_shows_until_a_message_is_sent", async () => {
  await open({ plan: () => SIMPLE });
  await press("Go back", 2);
  await press("Go back", 0, ".rw-dlg");
  expect(p.editor().value).toBe(CHAT[4]!.content);
  await press("Redo");
  expect(users()).toHaveLength(3);
  expect(p.editor().value).toBe("");
  expect(all(".rw-line")[0]!.textContent).toBe("Brought back 1 message and its answer and 4 files.");
  await press("Go back", 2);
  await press("Go back", 0, ".rw-dlg");
  expect(button("Redo")).toBeTruthy();
  await p.type("Something else");
  await p.key({ key: "Enter" });
  await p.wait(60);
  expect(button("Redo")).toBeUndefined();
  expect(all(".rw-line")).toHaveLength(0);
});

it("a message begun elsewhere stays in the editor, and the line offers the other", async () => {
  await open();
  await p.type("half a thought");
  await press("Go back", 2);
  await press("Go back", 0, ".rw-dlg");
  expect(p.editor().value).toBe("half a thought");
  await press(SAY.useText);
  expect(p.editor().value).toBe(CHAT[4]!.content);
});

it("a_wrong_count_sends_nothing_and_reads_the_chat_again", async () => {
  await open();
  // This window never heard of the last message: what it shows as the newest is not the engine's.
  const s = p.mock.slots.get(slotId())!;
  s.history = [...CHAT, { role: "user", content: "From the other window" }, { role: "assistant", content: "Done." }];
  await act(async () => slot.setState((now) => ({ ...now, blocks: now.blocks.map((b) => (b.kind === "user" ? { ...b, message: undefined } : b)) })));
  await p.wait();
  const before = p.asked().filter((m) => m.method === "session/attach").length;
  await press("Go back", 2);
  expect(sheet()).toBeNull();
  expect(went()).toEqual([]);
  expect(commands()).toEqual(["rewind"]);
  expect(said()).toContain(SAY.oldList);
  expect(p.asked().filter((m) => m.method === "session/attach")).toHaveLength(before + 1);
  expect(users().at(-1)).toBe("From the other window");
});

it("a_stored_reminder_draws_no_row", async () => {
  const reminder: Message = { role: "user", content: "<system-reminder>\nThe person went back in this chat.\n</system-reminder>" };
  await open({}, { snapshot: { history: [...CHAT.slice(0, 2), reminder, ...CHAT.slice(2)] } });
  expect(users()).toEqual([CHAT[0]!.content, CHAT[2]!.content, CHAT[4]!.content]);
  expect(p.box.textContent).not.toContain("system-reminder");
  await press("Go back", 1);
  expect(sheet()!.textContent).toContain("history.css, and make it follow");
});

it("the_page_waits_for_its_own_reply_not_another_tabs", async () => {
  await open({ plan: () => SIMPLE });
  await press("Edit", 2);
  await p.type("Add two tests");
  // The other tab goes back to before the first message while this one's own command is on its way.
  const host = rewindHost({});
  const s = p.mock.slots.get(slotId())!;
  fixture.refuse = (line) => {
    if (!line.startsWith("rewind 3 --is")) return null;
    const theirs = host({ sessionId: s.sessionId, title: null, history: CHAT, busy: false }, "rewind", "1")!.data as RewindPlan;
    const other = host({ sessionId: s.sessionId, title: null, history: CHAT, busy: false }, "rewind", `1 --is ${theirs.turn.is}`)!;
    p.mock.emit(slotId(), { type: "session_loaded", session_id: s.sessionId, title: null, messages: [], went_back: other.load!.went_back });
    p.mock.emit(slotId(), { type: "command_reply", name: "rewind", format: "plain", text: "", is_error: false, data: other.data as never });
    return REFUSED.list;
  };
  await p.key({ key: "Enter" });
  await p.wait(80);
  expect(went()).toHaveLength(1);
  expect(sent()).toEqual([]);
  expect(p.editor().value).toBe("Add two tests");
});

describe("what stops it", () => {
  it("while a turn runs the words say why and do nothing", async () => {
    await open({}, { attach: { hold: true } });
    await p.type("Go on");
    await p.key({ key: "Enter" });
    const word = all(".rw-word")[0]!;
    expect(word.getAttribute("aria-disabled")).toBe("true");
    expect(word.title).toBe(SAY.runs);
    await press("Edit");
    expect(said()).toContain(SAY.runs);
    expect(all(".rw-band")).toHaveLength(0);
    expect(all("article.turn").at(-1)!.querySelector(".rw-foot")).toBeNull();
    await p.type("/undo ");
    await p.key({ key: "Enter" });
    expect(p.editor().value).toBe("/undo ");
    expect(commands()).toEqual(["> Go on"]);
  });

  it("a going-back that stopped holds the messages until the person chooses", async () => {
    await open({ half: 2 });
    await act(async () => p.mock.emit(slotId(), { type: "error", message: REFUSED.half }));
    await p.wait();
    expect(all(".rw-hold")[0]!.textContent).toContain("3 of 5 files were put back");
    await p.type("Go on");
    expect(document.querySelector<HTMLButtonElement>("button.send")!.disabled).toBe(true);
    await p.key({ key: "Enter" });
    expect(sent()).toEqual([]);
    expect(said()).toEqual([]);
    await press(SAY.halfGo);
    expect(commands()).toEqual(["rewind 2"]);
    expect(users()).toHaveLength(1);
    expect(all(".rw-hold")).toHaveLength(0);
  });

  it("a choice another window made first leaves nothing waiting here", async () => {
    await open();
    await act(async () => p.mock.emit(slotId(), { type: "error", message: REFUSED.half }));
    await p.wait();
    await press(SAY.halfGo);
    expect(all(".rw-hold")).toHaveLength(0);
    await press("Go back", 2);
    expect(sheet()).toBeTruthy();
  });

  it("a window with an older copy opens the chat again", async () => {
    await open();
    await act(async () => p.mock.emit(slotId(), { type: "turn_finished", reason: { type: "failed", message: REFUSED.elsewhere } }));
    await p.wait();
    await press(SAY.otherGo);
    expect(p.ops()).toEqual([{ type: "load_session", id: slot.getState().sessionId }]);
  });

  it("a list or a plan that got old is made again in the sheet, and the person decides again", async () => {
    await open({ plan: () => FULL });
    await press("Go back", 2);
    fixture.refuse = (line) => (line.includes("--is") ? REFUSED.plan : null);
    await press("Go back", 0, ".rw-dlg");
    expect(sheet()!.querySelector("[role=alert]")!.textContent).toBe(SAY.newFiles);
    fixture.refuse = undefined;
    await press("Go back", 0, ".rw-dlg");
    expect(sheet()).toBeNull();
  });
});

it("typed commands open the list, say their refusal in the chat, and bare words go back", async () => {
  await open({ plan: () => SIMPLE });
  const type = async (line: string) => {
    await p.type(line);
    await p.key({ key: "Escape" });
    await p.key({ key: "Enter" });
    await p.wait(60);
  };
  await type("/rewind");
  expect(all(".rw-pick-t").map((n) => n.textContent)).toEqual([CHAT[4]!.content, CHAT[2]!.content, CHAT[0]!.content]);
  await act(async () => all(".rw-pick")[1]!.click());
  await p.wait(60);
  expect(sheet()!.textContent).toContain("Move the width");
  await press("Cancel");
  await type("/redo");
  expect(all(".rw-line")[0]!.textContent).toBe(`/redo ${SAY.noRedo}`);
  await type("/undo");
  expect(users()).toHaveLength(2);
  expect(p.editor().value).toBe(CHAT[4]!.content);
});

it("branch from here opens a copy whose first line says where it came from", async () => {
  await open();
  await press("Branch from here", 1);
  expect(commands()).toEqual(["rewind", "branch --at 2"]);
  expect(users()).toHaveLength(2);
  expect(all(".rw-line")[0]!.textContent).toContain("Copied from “The history panel”, up to here.");
  expect(button(SAY.openThat)).toBeTruthy();
});

it("a message's attachments come back, and one that is nowhere asks to be attached again", async () => {
  const history: Message[] = [
    { role: "user", content: "Like these", attachments: [
      { kind: "file", name: "a.ts", path: "ui/a.ts" },
      { kind: "url", name: "example.test", url: "https://example.test/x" },
      { kind: "file", name: "from-my-desk.txt" },
      { kind: "file", name: "never.txt", refused: "too large" },
    ] },
    CHAT[1]!,
  ];
  await open({}, { snapshot: { history } });
  await act(async () => setChips(slot.getState().sessionId, () => []));
  await press("Edit");
  expect(Object.values(attach.getState().chips).flat().map((c) => [c.name, c.state])).toEqual([["ui/a.ts", "ready"], ["example.test", "ready"], ["from-my-desk.txt", "gone"]]);
  expect(document.querySelector<HTMLButtonElement>("button.send")!.disabled).toBe(true);
});

describe("the pure parts", () => {
  const user = (id: string, text: string, message?: number) => ({ kind: "user" as const, id, text, message });
  const row = (n: number, prompt: string, message = n * 2 - 2): RewindTurn => ({ n, message, is: `${n}`, prompt, edits: 0, commands: 0, outside: 0, kept: true });

  it("a row is found by its place, else only when every newer row says the same", () => {
    const list = [row(3, "c"), row(2, "b"), row(1, "a")];
    expect(turnOf(list, [user("x", "a", 0), user("y", "b", 2), user("z", "c", 4)], "y")?.n).toBe(2);
    expect(turnOf(list, [user("x", "a"), user("y", "  b  \nmore"), user("z", "c")], "y")?.n).toBe(2);
    expect(turnOf(list, [user("y", "b"), user("z", "other")], "y")).toBeNull();
    expect(turnOf(list, [user("y", "b", 9)], "y")).toBeNull();
    expect(turnOf([{ ...row(3, "a key: ***"), hidden: true }, list[1]!], [user("y", "b"), user("z", "a key: nvapi")], "y")?.n).toBe(2);
    const long = "x".repeat(130);
    expect(turnOf([row(1, `${"x".repeat(120)}…`)], [user("x", long)], "x")?.n).toBe(1);
  });

  it("the engine's sentences are known only at a line's start", () => {
    expect(saidOf(`the server said: ${REFUSED.half}`)).toBeNull();
    expect(saidOf(REFUSED.half)).toEqual({ hold: { kind: "half", turn: 2, done: 3, files: 5 } });
    expect(saidOf(REFUSED.elsewhere)).toEqual({ hold: { kind: "other" } });
  });

  it("the words count as a person does, and a plan with a command is not clean", async () => {
    expect(wentWords({ turn: 3, what: "files", turns: 1, back: 1, redo: true })).toBe("1 file is as it was before that message. The chat keeps every message.");
    await open({ plan: () => SIMPLE });
    await press("Edit", 0);
    const { plan } = rewinding.getState().edit!;
    expect(bandWords(plan, true)).toContain("this message and the 2 after it leave the chat");
    expect([clean(plan), clean({ ...plan, commands_count: 1 }), clean({ ...plan, running: true })]).toEqual([true, false, false]);
  });

  it("only the engine's commands are the page's, and a loaded chat forgets the hold", () => {
    expect(classify("/undo", REWIND_COMMANDS)).toEqual({ kind: "web", name: "undo", args: "" });
    expect(classify("/undo", []).kind).not.toBe("web");
    const held: SlotState = { ...emptySlot, hold: { kind: "other" }, blocks: fromHistory(CHAT).blocks };
    expect(reduce(held, { seq: 1, event: { type: "session_loaded", session_id: "s", title: null, messages: CHAT } }).hold).toBeNull();
  });
});
