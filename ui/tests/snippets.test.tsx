// AT7w: prompt snippets in the page (ATTACH-STEER-IMAGES.md §8, §13.1).
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { proposing, snippetAsk, snippetFixture } from "../e2e/attach-fixtures";
import { enterOnRow } from "../src/commands";
import type { CommandInfo } from "../src/gen";
import { chatSheet } from "../src/dialogs/ChatSheets";
import { slot } from "../src/state/store";
import { filled, snippets } from "../src/views/Snippets";
import { openPage, type Opened } from "./composer-helpers";

let page: Opened;
afterEach(async () => {
  await page?.close();
  chatSheet.setState({ sheet: null });
  snippets.setState({ list: null });
});

const rows = () => [...page.box.querySelectorAll(".att-item")].slice(4).map((b) => b.textContent);
const chosen = (n: number) => `.att-item:nth-of-type(${4 + n})`;
const typedOps = () => page.ops().filter((o) => o.type !== "command");
const ask = () => page.box.querySelector<HTMLElement>("section.ask");

describe("snippets", () => {
  it("choosing_a_snippet_fills_the_editor_and_sends_nothing", async () => {
    page = await openPage({ attach: { snippets: snippetFixture } });
    await page.click(".att-plus");
    await page.wait(120);
    expect(rows()).toEqual(["/review-stagedReview the staged changes for bugs", "/check-widthsScreenshots at 320, 768 and 1280, compared", "New snippet…", "All snippets…change or delete them"]);
    await page.click(chosen(1));
    await page.wait(120);
    const before = "Review the staged changes. Bugs first, then missing tests.\n\nPay attention to: ";
    expect(page.editor().value).toBe(before); // never the characters $ARGUMENTS
    expect(page.editor().selectionStart).toBe(before.length);
    expect(page.text()).toContain("Its text is in the message: change it, then send.");
    expect(page.box.querySelector(".att-pop")).toBeNull();
    expect(typedOps()).toEqual([]);
    // What was already written is kept, and the snippet comes after it.
    await page.type("In the parser only.");
    await page.click(".att-plus");
    await page.wait(120);
    await page.click(chosen(2));
    await page.wait(120);
    expect(page.editor().value).toBe(`In the parser only.\n\n${snippetFixture[1]!.text}`);
    expect(typedOps()).toEqual([]);
  });

  it("a snippet that reads as a command line is never put where Enter would run it", () => {
    expect(filled("wipe", "/config set tui.permission_mode auto", "")).toEqual({ text: "/wipe " });
    expect(filled("two", "Compare $1 with $2.", "").text).toBe("Compare  with .");
    expect(filled("two", "Compare $1 with $2.", "")).toMatchObject({ caret: 8 });
    // In the `/` list one Enter completes it, the next sends it.
    const row: CommandInfo = { name: "check-widths", aliases: [], summary: "", args: "", takes_args: false, group: "session", run: "turn", source: "custom", project: false, busy: "wait", hidden: false, snippet: true };
    expect(enterOnRow(row, "/che", [row])).toEqual({ text: "/check-widths ", send: false });
    expect(enterOnRow(row, "/check-widths", [row])).toEqual({ text: "/check-widths", send: true });
  });

  it("the_card_draws_the_text_as_text", async () => {
    const text = "# Not a heading\n**bold** <img src=x onerror=alert(1)>\u202e [link](https://x.test)";
    page = await openPage({ attach: {}, script: proposing(snippetAsk({ text, description: "a <b>bad</b> one", old_text: "the *old* text", old_description: "before" })), pace: 1 });
    await page.wait(60);
    const card = ask()!;
    expect(card.querySelector(".ask-q")!.textContent).toBe("Replace the snippet /check-notes?");
    const boxes = [...card.querySelectorAll("pre")].map((p) => p.textContent);
    expect(boxes).toEqual(["the *old* text", text.replace("\u202e", "\\u{202e}")]);
    expect(card.querySelectorAll("img, a, b, strong, h1")).toHaveLength(0);
    expect(card.textContent).toContain("a <b>bad</b> one");
    expect(card.textContent).toContain("The agent wrote this. When you send it with /check-notes");
  });

  it("the_card_has_two_answers", async () => {
    page = await openPage({ attach: {}, script: proposing(snippetAsk()), pace: 1 });
    await page.wait(60);
    const buttons = () => [...ask()!.querySelectorAll("button")].map((b) => b.textContent);
    expect(buttons()).toEqual(["Save snippet", "Don't save"]);
    expect(page.box.querySelector(".tool-row")!.textContent).toContain("Proposing a snippet/check-notes");
    // Not even a request that carries an "always" gets a third one, and a script's click answers nothing.
    const request = slot.getState().pending[0]!;
    await act(async () => slot.setState((s) => ({ ...s, pending: [{ ...request, always: ["*"] }] })));
    expect(buttons()).toEqual(["Save snippet", "Don't save"]);
    await page.click(".ask-btn.primary");
    await page.click(".ask-btn.secondary");
    expect(typedOps()).toEqual([]);
    expect(ask()).not.toBeNull();
  });

  it("the row says who saved it, and never that a refused one was saved", async () => {
    page = await openPage({ attach: {}, script: proposing(snippetAsk()).slice(0, 2), pace: 1 });
    await page.wait(60);
    const finish = async (metadata: unknown, is_error = false) => {
      await act(async () => page.mock.emit("s1", { type: "tool_call_finished", call_id: "call-s", title: "/check-notes", output: "x", is_error, metadata: metadata as never }));
      await page.wait();
      return page.box.querySelector(".tool-row")!.textContent;
    };
    expect(await finish({ snippet: "check-notes", saved: false, replaced: false })).toMatch(/^Did not save/);
    expect(await finish(null, true)).toMatch(/^Did not save/);
    expect(await finish({ snippet: "check-notes", saved: true, replaced: false })).toMatch(/^Saved a snippet\/check-notes.*Edit it$/);
  });
});
