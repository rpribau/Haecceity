// TM5: the two bridges between the chat and a terminal (TERMINAL-PANE.md §7), on the whole page and the mock wire. The
// emulator's document does not run here: its messages are sent by hand. In a real browser: e2e/terminal.spec.ts,
// real-terminal.spec.ts.
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { ANSWER, fence, HIDDEN, proposed, SERVE, TWO_LINES } from "../e2e/proposed-fixtures";
import { offered } from "../src/terminal/put";
import { pieceOf } from "../src/terminal/send";
import { connected, terminals } from "../src/terminal/state";
import { W } from "../src/terminal/words";
import type { WireClient } from "../src/wire/client";
import { openPage, type Opened } from "./composer-helpers";

let page: Opened;
afterEach(async () => {
  await page?.close();
  await connected(null, {} as WireClient);
});

const button = (name: string, from: ParentNode = page.box) => [...from.querySelectorAll("button")].find((b) => b.textContent === name);
const press = async (b: HTMLElement | undefined, init: MouseEventInit = {}) => {
  await act(async () => void b!.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, ...init })));
  await page.wait(60);
};
const dialog = () => page.box.querySelector('[role="dialog"]');
const toasts = () => [...page.box.querySelectorAll(".toast")].map((t) => t.textContent);

// ── The way to the dock (UX1) ──

describe("the button in the corner", () => {
  const corner = () => page.box.querySelector<HTMLButtonElement>(".tm-corner");
  it("is there only where terminals are offered, and says whether the dock is open", async () => {
    page = await openPage({});
    expect(corner()).toBeNull();
    await page.close();

    page = await openPage({ terminal: { open: [{}] } });
    const b = corner()!;
    expect([b.tagName, b.getAttribute("aria-label"), b.getAttribute("aria-keyshortcuts")]).toEqual(["BUTTON", "Terminal", "Control+`"]);
    // After the composer and before the dock in the order of Tab.
    const follows = (a: Element, z: Element) => !!(a.compareDocumentPosition(z) & Node.DOCUMENT_POSITION_FOLLOWING);
    expect(follows(page.box.querySelector("form.composer")!, b) && follows(b, page.box.querySelector(".tm-dock")!)).toBe(true);
    const state = () => [b.getAttribute("aria-expanded"), b.title, page.box.querySelector<HTMLElement>(".tm-dock")!.hidden];
    // A terminal of before the page came is shown again.
    expect(state()).toEqual(["true", "Hide the terminal (⌃`)", false]);
    await act(async () => b.click());
    await page.wait(60);
    expect(state()).toEqual(["false", "Terminal (⌃`)", true]);
    await act(async () => b.click());
    await page.wait(60);
    expect(state()).toEqual(["true", "Hide the terminal (⌃`)", false]);

    await act(async () => connected(null, {} as WireClient));
    await page.wait(60);
    expect(corner()).toBeNull();
  });
});

// ── Send to chat ──

const select = async (text: string) => {
  await act(async () => {
    const source = page.box.querySelector<HTMLIFrameElement>("iframe:not(.tm-behind)")!.contentWindow;
    window.dispatchEvent(new MessageEvent("message", { data: { type: "selection", text, top: 0, bottom: 15 }, origin: location.origin, source }));
  });
  await page.wait();
};
const uploads = () => page.asked().filter((m) => m.method === "attach/put").map((m) => m.params as { name: string; data: string });
const textOf = (data: string) => new TextDecoder().decode(Uint8Array.from(atob(data), (c) => c.charCodeAt(0)));

describe("Send to chat", () => {
  it("a_piece_is_shown_before_it_is_sent", async () => {
    page = await openPage({ terminal: { open: [{}] } });
    // What a program printed: a hidden mark, a colour's leftover, markup, a blank end.
    await select("running 1 test\n  <b>slow</b>\u202e\u001b[31m failed\n\n");
    await press(button(W.send));
    expect(uploads()).toEqual([]);
    expect(page.chips()).toEqual([]);
    expect(dialog()!.textContent).toContain("The model will read these 2 lines with your next message, and they are kept with the chat.");
    const shown = dialog()!.querySelector("pre")!.textContent!;
    expect(shown).toBe("running 1 test\n  <b>slow</b>\\u{202e}\\u{1b}[31m failed");
    await press(button(W.cancel, dialog()!));
    expect(uploads()).toEqual([]);

    await press(button(W.send));
    await press(button(W.attach, dialog()!));
    // To the letter what was shown.
    expect(uploads().map((u) => [u.name, textOf(u.data)])).toEqual([["terminal-1.txt", shown]]);
  });

  it("send_to_chat_goes_through_attach_put_and_nothing_else", async () => {
    page = await openPage({ terminal: { open: [{ name: "server" }, { name: "Terminal 7" }] } });
    await act(async () => terminals.setState({ front: terminals.getState().tabs[1]!.key }));
    await page.wait();
    await select("the phrase of the terminal");
    const before = page.asked().length;
    await press(button(W.send));
    await press(button(W.attach, dialog()!));
    await page.wait(60);
    expect(page.asked().slice(before).map((m) => m.method)).toEqual(["attach/put"]);
    expect(page.chips()).toEqual(["terminal-7.txt 26 B"]);
    expect(dialog()).toBeNull();
    expect(terminals.getState().selection).toBeNull();
    // It goes with the message as its attachment, never as its text, and is kept in no storage of the browser.
    await page.type("Why?");
    await page.key({ key: "Enter" });
    expect(page.ops().at(-1)).toEqual({ type: "user_input", text: "Why?", attachments: [{ from: "upload", id: "up_1" }] });
    const phrase = /phrase of the terminal|cGhyYXNl/;
    expect(JSON.stringify([{ ...localStorage }, { ...sessionStorage }])).not.toMatch(phrase);
    expect(JSON.stringify(page.asked().filter((m) => m.method !== "attach/put"))).not.toMatch(phrase);
  });

  it("refuses more than the host takes, at once, and one line is one", async () => {
    page = await openPage({ terminal: { open: [{}] } });
    await select("é".repeat(25_601));
    await press(button(W.send));
    expect(dialog()).toBeNull();
    expect(page.box.querySelector(".tm-toobig")!.textContent).toBe(W.tooBig);
    await select("é".repeat(25_600));
    expect(page.box.querySelector(".tm-toobig")).toBeNull();
    await press(button(W.send));
    expect(dialog()!.textContent).toContain(W.sendWhyOne);
  });

  it("is not there with nothing to send, or where the host takes no attachments", async () => {
    page = await openPage({ terminal: { open: [{}] } });
    await select("\n  \n");
    expect(button(W.copy)).toBeDefined();
    expect(button(W.send)).toBeUndefined();
    await page.close();
    page = await openPage({ terminal: { open: [{}] }, attach: undefined });
    await select("text");
    expect(button(W.copy)).toBeDefined();
    expect(button(W.send)).toBeUndefined();
  });

  it("writes out what cannot be seen and keeps the lines", () => {
    expect(pieceOf("a\tb\r\n    c\rd\u200b\n\n")).toBe("a\tb\n    c\nd\\u{200b}");
  });
});

// ── Put in terminal ──

const puts = () => [...page.box.querySelectorAll<HTMLButtonElement>(".tm-put")];
const greyed = () => puts().map((b) => (b.getAttribute("aria-disabled") === "true" ? b.title : null));
const written = () => page.mock.terminals!.written();
const answered = async (answer: string, terminal = true, end = true) => {
  page = await openPage({ ...(terminal ? { terminal: { open: [{}] } } : { terminal: {} }), onPrompt: () => proposed(answer, end) });
  await page.type("How?");
  await page.key({ key: "Enter" });
  await page.wait(60);
};
const row = () => page.mock.terminals!.all.get("t1")!.row;

describe("Put in terminal", () => {
  it("a_command_is_put_without_a_newline", async () => {
    await answered(fence(SERVE));
    const put = puts().at(-1)!;
    expect(put.title).toBe(W.putTip);
    await press(put);
    expect(written()).toBe(SERVE);
    expect(written()).not.toMatch(/[\r\n]/);
    // The second click of a double click is not another.
    await press(put, { detail: 2 });
    expect(written()).toBe(SERVE);
    expect(terminals.getState().open).toBe(true);
    expect(page.mock.terminals!.calls.map((c) => c.method)).not.toContain("terminal/open");
  });

  it("a_command_with_two_lines_or_hidden_characters_is_not_offered", async () => {
    for (const bad of [
      TWO_LINES, HIDDEN, "ls\n", "ls\r", "a\rb", "a\tb", "a\u0000b", "a\u001b[201~b", "a\u0085b", "a\u009bb", "a\u2028b", "a\u2029b", "a\u200bb", "a\u00a0b", "a\u3164b", "a\ufeffb", "a\ud800b", "a    b",
      "x".repeat(401),
      // as the answer's text writes out what was hidden in it
      "cargo\\u{202e}test", "ls\\r",
    ]) expect(offered(bad), JSON.stringify(bad)).toBe(false);
    for (const good of [SERVE, "x".repeat(400), "echo 'é 漢 🦀' | tr -d '\\r' > out"]) expect(offered(good), good).toBe(true);

    await answered(ANSWER);
    // the two commands the agent ran, then the answer's three shell blocks; its file has Copy only
    expect(greyed()).toEqual([null, null, null, W.putNo, W.putNo]);
    for (const b of puts().slice(3)) await press(b);
    expect(written()).toBe("");
    expect(toasts()).toContain(W.putNo);
  });

  it("is on a command that ran, whatever its exit, and never on one that was refused", async () => {
    await answered("Done.");
    const acts = [...page.box.querySelectorAll(".tool-row")].map((r) => r.querySelector(".tm-row-acts")?.textContent ?? null);
    // The second row shows the agent's words for it, so the command itself stands beside the button.
    expect(acts).toEqual([W.put, `${W.put}make check`, null]);
    await press(puts()[1]);
    expect(written()).toBe("make check");
  });

  it("stays in place, greyed with its reason, while a program runs or the terminal ended", async () => {
    await answered(fence(SERVE));
    expect(greyed().at(-1)).toBeNull();
    row().busy = true;
    page.mock.terminals!.output("t1", "listening");
    await page.wait(500);
    expect(greyed().at(-1)).toBe(W.putBusy);
    row().busy = false;
    page.mock.terminals!.output("t1", "$ ");
    await page.wait(500);
    expect(greyed().at(-1)).toBeNull();
    // Started since the page last heard: the host's word at the click counts.
    row().busy = true;
    await press(puts().at(-1));
    expect(written()).toBe("");
    expect(toasts()).toContain(W.putBusy);
    page.mock.terminals!.exit("t1", { reason: "exited", code: 0 });
    await page.wait();
    expect(greyed().at(-1)).toBe(W.putGone);
    await press(puts().at(-1));
    expect(written()).toBe("");
  });

  it("is not there with no terminal open, in an answer still being written, or in a command's reply", async () => {
    await answered(ANSWER, false);
    expect(puts()).toEqual([]);
    await page.close();
    await connected(null, {} as WireClient);
    await answered(`${fence("ls")}\`\`\`sh\nrm -rf /tmp`, true, false);
    expect(page.box.querySelectorAll(".code-block .tm-put")).toHaveLength(0);
    expect(page.box.querySelectorAll(".code-block")).toHaveLength(2);
    await page.close();
    page = await openPage({ terminal: { open: [{}] }, onPrompt: () => [{ type: "command_reply", name: "skills", format: "markdown", text: fence("ls"), is_error: false }] as never });
    await page.type("x");
    await page.key({ key: "Enter" });
    expect(page.box.querySelectorAll(".code-block")).toHaveLength(1);
    expect(puts()).toEqual([]);
  });
});
