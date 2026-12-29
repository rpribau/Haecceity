// PG2 (V0.3.2-PART-B.md §4.2): any chat is renamed from its row in the sidebar, over the mock wire.
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import type { MockWireOptions } from "../e2e/mock-wire";
import { app } from "../src/state/app";
import { slot } from "../src/state/store";
import { openPage, type Opened } from "./composer-helpers";

let page: Opened;
afterEach(() => page?.close());

const NOW = Date.now();
const SESSIONS = [
  { id: "ses_a", title: "Fix the parser", updated_ms: NOW - 1000, history: [] },
  { id: "ses_b", title: "Release notes", updated_ms: NOW - 2000, history: [] },
];
const open = async (options: MockWireOptions = {}) => (page = await openPage({ sessions: SESSIONS, ...options }));
const q = <T extends HTMLElement>(selector: string) => page.box.querySelector<T>(`.sidebar ${selector}`);
const titles = () => [...page.box.querySelectorAll(".session-title")].map((t) => t.textContent);
const link = (id: string) => q(`a[href="?session=${id}"]`)!;
const more = (id: string) => link(id).parentElement!.querySelector<HTMLElement>("[aria-haspopup=menu]")!;
const field = () => q<HTMLInputElement>(".chat-rename input");
const why = () => q(".chat-rename [role=alert]")?.textContent;
const asked = () => page.asked().flatMap((m) => (m.method === "session/rename" ? [m.params] : []));
const click = async (el: HTMLElement) => {
  await act(async () => el.click());
  await page.wait();
};
const typeIn = async (text: string) => {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field(), text);
    field()!.dispatchEvent(new Event("input", { bubbles: true }));
  });
};

describe("a chat's name in the sidebar", () => {
  it("f2_renames_and_esc_leaves", async () => {
    await open();
    app.setState({ panel: "sessions" });
    await page.key({ key: "F2" }, link("ses_b"));
    expect(field()!.value).toBe("Release notes");
    expect(document.activeElement).toBe(field());
    await typeIn("Something else");
    await page.key({ key: "Escape" }, field()!);
    expect([field(), titles(), asked()]).toEqual([null, ["Fix the parser", "Release notes"], []]);
    // Esc was the field's: the sheet is still open.
    expect(app.getState().panel).toBe("sessions");
    expect(document.activeElement).toBe(more("ses_b"));

    await page.key({ key: "F2" }, more("ses_b"));
    await typeIn("  Notes   for 0.3.2 ");
    await page.key({ key: "Enter" }, field()!);
    expect(asked()).toEqual([{ id: "ses_b", title: "Notes for 0.3.2" }]);
    expect([field(), titles()]).toEqual([null, ["Fix the parser", "Notes for 0.3.2"]]);
    expect(document.activeElement).toBe(more("ses_b"));
    // The chat was not opened for it.
    expect(slot.getState().sessionId).not.toBe("ses_b");
  });

  it("the_menu_has_rename_and_closes_with_esc_or_a_press_outside", async () => {
    await open();
    await click(more("ses_a"));
    const item = () => q("[role=menuitem]");
    expect([item()!.textContent, document.activeElement]).toEqual(["RenameF2", item()]);
    await page.key({ key: "Escape" }, item()!);
    expect([item(), document.activeElement]).toEqual([null, more("ses_a")]);
    await click(more("ses_a"));
    await act(async () => void document.body.dispatchEvent(new Event("pointerdown", { bubbles: true })));
    expect(item()).toBeNull();
    await click(more("ses_a"));
    await click(item()!);
    expect(field()!.value).toBe("Fix the parser");
  });

  it("an_empty_title_is_refused_and_a_long_one_is_cut", async () => {
    await open();
    await page.key({ key: "F2" }, link("ses_a"));
    await typeIn("   ");
    await page.key({ key: "Enter" }, field()!);
    expect([why(), asked()]).toEqual(["/rename needs a title: /rename <title>", []]);
    await typeIn("é".repeat(140));
    expect([why(), field()!.value]).toEqual([undefined, "é".repeat(100)]);
    // Enter that ends a composed character keeps nothing.
    await page.key({ key: "Enter", isComposing: true }, field()!);
    expect(asked()).toEqual([]);
  });

  it("a_refusal_is_said_and_what_was_typed_stays", async () => {
    const words = "the chat is being written by another program: rename it there";
    await open({ refuseRename: [-32005, words] });
    await page.key({ key: "F2" }, link("ses_a"));
    await typeIn("Mine");
    await page.key({ key: "Enter" }, field()!);
    expect([why(), field()!.value, field()!.readOnly]).toEqual([words, "Mine", false]);
    expect(app.getState().sessions.map((s) => s.title)).toEqual(["Fix the parser", "Release notes"]);
  });

  it("another_windows_rename_of_the_open_chat_shows_in_the_header", async () => {
    await open();
    await click(link("ses_a"));
    const header = () => page.box.querySelector("header .title-button")!.textContent;
    expect(header()).toBe("Fix the parser");
    const other = page.mock.sessions.get("ses_a")!;
    other.title = "Parser, done";
    await act(async () => page.mock.sessionsChanged());
    await page.wait();
    expect([header(), titles()]).toEqual(["Parser, done", ["Parser, done", "Release notes"]]);
  });

  it("a_window_that_may_not_write_has_no_menu", async () => {
    await open({ attach: undefined });
    expect(q("[aria-haspopup=menu]")).toBeNull();
    await page.key({ key: "F2" }, link("ses_a"));
    expect(field()).toBeNull();
  });
});
