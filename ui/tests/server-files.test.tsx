// 0.3.2 MP2 (V0.3.2-PART-B.md §5.3): `@server:` in the composer lists what a connected server can give, and a chosen one
// goes with the message.
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { serverFiles, serverOffers } from "../e2e/attach-fixtures";
import type { MockWireOptions } from "../e2e/mock-wire";
import { typedResource } from "../src/views/attach";
import { openPage, type Opened } from "./composer-helpers";

let page: Opened | undefined;
afterEach(async () => {
  await page?.close();
  page = undefined;
});

async function open(attach: MockWireOptions["attach"] = { resources: serverFiles }) {
  page = await openPage({ attach });
  await act(async () => serverOffers.forEach((e) => page!.mock.emit("s1", e)));
  await page.wait(60);
  return page;
}
const type = async (text: string) => {
  await page!.type(text);
  await page!.wait(120);
};
const rows = () => [...page!.box.querySelectorAll(".att-hits [role=option]")].map((r) => r.textContent);
const why = () => page!.box.querySelector(".att-why")?.textContent;

describe("a server's files", () => {
  it("are asked for from `@server:` at the end of the draft", () => {
    expect(typedResource("see @linear:ABC 12")).toEqual({ server: "linear", filter: "ABC 12", at: 4 });
    for (const no of ["@linear", "a@linear:x", "@linear:x\nmore", "@a b:c"]) expect(typedResource(no)).toBeNull();
  });

  it("are listed by name and address, found by what is typed, and chosen with Enter", async () => {
    const p = await open();
    await type("Is this fixed? @linear:");
    expect(rows()).toHaveLength(5);
    expect(rows()[0]).toBe("ABC-12: Export stops when the server is busy linear://issue/ABC-124 KB");
    // The server's text is text.
    expect(p.box.querySelectorAll(".att-hits img")).toHaveLength(0);
    expect(rows()[4]).toContain("<img src=x>\\u{202e}gnp.exe");
    await type("Is this fixed? @linear:abc-12");
    await p.key({ key: "ArrowDown" });
    expect(p.box.querySelector(".att-hits [aria-selected=true]")!.textContent).toContain("the screenshot");
    await type("Is this fixed? @linear:abc-9");
    expect(rows()).toHaveLength(1);
    await p.key({ key: "Enter" });
    expect(p.editor().value).toBe("Is this fixed? ");
    expect(p.chips()).toEqual(["ABC-9: Say which file failed 2 KB · from linear"]);
    expect(p.ops().some((o) => o.type === "user_input")).toBe(false);
    await p.key({ key: "Enter" });
    expect(p.ops().at(-1)).toMatchObject({ type: "user_input", attachments: [{ from: "url", url: "mcp:linear:linear://issue/ABC-9" }] });
    await p.wait(60);
    expect(p.box.querySelector(".att-sent")!.textContent).toBe("ABC-9: Say which file failed2 KB · from linear");
  });

  it("one that is neither text nor a picture is refused by name", async () => {
    const p = await open();
    await type("@linear:recording");
    await p.key({ key: "Tab" });
    expect(p.chips()).toEqual([]);
    expect(p.notes()).toEqual(["ABC-12: the recording was not attached: only text and pictures are read from a server"]);
  });

  it("says why there is nothing to choose, and lets the message go on", async () => {
    const p = await open();
    await type("@linear:invoice");
    expect(why()).toBe("The server linear has none by that name.");
    await type("@linear:invoice is not there");
    expect(p.box.querySelector(".att-pop")).toBeNull();
    await type("@linear:abc");
    await p.key({ key: "Escape" });
    expect(p.box.querySelector(".att-pop")).toBeNull();
    // Not a server, or not one that is connected.
    await type("@other:abc");
    expect(p.box.querySelector(".att-pop")).toBeNull();
  });

  it.each<[{ state?: "failed" | "loading" }, string]>([
    [{}, "The server linear has no files to give."],
    [{ state: "failed" }, "The server linear did not give its list. Type on to ask again."],
    [{ state: "loading" }, "Asking the server linear for its files…"],
  ])("%j", async (linear, said) => {
    const p = await open({ resources: { linear } });
    await type("@linear:");
    expect(why()).toBe(said);
    if (linear.state !== "loading") return;
    // The row it is meant for is on its way: Enter does not send the half-typed line.
    await p.key({ key: "Enter" });
    expect(p.ops().some((o) => o.type === "user_input")).toBe(false);
  });

  it("the first 200 say how many there are", async () => {
    const resources = Array.from({ length: 1204 }, (_, i) => ({ uri: `linear://n/${i}`, name: `item ${i}`, kind: "text" as const }));
    const p = await open({ resources: { linear: { resources } } });
    await type("@linear:");
    expect(rows()).toHaveLength(200);
    expect(p.box.querySelector(".att-foot")!.textContent).toContain("The first 200 of 1,204. Type part of the name to find the rest");
    await type("@linear:item 1203");
    expect(rows()).toHaveLength(1);
  });
});
