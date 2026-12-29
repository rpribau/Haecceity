// AT5c (ATTACH-STEER-IMAGES.md §10.3, R8, `[A7]`, `[A16]`; the approved mock's P2, P12): pictures in the chat, what
// went with a message, and the steered row.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentEvent, Attached, Message, Picture } from "../src/gen";
import { drawnPixels, MAX_PIXELS, pictureSrc, viewer } from "../src/render/Picture";
import { groupWords } from "../src/render/turns";
import { ATTACHED_HEAD, CUT, emptySlot, fromHistory, NOT_RUN, prompt, reduce, STEER_HEAD, type Block, type SlotState, type ToolBlock } from "../src/state/slot";
import { connection, slot } from "../src/state/store";
import { Transcript } from "../src/views/Transcript";
import { ViewerHost } from "../src/views/Viewer";
import { RpcError } from "../src/wire/client";
import "./render-helpers";

const host = vi.hoisted(() => ({ request: vi.fn() }));
vi.mock("../src/start", () => ({ controller: { client: { request: host.request } } }));

const roots: Root[] = [];
/** As render-helpers' `mount`, unmounted after the test: a picture on screen holds its pixels. */
async function mount(node: ReactNode): Promise<HTMLElement> {
  const at = document.body.appendChild(document.createElement("div"));
  const root = createRoot(at);
  roots.push(root);
  await act(async () => root.render(node));
  return at;
}

/** A screen the test scrolls: `see` puts pictures in view, by their place in the page. */
const eyes = new Map<Element, (seen: boolean) => void>();
class Eye {
  constructor(private readonly tell: (e: { isIntersecting: boolean }[]) => void) {}
  observe(el: Element) {
    eyes.set(el, (isIntersecting) => this.tell([{ isIntersecting }]));
  }
  disconnect() {}
}
const pics = (root: ParentNode) => [...root.querySelectorAll<HTMLButtonElement>("button.att-pic")];
const see = (el: Element, seen = true) => act(async () => eyes.get(el)!(seen));

const hex = (n: number) => n.toString(16).padStart(64, "0");
const png = (n: number, over: Partial<Picture> = {}): Picture => ({ media_type: "image/png", width: 640, height: 1040, bytes: 118_400, sha256: hex(n), ...over });
let calls = 0;
const readPicture = (n: number, over: Partial<Picture> = {}): Message[] => {
  const id = `r${++calls}`;
  return [
    { role: "assistant", content: null, tool_calls: [{ id, name: "read", arguments: "{}" }] },
    { role: "tool", tool_call_id: id, content: "<type>image</type>", metadata: { title: `shots/${n}.png`, image: { ...png(n), ...over } as never } },
  ];
};
const past = (...messages: Message[]) => fromHistory([{ role: "user", content: "Show me" }, ...messages]).blocks;
/** Each picture under its own row: a note between the reads keeps them from folding. */
const apart = (list: Message[][]) => list.flatMap((m) => [...m, { role: "assistant", content: "." } as Message]);

const events = (list: AgentEvent[], from: SlotState = emptySlot) => list.reduce((s, event) => reduce(s, { seq: s.seq + 1, event }), from);
const echo = (s: SlotState, text: string, over = {}) => prompt(s, { seq: s.seq + 1, text, ...over });
const kinds = (blocks: Block[]) => blocks.map((b) => (b.kind === "user" || b.kind === "steer" ? `${b.kind}: ${b.text}` : b.kind));

beforeEach(() => {
  vi.stubGlobal("IntersectionObserver", Eye);
  connection.setState({ status: "ready" });
  slot.setState({ ...emptySlot, slot: "s1" });
  viewer.setState({ at: null, back: null });
  host.request.mockReset().mockImplementation(async () => ({ media_type: "image/png", data: "AAAA" }));
});
afterEach(() => {
  act(() => roots.splice(0).forEach((r) => r.unmount()));
  expect(drawnPixels()).toBe(0);
  document.body.replaceChildren();
  vi.unstubAllGlobals();
});

describe("a picture (R8)", () => {
  it("only_the_four_raster_types_build_an_address", async () => {
    for (const kind of ["png", "jpeg", "gif", "webp"]) expect(pictureSrc(`image/${kind}`, "AAAA")).toBe(`data:image/${kind};base64,AAAA`);
    for (const kind of ["image/svg+xml", "IMAGE/PNG", "image/png,<svg>", "image/png;x", "text/html", "image/avif", "image/bmp", ""]) expect(pictureSrc(kind, "AAAA")).toBeNull();
    // What the wire says it is, not what the record says; and then a box, never an address.
    host.request.mockResolvedValue({ media_type: "image/svg+xml", data: "AAAA" });
    const root = await mount(<Transcript blocks={past(...readPicture(1))} />);
    await see(pics(root)[0]!);
    expect(root.querySelector("img")).toBeNull();
    expect(root.querySelector(".att-pic")?.textContent).toContain("cannot be drawn");
  });

  it("a_picture_loads_when_its_row_is_seen", async () => {
    const root = await mount(<Transcript blocks={past(...apart([readPicture(1), readPicture(2)]))} />);
    expect(host.request).not.toHaveBeenCalled();
    const [first] = pics(root);
    expect(first!.textContent).toBe("1.png640 × 1,040 · 119 KB");
    expect(first!.style.getPropertyValue("--w")).toBe("640px");
    await see(first!);
    expect(host.request.mock.calls).toEqual([["blob/get", { slot: "s1", sha256: hex(1) }]]);
    expect(first!.querySelector("img")?.getAttribute("src")).toBe("data:image/png;base64,AAAA");
    expect(root.querySelectorAll("img")).toHaveLength(1);
  });

  it("asks again when the connection is back, and says a file that is gone", async () => {
    connection.setState({ status: "reconnecting" });
    const root = await mount(<Transcript blocks={past(...readPicture(1))} />);
    await see(pics(root)[0]!);
    expect(host.request).not.toHaveBeenCalled();
    host.request.mockRejectedValue(new RpcError(-32602, "no such picture in this chat"));
    await act(async () => {
      connection.setState({ status: "ready" });
      await new Promise((r) => setTimeout(r, 40));
    });
    expect(root.querySelector(".att-pic")?.textContent).toContain("The picture’s file is gone");
    expect(drawnPixels()).toBe(0);
  });

  it("decoded_pixels_stay_under_the_budget", async () => {
    const big = { width: 5000, height: 4000 }; // 20 MP: two fit
    const root = await mount(<Transcript blocks={past(...apart([1, 2, 3].map((n) => readPicture(n, big))), ...readPicture(4, { width: 8000, height: 7000 }))} />);
    const [a, b, c, huge] = pics(root);
    const has = () => [a, b, c].map((el) => !!el!.querySelector("img"));
    await see(a!);
    await see(b!);
    // The first is still in view, the second is not: the second gives its pixels back.
    await see(b!, false);
    await see(c!);
    expect(has()).toEqual([true, false, true]);
    expect(drawnPixels()).toBeLessThanOrEqual(MAX_PIXELS);
    // Seen again, it comes back; both others are in view, so the one seen first rests.
    await see(b!);
    expect(has()).toEqual([false, true, true]);
    expect(drawnPixels()).toBeLessThanOrEqual(MAX_PIXELS);
    // One above the budget alone is never asked for here.
    await see(huge!);
    expect(huge!.textContent).toContain("too large to draw here: open it");
    expect(host.request.mock.calls.some(([, p]) => p.sha256 === hex(4))).toBe(false);
  });

  it("a picture larger than its record says is counted as it is", async () => {
    const root = await mount(<Transcript blocks={past(...readPicture(1, { width: 10, height: 10 }))} />);
    const [el] = pics(root);
    await see(el!);
    const img = el!.querySelector("img")!;
    Object.defineProperties(img, { naturalWidth: { value: 8000 }, naturalHeight: { value: 8000 } });
    await act(async () => img.dispatchEvent(new Event("load")));
    expect(el!.querySelector("img")).toBeNull();
    expect(drawnPixels()).toBe(0);
  });
});

describe("in the chat", () => {
  it("a_past_chat_shows_its_pictures", async () => {
    const content = `Compare the two\n\n${ATTACHED_HEAD}\n\n<file path="a.md" bytes="3">\nsecret words\n</file>`;
    const attachments: Attached[] = [
      { kind: "file", name: "a.md", path: "docs/a.md", bytes: 4120 },
      { kind: "image", name: "one.png", bytes: 118_400, picture: png(1) },
      { kind: "url", name: "Retry, explained", url: "https://example.org/r" },
      { kind: "image", name: "two.png", refused: "the file was gone when it was read" },
    ];
    const blocks = fromHistory([{ role: "user", content, attachments }, ...[2, 3, 4].flatMap((n) => readPicture(n))]).blocks;
    const root = await mount(<Transcript blocks={blocks} />);
    expect(root.textContent).not.toContain("secret words");
    expect(root.querySelector(".request")?.textContent).toBe("You: Compare the two");
    expect([...root.querySelectorAll(".att-sent li")].map((li) => li.textContent)).toEqual(["docs/a.md5 KB", "Retry, explainedexample.org"]);
    expect(root.querySelector(".att-sent-no")?.textContent).toBe("two.png was not attached: the file was gone when it was read");
    expect(root.querySelectorAll('.request-wrap [data-at="said"] .att-pic')).toHaveLength(1);
    // The rows fold, their pictures do not (P2).
    const group = root.querySelector("details.work-group") as HTMLDetailsElement;
    expect(group.querySelector("summary")?.textContent).toBe("Read 3 pictures");
    expect(group.open).toBe(false);
    expect(group.querySelector(".att-pic")).toBeNull();
    expect(root.querySelectorAll('.work [data-at="many"] .att-pic')).toHaveLength(3);
  });

  it("a_chat_written_before_0_3_2_shows_what_it_showed", async () => {
    const old: Message[] = [
      { role: "user", content: 'look at @a.md\n\n<file path="a.md">\nits text\n</file>\n\n<project_knowledge>\nx' },
      { role: "assistant", content: null, tool_calls: [{ id: "c1", name: "read", arguments: '{"filePath":"a.md"}' }] },
      { role: "tool", tool_call_id: "c1", content: "1: its text", metadata: { title: "a.md" } },
      { role: "assistant", content: "Done." },
    ];
    const blocks = fromHistory(old).blocks;
    expect(blocks[0]).toEqual({ kind: "user", id: "b0", message: 0, text: 'look at @a.md\n\n<file path="a.md">\nits text\n</file>' });
    const root = await mount(<Transcript blocks={blocks} />);
    expect(root.querySelector(".att-pic, .att-pics, .att-sent, .att-steer")).toBeNull();
    expect(root.querySelector(".tool-output")?.textContent).toBe("1: its text");
  });

  it("says which files and pictures a folded run read", () => {
    const read = (image?: Picture) => ({ kind: "tool", id: "x", name: "read", args: "{}", status: "done", waiting: false, metadata: image ? { image } : null }) as unknown as ToolBlock;
    expect(groupWords([read(), read(png(1)), read(), read(png(2))])).toBe("Read 2 files, 2 pictures");
    expect(groupWords([read(png(1)), read()])).toBe("Read 1 picture, 1 file");
  });

  it("shows the last six of many, and says what the model no longer has", async () => {
    const root = await mount(<Transcript blocks={past(...Array.from({ length: 22 }, (_, i) => readPicture(i)).flat())} />);
    expect(root.querySelectorAll(".att-pic")).toHaveLength(6);
    expect(root.querySelector(".att-pic-cap")?.textContent).toBe("The model keeps the newest 20 pictures of a chat; the first 2 it no longer has.");
    await act(async () => root.querySelector<HTMLElement>(".att-more")!.click());
    expect(root.querySelectorAll(".att-pic")).toHaveLength(22);
    const pruned = await mount(<Transcript blocks={past(...readPicture(1, { unsent: true }))} />);
    expect(pruned.querySelector(".att-pic-cap")?.textContent).toBe("The model no longer has this picture. Attach it again if it still matters.");
  });

  it("draws a hostile name as text", async () => {
    const name = "shot\u202egnp.exe\n<img src=x onerror=alert(1)>.png";
    const attachments: Attached[] = [
      { kind: "image", name, picture: png(1) },
      { kind: "file", name, refused: "</p><script>alert(1)</script>" },
    ];
    const root = await mount(<Transcript blocks={fromHistory([{ role: "user", content: "x", attachments }]).blocks} />);
    expect(root.querySelector("script, img")).toBeNull();
    expect(root.textContent).toContain("shot\\u{202e}gnp.exe\\n<img src=x");
    await see(pics(root)[0]!);
    expect(root.querySelector("img")?.alt).toBe("shot\\u{202e}gnp.exe\\n<img src=x onerror=alert(1)>.png");
  });

  it("the viewer goes through the chat's pictures and gives the focus back", async () => {
    const blocks = past(...readPicture(1), ...readPicture(2));
    slot.setState({ ...emptySlot, slot: "s1", blocks });
    const settle = () => act(async () => void (await new Promise((r) => setTimeout(r, 40))));
    const root = await mount(
      <>
        <Transcript blocks={blocks} />
        <ViewerHost />
      </>,
    );
    const [, second] = pics(root);
    second!.focus();
    second!.click();
    await settle();
    const dialog = root.querySelector<HTMLElement>('[role="dialog"]')!;
    expect(document.activeElement).toBe(dialog);
    expect(dialog.querySelector("header")?.textContent).toContain("2 of 2");
    expect(dialog.querySelector("img")?.getAttribute("src")).toBe("data:image/png;base64,AAAA");
    const key = (k: string) => (document.activeElement ?? dialog).dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true }));
    key("ArrowLeft");
    await settle();
    expect(dialog.getAttribute("aria-label")).toBe("Picture 1.png");
    key("Tab");
    expect(dialog.contains(document.activeElement)).toBe(true);
    key("Escape");
    await settle();
    expect(root.querySelector('[role="dialog"]')).toBeNull();
    expect(document.activeElement).toBe(second);
  });
});

describe("what goes with a message, live", () => {
  it("is a row at once, with the page it fetches, and says a refusal once", async () => {
    const refused: Attached = { kind: "file", name: "x.pdf", refused: "PDF files cannot be attached yet." };
    let s = echo(emptySlot, "Do we follow this?", { attachments: [{ kind: "url", name: "example.org" }, { kind: "file", name: "x.pdf" }] });
    expect(kinds(s.blocks)).toEqual(["user: Do we follow this?"]);
    expect(s.waiting).toEqual([]);
    let root = await mount(<Transcript blocks={s.blocks} />);
    expect(root.querySelector(".att-fetching")?.textContent).toBe("Fetchingexample.orgrunning");
    s = events([{ type: "error", message: `x.pdf was not attached: ${refused.refused}` }, { type: "turn_started" }, { type: "attached", attachments: [{ kind: "url", name: "Retry", url: "https://example.org/" }, refused] }], s);
    expect(kinds(s.blocks)).toEqual(["user: Do we follow this?"]);
    root = await mount(<Transcript blocks={s.blocks} />);
    expect(root.querySelector(".att-fetching")).toBeNull();
    expect(root.textContent!.split("x.pdf was not attached")).toHaveLength(2);
  });

  it("another prompt waits for its own turn", () => {
    let s = echo(echo(emptySlot, "one"), "two", { queued: true });
    expect([kinds(s.blocks), s.waiting.map((w) => w.text)]).toEqual([["user: one"], ["two"]]);
    s = events([{ type: "turn_started" }, { type: "turn_finished", reason: { type: "completed" } }, { type: "turn_started" }], s);
    expect([kinds(s.blocks), s.waiting]).toEqual([["user: one", "user: two"], []]);
  });
});

describe("Steer", () => {
  const call = (id: string, name = "bash"): AgentEvent => ({ type: "tool_call_started", call: { id, name, arguments: `{"command":"${id}"}` } });
  const cut = (id: string, output = CUT): AgentEvent => ({ type: "tool_call_finished", call_id: id, title: "bash", output, is_error: true });
  const ask = (id: string, call: string): AgentEvent => ({ type: "permission_requested", request: { id, session_id: "s", tool_call_id: call, permission: "bash", patterns: [], always: [], metadata: {} } });
  const running = () => events([{ type: "turn_started" }, call("one"), call("two"), call("three", "read"), { type: "text_delta", text: "" }], echo(emptySlot, "Fix it"));

  it("the_word_steered_waits_for_the_engines_event", async () => {
    let s = echo(echo(running(), "Then the changelog.", { queued: true }), "Look at 390 px.", { steer: true });
    const draw = async () => (await mount(<Transcript blocks={s.blocks} steering={s.steering} />)).querySelector(".att-steer")?.textContent;
    expect(await draw()).toBe("Steering…Look at 390 px.");
    expect(s.waiting.map((w) => w.text)).toEqual(["Then the changelog."]);
    s = events([{ type: "compaction_started", auto: true }, ask("p1", "two"), cut("one"), { type: "permission_resolved", request_id: "p1", reply: { type: "reject", feedback: null } }, cut("two"), cut("three", NOT_RUN), ask("p2", "gone")], s);
    s = events([{ type: "steered", text: "Look at 390 px.", cancelled: 2 }], s);
    expect(await draw()).toBe("SteeredLook at 390 px.");
    expect([s.pending, s.compacting, s.steering, s.busy]).toEqual([[], false, [], true]);
    const root = await mount(<Transcript blocks={s.blocks} />);
    expect(root.querySelectorAll("article.turn")).toHaveLength(1);
    expect([...root.querySelectorAll(".tool-row")].map((r) => [r.querySelector(".verb")?.textContent, r.querySelector(".tool-state")?.textContent])).toEqual([
      ["Ran", "stopped by you"],
      ["Did not run", "not answered: you steered"],
      ["Did not read", "not run: you steered"],
    ]);
    expect(root.querySelector(".tool-failed")).toBeNull();
  });

  it("one that came too late starts the next turn, before the queue, and says so", async () => {
    let s = echo(echo(running(), "queued", { queued: true }), "late", { steer: true });
    s = events([{ type: "turn_finished", reason: { type: "completed" } }, { type: "turn_started" }], s);
    expect(kinds(s.blocks).filter((k) => k !== "tool" && k !== "assistant")).toEqual(["user: Fix it", "user: late"]);
    expect(s.waiting.map((w) => w.text)).toEqual(["queued"]);
    const root = await mount(<Transcript blocks={s.blocks} />);
    expect(root.querySelector(".att-was")?.textContent).toBe("The turn had just ended, so this went as your next message.");
    expect(root.querySelector(".att-steer")).toBeNull();
  });

  it("a tab opened after the echo takes the steer out of its prompts", () => {
    const s = events([{ type: "steered", text: "b", cancelled: 0 }], echo(echo(running(), "a", { queued: true }), "b", { queued: true }));
    expect([s.waiting.map((w) => w.text), s.blocks.at(-1)]).toMatchObject([["a"], { kind: "steer", text: "b" }]);
  });

  it("is read back from a past chat, its mark or not", () => {
    const content = `${STEER_HEAD} More.</system-reminder>\n\nLook at 390 px.\n\n${ATTACHED_HEAD}\n\n<file path="a">\nx\n</file>`;
    for (const steer of [true, undefined]) expect(kinds(fromHistory([{ role: "user", content, steer }]).blocks)).toEqual(["steer: Look at 390 px."]);
  });

  it("a stop says so too", () => {
    const s = events([ask("p1", "two"), cut("one"), { type: "permission_resolved", request_id: "p1", reply: { type: "reject", feedback: null } }, cut("two"), { type: "turn_finished", reason: { type: "interrupted" } }], running());
    expect((s.blocks[2] as ToolBlock).decision).toBe("not answered: you stopped");
  });
});

it("the engine's fixed texts are the ones this page looks for", () => {
  const rust = (path: string) => readFileSync(join(process.cwd(), "../crates", path), "utf8");
  expect(rust("hae-protocol/src/text.rs")).toContain(`"${ATTACHED_HEAD}"`);
  expect(rust("hae-core/src/steer.rs")).toContain(`"${STEER_HEAD}`);
  expect(rust("hae-core/src/steer.rs")).toContain(`"${NOT_RUN}"`);
  expect(rust("hae-tools/src/tool.rs")).toContain(`"${CUT}"`);
  expect(rust("hae-core/src/blobs.rs")).toContain("not sent: this model does not read pictures");
  expect(rust("hae-core/src/blobs.rs")).toMatch(/MAX_SENT: usize = 20;/);
  expect(rust("hae-tools/src/builtin/read.rs")).toContain("(an image, and this session's model cannot read images)");
});
