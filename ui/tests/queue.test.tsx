// PG1 (V0.3.2-PART-B.md §4.1): a waiting message is changed or removed from its row, over the mock wire.
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { app } from "../src/state/app";
import { changing } from "../src/state/queue";
import { slot } from "../src/state/store";
import { refusal } from "../src/views/rewind";
import { openPage, png, type Opened } from "./composer-helpers";

let page: Opened;
afterEach(() => page?.close());

const LATE = "it had already started: Stop ends it";
const rows = () => [...page.box.querySelectorAll(".next li")].map((r) => r.querySelector(".next-text")?.textContent ?? "(field)");
const field = () => page.box.querySelector<HTMLTextAreaElement>(".next-edit textarea");
const button = (name: string, nth = 0) => [...page.box.querySelectorAll<HTMLElement>(".next button")].filter((b) => (b.title || b.textContent) === name)[nth]!;
const press = async (name: string, nth = 0) => {
  await act(async () => button(name, nth).click());
  await page.wait();
};
const typeIn = async (text: string) => {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(field(), text);
    field()!.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await page.wait();
};
/** What takes a few frames to be drawn, or its failure. */
const drawn = async (check: () => void) => {
  for (let i = 0; i < 50; i++) {
    try {
      return check();
    } catch {
      await page.wait();
    }
  }
  check();
};
const edits = () => page.asked().flatMap((m) => (m.method === "session/queue_edit" ? [m.params] : []));
const seqs = () => slot.getState().waiting.map((q) => q.seq);
/** A turn that runs, and these behind it. */
const waiting = async (texts: string[], attach: object = {}) => {
  changing.setState({ list: [] });
  page = await openPage({ attach: { hold: true, ...attach } });
  for (const text of ["run", ...texts]) {
    await page.type(text);
    await page.key({ key: "Enter" });
  }
  await drawn(() => expect(rows()).toEqual(texts));
};
/** The running turn ends, and the next message starts. */
const ends = async () => {
  await act(async () => page.mock.endTurn("s1"));
  await page.wait(60);
};

describe("a waiting message", () => {
  it("the_row_changes_on_the_hosts_notice_not_on_the_click", async () => {
    await waiting(["same", "same", "last"], { holdQueue: true });
    const [first, second] = seqs();
    await press("Remove from the queue", 1);
    await press("Edit");
    await typeIn("other");
    await page.key({ key: "Enter" }, field()!);
    expect(edits()).toEqual([{ slot: "s1", seq: second }, { slot: "s1", seq: first, text: "other" }]);
    await drawn(() => expect(rows()).toEqual(["(field)", "same", "last"]));
    expect([field()!.readOnly, slot.getState().waiting[0]!.text]).toEqual([true, "same"]);
    // A second click asks nothing more.
    await press("Remove from the queue");
    expect(edits()).toHaveLength(2);
    await act(async () => page.mock.tellQueue());
    await page.wait();
    await drawn(() => expect(rows()).toEqual(["other", "last"]));
    expect(seqs()[0]).toBe(first);
    await drawn(() => expect(document.activeElement).toBe(button("Edit")));
    await drawn(() => expect(changing.getState().list).toEqual([]));
  });

  it("an_edit_that_came_too_late_puts_the_text_back_in_the_composer", async () => {
    // The engine had taken it: the notice says so.
    await waiting(["then the tests"], { lateQueue: true });
    await page.type("a draft");
    await press("Edit");
    await typeIn("then the tests, all of them");
    await page.key({ key: "Enter" }, field()!);
    await drawn(() => expect(field()).toBeNull());
    await drawn(() => expect(page.editor().value).toBe("a draft\nthen the tests, all of them"));
    await drawn(() => expect(page.notes()).toEqual([LATE]));
    await drawn(() => expect(document.activeElement).toBe(page.editor()));
    // The next message goes, and the line with it.
    await page.key({ key: "Enter" });
    await drawn(() => expect([page.editor().value, page.notes()]).toEqual(["", []]));
  });

  it("a message that starts while its field is open gives back what was typed, and only that", async () => {
    await waiting(["one", "two"]);
    await press("Edit");
    await typeIn("one, changed");
    await ends();
    await drawn(() => expect(rows()).toEqual(["two"]));
    await drawn(() => expect([page.editor().value, page.notes()]).toEqual(["one, changed", [LATE]]));
    await page.type("");
    await press("Edit");
    await ends();
    await drawn(() => expect([page.editor().value, rows(), document.activeElement]).toEqual(["", [], page.editor()]));
  });

  it("a removal that came too late says so; the host's refusal is the same word", async () => {
    await waiting(["one"], { lateQueue: true });
    await press("Remove from the queue");
    await drawn(() => expect([rows(), page.notes()]).toEqual([["one"], [LATE]]));
    await page.close();
    await waiting(["two"]);
    // The host started it, and this window has not heard yet.
    const { waiting: held } = slot.getState();
    await ends();
    await act(async () => slot.setState((s) => ({ ...s, waiting: held })));
    await page.wait();
    await press("Remove from the queue");
    expect(edits()).toHaveLength(1);
    await drawn(() => expect(page.notes()).toEqual([LATE]));
    expect(app.getState().toasts).toEqual([]);
  });

  it("an_empty_edit_is_refused", async () => {
    await waiting(["one"]);
    await press("Edit");
    await typeIn("  ");
    await press("Keep");
    expect(page.box.querySelector(".next [role=alert]")!.textContent).toBe("an empty text is refused: remove it instead");
    expect([edits(), field()!.getAttribute("aria-invalid")]).toEqual([[], "true"]);
    await typeIn("one more");
    expect(page.box.querySelector(".next [role=alert]")).toBeNull();
    // Esc leaves the row as it was and does not stop the turn; a text that did not change asks nothing.
    await page.key({ key: "Escape" }, field()!);
    await drawn(() => expect([rows(), slot.getState().busy, document.activeElement]).toEqual([["one"], true, button("Edit")]));
    await press("Edit");
    await page.key({ key: "Enter" }, field()!);
    await drawn(() => expect([rows(), edits(), page.ops().some((o) => o.type === "interrupt")]).toEqual([["one"], [], false]));
  });

  it("what is attached is shown and stays; another window's change and removal are seen", async () => {
    await waiting([]);
    await page.paste([new File([png(10, 10)], "a\u202e.png", { type: "image/png" })]);
    await page.type("Compare it");
    await page.key({ key: "Enter" });
    await press("Edit");
    const with_ = page.box.querySelector(".next-edit p")!.textContent!;
    expect(with_).toContain("Goes with it, unchanged: a");
    expect(with_).not.toContain("\u202e");
    await typeIn("Compare them");
    const seq = seqs()[0]!;
    const told = async (change: "edited" | "withdrawn", text?: string) => {
      await act(async () => page.mock.queueChanged("s1", seq, change, text));
      await page.wait();
    };
    await told("edited", "Compare both");
    expect([slot.getState().waiting[0]!.text, field()!.value]).toEqual(["Compare both", "Compare them"]);
    expect(refusal({ ...slot.getState(), busy: false })).toContain("withdraw it");
    await told("withdrawn");
    await drawn(() => expect([rows(), page.editor().value, page.notes()]).toEqual([[], "Compare them", ["it was removed in another window"]]));
    expect(refusal({ ...slot.getState(), busy: false })).toBeNull();
  });

  it("a refusal keeps the field and its text; an older host has no buttons", async () => {
    await waiting(["one"], { refuseQueue: true });
    await press("Edit");
    await typeIn("other");
    await press("Keep");
    expect([field()!.value, field()!.readOnly, app.getState().toasts.at(-1)?.text]).toEqual(["other", false, "not taken here"]);
    await press("Cancel");
    await page.close();
    page = await openPage({ attach: undefined });
    await act(async () => slot.setState((s) => ({ ...s, busy: true, waiting: [{ seq: 9, text: "later" }] })));
    await page.wait();
    await drawn(() => expect([rows(), page.box.querySelectorAll(".next button").length]).toEqual([["later"], 0]));
  });
});
