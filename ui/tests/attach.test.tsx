import { act } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { MOCK_LIMITS, MOCK_MODELS } from "../e2e/mock-wire";
import { controller } from "../src/start";
import { chipsOf } from "../src/state/attach";
import { slot } from "../src/state/store";
import { fitPicture, sniff } from "../src/views/attach";
import { openPage, png, type Opened } from "./composer-helpers";

let page: Opened;
afterEach(async () => {
  await page?.close();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const picture = (name = "shot.png", w = 640, h = 400) => new File([png(w, h)], name, { type: "image/png" });
const entries = [
  { path: "src/panel.rs", bytes: 4120 },
  { path: "logs/build.log", bytes: 5_310_224 },
  { path: "src", dir: true as const, files: 96 },
];

describe("attach", () => {
  it("a_pasted_picture_becomes_a_chip", async () => {
    page = await openPage();
    await page.paste([picture()]);
    expect(page.chips()).toEqual(["shot.png 640 × 400"]);
    expect(page.box.querySelector<HTMLImageElement>(".att-thumb")!.src).toMatch(/^data:image\/png;base64,/);
    await page.type("What is wrong here?");
    await page.key({ key: "Enter" });
    expect(page.ops().at(-1)).toEqual({ type: "user_input", text: "What is wrong here?", attachments: [{ from: "upload", id: "up_1" }] });
    expect(page.chips()).toEqual([]);
    // What an office program copies is text with a picture of it: the text is meant.
    await page.paste([picture("image.png")], "a table\tof cells");
    expect(page.chips()).toEqual([]);
  });

  it("a_larger_picture_is_scaled_before_it_is_sent", async () => {
    const sizes: [number, number][] = [];
    vi.stubGlobal("createImageBitmap", async () => ({ width: 5152, height: 2000, close: () => {} }));
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({ drawImage: () => {} } as never);
    vi.spyOn(HTMLCanvasElement.prototype, "toBlob").mockImplementation(function (this: HTMLCanvasElement, done) {
      sizes.push([this.width, this.height]);
      done(new Blob([png(this.width, this.height)]));
    });
    page = await openPage();
    await page.paste([picture("wide.png", 5152, 2000)]);
    expect(sizes).toEqual([[2576, 1000]]);
    expect(page.chips()).toEqual(["wide.png made smaller to send"]);
    expect(page.mock.uploads.get("up_1")!.picture).toMatchObject({ width: 2576, height: 1000 });

    // Still over the limit at the right side: smaller again, until it fits.
    sizes.length = 0;
    vi.mocked(HTMLCanvasElement.prototype.toBlob).mockImplementation(function (this: HTMLCanvasElement, done) {
      sizes.push([this.width, this.height]);
      done(new Blob([new Uint8Array(this.width > 2000 ? MOCK_LIMITS.max_upload_bytes + 1 : 10)]));
    });
    expect((await fitPicture(picture(), "image/png", MOCK_LIMITS))!.scaled).toBe(true);
    expect(sizes.map(([w]) => w)).toEqual([2576, 1932]);
  });

  it("a_dropped_folder_is_refused_with_its_sentence", async () => {
    page = await openPage({ attach: { entries } });
    await page.drop([{ file: new File([], "panel"), folder: true }, { file: picture() }]);
    expect(page.chips()).toEqual(["shot.png 640 × 400"]);
    expect(page.notes()[0]).toMatch(/^A browser does not say where a dropped folder is, so “panel” was not attached\./);
    await page.click(".att-note .link");
    expect(page.box.querySelector<HTMLInputElement>(".att-find input")!.value).toBe("panel");
    expect(page.notes()).toEqual([]);
  });

  it("the_eleventh_chip_is_refused", async () => {
    page = await openPage();
    await page.paste(Array.from({ length: 11 }, (_, i) => picture(`${i}.png`)));
    expect(page.chips()).toHaveLength(10);
    expect(page.notes()).toEqual(["One message carries at most 10 things. Remove one to add another."]);
    await page.click(".att-plus");
    expect([...page.box.querySelectorAll<HTMLButtonElement>(".att-item")].map((b) => b.disabled)).toEqual([true, true, true, true, false]); // New snippet… is no attachment
    await page.click(".att-chip:last-child .att-x");
    expect(page.chips()).toHaveLength(9);
    expect(page.notes()).toEqual([]);
    expect(page.mock.drops).toEqual(["up_10"]);
  });

  it("a_draft_keeps_its_chips", async () => {
    page = await openPage({ attach: { entries } });
    const first = slot.getState().sessionId;
    await page.paste([picture()]);
    await page.type("half a thought");
    await act(async () => controller!.newChat());
    await page.wait();
    expect([page.chips(), page.editor().value]).toEqual([[], ""]);
    await act(async () => controller!.switchTo(first));
    await page.wait();
    expect([page.chips(), page.editor().value]).toEqual([["shot.png 640 × 400"], "half a thought"]);
    // What a reload finds: the reference, never the bytes; and with the host's slot gone, that it is gone.
    const kept = sessionStorage.getItem(`hae.chips.${first}`)!;
    expect(kept).toContain("up_1");
    expect(kept).not.toContain('"data"');
    page.mock.slots.clear();
    page.mock.sessions.set(first, { id: first, updated_ms: 0, history: [] });
    await act(async () => controller!.switchTo(first));
    await page.wait();
    expect(page.chips()).toEqual(["shot.png not kept when hae serve stopped"]);
    expect(page.box.querySelector<HTMLButtonElement>(".composer .send")!.disabled).toBe(true);
    await page.click(".att-again");
    await page.wait(60);
    expect(page.chips()).toEqual(["shot.png 640 × 400"]);
  });

  it("a_hostile_name_is_text", async () => {
    page = await openPage();
    const name = 'x\u202egnp.exe"><img src=x onerror=alert(1)>.png';
    await page.paste([picture(name)]);
    expect(page.box.querySelector(".att-name")!.textContent).toBe('x\\u{202e}gnp.exe"><img src=x onerror=alert(1)>.png');
    expect(page.box.querySelectorAll(".composer img")).toHaveLength(1); // its thumbnail
    page.mock.options.attach!.put = () => ({ refused: "it is a <b>bad</b> \u202efile" });
    await page.paste([picture("a\u200bb.png")]);
    expect(page.notes()).toEqual(["a\\u{200b}b.png was not attached: it is a <b>bad</b> \\u{202e}file"]);
    expect(page.box.querySelector(".att-note b")).toBeNull();
  });

  it("the_model_note_shows_only_for_a_picture_and_a_model_without_pictures", async () => {
    const [blind, unknown, third] = MOCK_MODELS;
    page = await openPage({ attach: { entries }, models: [{ ...blind!, images: false }, unknown!, { ...third!, images: true }] });
    await page.click(".att-plus");
    await page.click(".att-item");
    await page.wait(120);
    await page.click(".att-hit");
    expect(page.notes()).toEqual([]);
    await page.paste([picture()]);
    expect(page.notes()).toEqual(["nemotron-3-ultra cannot see pictures: it gets their names, not what is in them. Change model"]);
    expect(page.box.querySelector<HTMLButtonElement>(".composer .send")!.disabled).toBe(false);
    for (const model of [unknown!.id, third!.id]) {
      await act(async () => void controller!.op({ type: "set_model", model, thinking: null, reasoning_budget: null }));
      await page.wait();
      expect(page.notes()).toEqual([]);
    }
  });

  it("the finder attaches files and keeps open, and a folder shows what the agent starts with", async () => {
    page = await openPage({
      attach: { entries, folders: { src: { path: "src", state: "known", files: 96, card: { files: 96, total: 3, entries: ["panel.rs", "main.rs", "tests/"], packages: [], connected: [{ path: "panel.rs", links: 62 }], documents: [], changed: [] } } } },
    });
    await page.click(".att-plus");
    await page.click(".att-item");
    await page.wait(120);
    const field = page.box.querySelector(".att-find input")!;
    await page.key({ key: "Enter" }, field);
    await page.key({ key: "ArrowDown" }, field);
    await page.key({ key: "Enter" }, field);
    expect(page.chips()).toEqual(["src/panel.rs 5 KB", "logs/build.log first 50 KB of 5.3 MB"]);
    expect([...page.box.querySelectorAll(".att-hit .att-2nd")].map((x) => x.textContent)).toEqual(["attached", "attached", "96 files"]);
    await page.key({ key: "Enter" }, field); // again: it comes off
    expect(page.chips()).toEqual(["src/panel.rs 5 KB"]);
    await page.key({ key: "ArrowDown" }, field);
    await page.key({ key: "Enter" }, field);
    await page.wait(60);
    expect(page.chips()).toEqual(["src/panel.rs 5 KB", "src/ 96 files · in the map"]);
    expect(page.box.querySelector(".att-card")!.textContent).toContain("Most connectedpanel.rs (62 links)");
    await page.key({ key: "Enter" });
    expect(page.ops().at(-1)).toEqual({ type: "user_input", text: "", attachments: [{ from: "path", path: "src/panel.rs" }, { from: "path", path: "src" }] });
  });

  it("a page's address is checked, attached, and offered when it is pasted alone", async () => {
    page = await openPage({ web: true });
    await page.type("/attach http://192.168.1.4/x");
    await page.key({ key: "Enter" });
    expect(page.notes()).toEqual(["192.168.1.4 is a private or local address. Haecceity does not fetch those."]);
    await page.paste([], "https://example.org/retry");
    await page.type("https://example.org/retry");
    await page.click(".att-offer .link");
    expect([page.chips(), page.editor().value]).toEqual([["example.org read when you send"], ""]);
    // A command of the engine takes nothing with it; the chip waits for the message.
    await page.type("/help");
    await page.key({ key: "Enter" });
    expect(page.ops().at(-1)).toMatchObject({ type: "command", name: "help" });
    expect(page.chips()).toHaveLength(1);
  });

  it("a refusal by the host leaves the chip to attach again, and a host without attachments shows no +", async () => {
    let busy = true;
    page = await openPage({ attach: { put: () => (busy ? { error: [-32010, "too many files in one minute; wait a moment and attach it again"] } : null) } });
    await page.paste([picture()]);
    expect(page.chips()).toEqual(["shot.png did not arrive"]);
    expect(page.notes()[0]).toContain("too many files in one minute");
    busy = false;
    await page.click(".att-again");
    expect(chipsOf(slot.getState().sessionId)[0]!.state).toBe("ready");
    await page.close();
    page = await openPage({ attach: undefined });
    await page.paste([picture()]);
    expect([page.chips().length, page.box.querySelector(".att-plus")]).toEqual([0, null]);
  });

  it("the first bytes say what a file is, not its name", () => {
    expect(["\x89PNG\r\n\x1a\n", "\xff\xd8\xff\xe0", "GIF89a", "RIFF\0\0\0\0WEBPVP8 ", "%PDF-1.7", "MZ\0", "fn main"].map(sniff)).toEqual(["image/png", "image/jpeg", "image/gif", "image/webp", "pdf", "binary", "text"]);
  });
});
