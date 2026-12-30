// SB10: the folder chooser of a page in a browser (SIDEBAR.md §6.2, §8.4, R13, R22), on the pretend folders of the mock.
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { folderHost, GONE, HOSTILE, places, type FolderHost } from "../e2e/chooser-fixtures";
import type { PlacesListResult } from "../src/gen";
import { app } from "../src/state/app";
import { connection } from "../src/state/store";
import { FolderChooserHost, openChooser, type Choosing } from "../src/views/FolderChooser";

const hand = vi.hoisted(() => ({ real: true }));
vi.mock("../src/dialogs/gesture", async (load) => ({ ...(await load<typeof import("../src/dialogs/gesture")>()), trustedOk: (e: { isTrusted: boolean }) => hand.real || e.isTrusted }));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let root: Root;
let box: HTMLElement;
let opener: HTMLButtonElement;
let host: FolderHost;
const done = vi.fn();
const cancel = vi.fn();

const wait = (ms = 40) => act(async () => void (await new Promise((r) => setTimeout(r, ms))));
const $ = <T extends HTMLElement = HTMLElement>(selector: string) => box.querySelector<T>(selector)!;
const field = () => $<HTMLInputElement>("input");
const rows = () => [...box.querySelectorAll(".sb-dir")].map((r) => r.textContent);
const crumbs = () => [...box.querySelectorAll(".sb-crumbs button")].map((b) => b.textContent);
const says = () => $("#sb-says").textContent;
const none = () => (rows().length ? null : $(".sb-dirs-none p").textContent!.trim());
const go = () => $<HTMLButtonElement>(".ch-dlg-a .btn-primary");
const marked = () => $('[aria-selected="true"]')?.textContent ?? null;
const calls = (method: string) => host.asked.filter(([m]) => m === method).map(([, p]) => p);

async function open(over: Partial<Choosing> = {}, list: PlacesListResult = places(), hosted: Parameters<typeof folderHost>[1] = {}) {
  host = folderHost(list, { why: { "~/Desktop": "refused" }, ...hosted });
  opener.focus();
  await act(async () => openChooser({ client: host, places: list, browse: true, done, ...over }));
  await wait();
}
const key = async (name: string, on: Element = document.activeElement!, init: KeyboardEventInit = {}) => {
  await act(async () => void on.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true, cancelable: true, ...init })));
  await wait();
};
const type = async (text: string) => {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field(), text);
    field().dispatchEvent(new Event("input", { bubbles: true }));
  });
  await wait(90);
};
const press = async (what: Element) => {
  await act(async () => (what as HTMLElement).click());
  await wait();
};
const row = (name: string) => [...box.querySelectorAll(".sb-dir")].find((r) => r.querySelector("b")!.textContent === name)!;
const crumb = (name: string) => [...box.querySelectorAll(".sb-crumbs button")].find((r) => r.textContent === name)!;

beforeEach(async () => {
  hand.real = true;
  done.mockReset();
  cancel.mockReset();
  app.setState({ toasts: [] });
  connection.setState({ project: { root: "/Users/alice/.local/share/hae/no-project", name: "no-project" } });
  opener = document.body.appendChild(document.createElement("button"));
  box = document.body.appendChild(document.createElement("div"));
  await act(async () => {
    root = createRoot(box);
    root.render(<FolderChooserHost />);
  });
});
afterEach(async () => {
  if (box.querySelector(".ch-sheet")) await key("Escape", $(".ch-dlg-h"));
  await act(async () => root.unmount());
  box.remove();
  opener.remove();
});

describe("the folder chooser", () => {
  it("the folders with chats come first, then those of the home, which itself is no project", async () => {
    await open();
    expect($(".ch-dlg-h").textContent).toBe("Open a folder");
    expect(crumbs()).toEqual(["On marlin", "Home"]);
    expect(rows().slice(0, 6)).toEqual(["lighthouse~/code/lighthouse · 14 chats", "tide-api~/code/tide-api · 6 chats", "web~/work/web · 2 chats", "thesis~/Documents/thesis · 3 chats", "lighthouse-fix-141~/code/lighthouse-fix-141 · 1 chat", "Applications"]);
    expect([...box.querySelectorAll('[role="group"]')].map((g) => g.getAttribute("aria-label"))).toEqual(["Folders with chats already", "Home"]);
    expect(says()).toBe("Go into the folder you want. Your home folder itself is not a project.");
    expect(go().disabled).toBe(true);
    expect(document.activeElement).toBe(field());
    expect(field().getAttribute("aria-label")).toBe("Find a folder in Home");
    // A folder with chats opens at one press and has no arrow; any other is gone into.
    expect(row("lighthouse").querySelector(".sb-in")).toBeNull();
    await press(row("lighthouse"));
    expect(calls("places/open")).toEqual([{ path: "~/code/lighthouse" }]);
    expect(done).toHaveBeenCalledWith({ id: "0000000a", name: "lighthouse", path: "~/code/lighthouse" });
    expect($(".ch-sheet")).toBeNull();
  });

  it("letters_enter_enter_opens", async () => {
    await open();
    await press(row("code"));
    expect(crumbs()).toEqual(["On marlin", "Home", "code"]);
    await type("new");
    expect(rows()).toEqual(["new-thing"]);
    expect(marked()).toBe("new-thing");
    expect(field().getAttribute("aria-activedescendant")).toBe("sb-dir-0");
    expect(says()).toBe("Opens ~/code/new-thing as a project.");
    await key("Enter");
    expect(done).not.toHaveBeenCalled();
    expect(field().value).toBe("");
    expect(crumbs().at(-1)).toBe("new-thing");
    await key("Enter");
    expect(calls("places/open")).toEqual([{ path: "~/code/new-thing" }]);
    expect(done).toHaveBeenCalledTimes(1);
  });

  it("the button opens the marked row, and a project of the list is gone to", async () => {
    await open();
    await press(row("code"));
    expect(row("tamarind").textContent).toBe("tamarindin your list");
    await type("tama");
    expect(says()).toBe("~/code/tamarind is in your list already: this goes to it.");
    await press(go());
    expect(done).toHaveBeenCalledWith({ id: "00000001", name: "tamarind", path: "~/code/tamarind" });
  });

  it("the arrows go round, and mark a row without leaving the field", async () => {
    await open();
    await press(row("Documents"));
    await key("ArrowUp");
    expect(marked()).toBe("thesis");
    await key("ArrowDown");
    expect(marked()).toBe("field-notesin your list");
    expect(document.activeElement).toBe(field());
  });

  it("backspace_goes_one_folder_up", async () => {
    await open();
    await press(row("code"));
    await type("n");
    await key("Backspace"); // it takes the letter away, as in any field
    expect(crumbs().at(-1)).toBe("code");
    await type("");
    await key("Backspace");
    expect(crumbs()).toEqual(["On marlin", "Home"]);
    await key("Backspace");
    expect(crumbs()).toEqual(["On marlin"]);
    expect(rows()).toEqual(["Home", "Archive"]);
    await key("Backspace");
    expect(calls("folders/list").map((p) => p.path)).toEqual(["~", "~/code", "~", "/"]);
    // A disk stands right under the machine: its own folder above it (/Volumes) is no place to go.
    await press(row("Archive"));
    await press(row("scans"));
    expect(crumbs()).toEqual(["On marlin", "Archive", "scans"]);
    await press(crumb("Archive"));
    await key("Backspace");
    expect(crumbs()).toEqual(["On marlin"]);
  });

  it("the_sheet_keeps_the_focus, and gives it back", async () => {
    await open();
    const seen: (string | null)[] = [];
    for (let i = 0; i < 4; i++) {
      await key("Tab");
      seen.push(document.activeElement!.textContent || document.activeElement!.tagName);
    }
    expect(seen).toEqual(["Cancel", "On marlin", "Home", "INPUT"]); // the button is off in the home
    await key("Tab", document.activeElement!, { shiftKey: true });
    expect(document.activeElement!.textContent).toBe("Home");
    await key("Escape");
    expect($(".ch-sheet")).toBeNull();
    expect(document.activeElement).toBe(opener);
    expect(done).not.toHaveBeenCalled();
  });

  it("a_folder_name_is_shown_through_visible, and goes back as the disk has it", async () => {
    await open({}, places({ machine: "mar\u202elin" }));
    await press(row("Downloads"));
    await type("photos");
    expect($(".sb-choose").textContent).not.toContain("\u202e");
    expect(marked()).toBe("photos\\u{202e}gnp.exe");
    expect($('[aria-selected="true"]').title).toBe("~/Downloads/photos\\u{202e}gnp.exe");
    await key("Enter");
    expect(crumbs()).toEqual(["On mar\\u{202e}lin", "Home", "Downloads", "photos\\u{202e}gnp.exe"]);
    expect(none()).toBe("No folders in here.");
    await key("Enter");
    expect(calls("places/open")).toEqual([{ path: `~/Downloads/${HOSTILE}` }]);
  });

  it("of a cut list the engine finds the others", async () => {
    await open();
    await key("Backspace");
    await press(row("Archive"));
    await press(row("scans"));
    expect(rows()).toHaveLength(200);
    expect($(".sb-dirs").textContent).toContain("1,040 more. Type some letters to find one.");
    await type("1234");
    expect(calls("folders/list").at(-1)).toEqual({ path: "/Volumes/Archive/scans", text: "1234" });
    expect(rows()).toEqual(["scan-1234"]);
    await type("tamarindo");
    expect(none()).toBe("No folder in scans has “tamarindo” in its name.");
    expect(marked()).toBeNull();
    await key("Enter"); // letters that fit nothing open nothing
    expect(done).not.toHaveBeenCalled();
    // A whole list is narrowed here, with no request.
    await press(crumb("Archive"));
    const before = host.asked.length;
    await type("20 5");
    expect(rows()).toEqual(["2025"]);
    expect(host.asked).toHaveLength(before);
  });

  it("a folder too big to read whole says so", async () => {
    await open({}, places(), { many: true });
    expect($(".sb-dirs").textContent).toContain("Many more. Type some letters to find one.");
    await type("tamarindo");
    expect(none()).toContain("too many folders to look at all");
  });

  it("a look that is refused, a slow disk and one that waits say so, and cannot be opened", async () => {
    await open({}, places(), { why: { "~/Desktop": "refused", "/Volumes/Archive": "slow", "~/work": "wait" } });
    await press(row("Desktop"));
    expect(none()).toMatch(/^macOS does not let Haecceity look in here\. Allow it in System Settings/);
    expect(says()).toBe("~/Desktop cannot be opened.");
    expect(go().disabled).toBe(true);
    await key("Enter");
    expect(calls("places/open")).toEqual([]);
    connection.setState({ project: { root: "/home/alice/.local/share/hae/no-project", name: "no-project" } });
    await press(crumb("Desktop"));
    expect(none()).toBe("Your account on this machine may not look in here.");

    await press(crumb("On marlin"));
    await press(row("Archive"));
    expect(none()).toBe("Archive does not answer. Try again, or choose another folder.");
    delete host.why["/Volumes/Archive"];
    await press($(".sb-dirs-none button"));
    expect(rows()).toEqual(["2024", "2025", "scans"]);

    await press(crumb("On marlin"));
    await press(row("Home"));
    await press(row("work"));
    expect(none()).toBe("Looking into work…");
    expect(go().disabled).toBe(true);
    await press(crumb("Home")); // an answer that never comes holds nobody
    expect(rows().length).toBeGreaterThan(5);
  });

  it("a folder that went away in between says so, and the list is asked again", async () => {
    await open();
    await press(row("code"));
    host.tree["~/code"] = ["tamarind"];
    delete host.tree["~/code/new-thing"];
    await press(row("new-thing"));
    expect(crumbs().at(-1)).toBe("code");
    expect(rows()).toEqual(["tamarindin your list"]);
    expect($('[role="alert"]').textContent).toBe("That folder is not there any more.");
    await type("t");
    expect($('[role="alert"]')).toBeNull();
  });

  it("what the engine refuses is said in its words, and the sheet stays", async () => {
    const said = { home: "That is your home folder. Chats with no folder already work from it.", keys: "Haecceity does not open this folder: it holds keys.", protected: "Haecceity keeps its own files there: it cannot be a project.", hidden: "~/code/new-thing cannot be opened.", gone: "That folder is not there any more." } as const;
    for (const [reason, words] of Object.entries(said)) {
      await open({}, places(), { refuse: { "~/code/new-thing": reason as keyof typeof said } });
      await press(row("code"));
      await press(row("new-thing"));
      await press(go());
      expect($('[role="alert"]').textContent).toBe(words);
      expect(crumbs().at(-1)).toBe(reason === "gone" ? "code" : "new-thing");
      await key("Escape");
    }
    expect(done).not.toHaveBeenCalled();
  });

  it("for a chat that moves the folder stays off the list, and Esc goes back to the move", async () => {
    await open({ move: true, cancel });
    await press(row("Documents"));
    await press(row("invoices"));
    expect(says()).toBe("The chat goes to ~/Documents/invoices.");
    expect(go().textContent).toBe("Choose this folder");
    await press(go());
    expect(calls("places/open")).toEqual([{ path: "~/Documents/invoices", off: true }]);
    expect(done).toHaveBeenCalledWith({ id: "0000000a", name: "invoices", path: "~/Documents/invoices" });
    await open({ move: true, cancel });
    await key("Escape");
    expect(cancel).toHaveBeenCalledTimes(1);
  });

  it("a gone folder: starts beside the old place, takes no project of the list, and is told where it is", async () => {
    const list = places({ projects: [...places().projects, GONE] });
    await open({ find: GONE }, list);
    expect($(".ch-dlg-h").textContent).toBe("Where is almanac now?");
    expect($(".ch-dlg-b p").textContent).toContain("It was at ~/code/almanac. Its chats go with it. Haecceity reads the folder again");
    expect(crumbs().at(-1)).toBe("code");
    await type("tama");
    expect(says()).toBe("That folder is a project of the list already.");
    expect(go().disabled).toBe(true);
    await press(crumb("Home"));
    expect(rows()[0]).toBe("Applications"); // the folders with chats are not the answer to this question
    await press(row("work"));
    await press(row("almanac"));
    expect(says()).toBe("Its chats go on in ~/work/almanac.");
    await press(go());
    expect(calls("places/found")).toEqual([{ id: GONE.id, path: "~/work/almanac" }]);
    expect(app.getState().toasts.map((t) => t.text)).toEqual(["Its chats now work in ~/work/almanac."]);
    expect(done).toHaveBeenCalledWith({ id: GONE.id, name: "almanac", path: "~/work/almanac" });
  });

  it("a gone folder whose parents are gone too starts at the nearest one that is there", async () => {
    const lost = { ...GONE, path: "~/old/deep/almanac" };
    await open({ find: lost }, places({ projects: [lost] }));
    expect(crumbs()).toEqual(["On marlin", "Home"]);
    expect($('[role="alert"]')).toBeNull();
    await key("Escape");
    const far = { ...GONE, path: "/Volumes/Old/almanac" }; // a disk that is not there: up to the machine
    await open({ find: far }, places({ projects: [far] }));
    expect(crumbs()).toEqual(["On marlin"]);
  });

  it("with folders.browse off it offers the folders with chats and asks for no other", async () => {
    await open({ browse: false }, places({ machine: "heron" }));
    expect($(".ch-dlg-b").textContent).toContain("On heron, folders are opened in its terminal: start hae once in a folder, and it stands here.");
    expect(field()).toBeNull();
    expect(go()).toBeNull();
    expect(host.asked).toEqual([]);
    await press($(".sb-pick button"));
    expect(calls("places/open")).toEqual([{ path: "~/code/lighthouse" }]);
    // Switched off while the page is open: the answer says so.
    await open({}, places(), { why: { "~": "off" } });
    expect(field()).toBeNull();
    expect(box.querySelectorAll(".sb-pick button")).toHaveLength(5);
  });

  it("a script's click or key opens nothing, and a second press sends nothing more", async () => {
    await open();
    hand.real = false;
    await press(row("lighthouse"));
    expect(calls("places/open")).toEqual([]);
    hand.real = true;
    const r = row("lighthouse") as HTMLElement;
    await act(async () => (r.click(), r.click()));
    await wait();
    expect(calls("places/open")).toHaveLength(1);
  });

  it("an answer of a folder left behind draws nothing", async () => {
    const slow: (() => void)[] = [];
    await open();
    const ask = host.request;
    host.request = async <T,>(m: string, p?: unknown) => {
      const r = await ask<T>(m, p);
      if ((p as { path?: string }).path === "~/work") await new Promise<void>((go) => slow.push(go));
      return r;
    };
    await press(row("work"));
    await press(crumb("Home"));
    slow.forEach((go) => go());
    await wait();
    expect(crumbs()).toEqual(["On marlin", "Home"]);
  });
});
