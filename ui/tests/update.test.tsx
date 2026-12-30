// UP2 (UPDATE.md §5.4, §8): the sidebar's line, the question and what an update comes to, in the desktop app's window.
// A browser's page is in about.test.tsx and at the end here.
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

const held = vi.hoisted(() => {
  const h = { ipc: (_: string) => {} };
  (globalThis as { ipc?: unknown }).ipc = { postMessage: (m: string) => h.ipc(m) };
  return h;
});
// jsdom's clicks are a script's: a test says when a person's hand is there.
const hand = vi.hoisted(() => ({ real: true }));
vi.mock("../src/dialogs/gesture", async (load) => ({ ...(await load<typeof import("../src/dialogs/gesture")>()), trustedOk: () => hand.real }));

import { AppWindow } from "../e2e/app-window";
import { aboutOptions, UPDATES } from "../e2e/about-fixtures";
import type { MockWireOptions } from "../e2e/mock-wire";
import type { UpdateInfo } from "../src/gen/UpdateInfo";
import { chatSheet } from "../src/dialogs/ChatSheets";
import { PAGE_BUILD } from "../src/pages/settings/About";
import { controller, start } from "../src/start";
import { app } from "../src/state/app";
import { draftKey } from "../src/state/attach";
import { openPage } from "../src/state/dialogs";
import { emptySlot } from "../src/state/slot";
import { connection, slot } from "../src/state/store";
import { App } from "../src/views/App";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let win: AppWindow;
let root: Root;
let box: HTMLDivElement;
const until = async (what: string, done: () => unknown) => {
  const by = Date.now() + 3000;
  while (!done()) {
    if (Date.now() > by) throw new Error(`no ${what}: ${box.textContent}`);
    await act(() => new Promise((r) => setTimeout(r, 10)));
  }
};
const line = () => box.querySelector(".update-line")?.textContent ?? null;
const buttons = (name: string) => [...box.querySelectorAll("button")].filter((b) => b.textContent?.trim() === name);
const frame = () => act(() => new Promise((r) => setTimeout(r, 40))); // a store tells its readers once a frame
const press = async (name: string) => {
  await act(async () => buttons(name)[0]!.click());
  await frame();
};
const starts = () => win.lines.filter((l) => l.includes('"update/start"')).map((l) => JSON.parse(l).params);

let offer: UpdateInfo | undefined;
async function open(update?: UpdateInfo, updateStart?: MockWireOptions["updateStart"]): Promise<void> {
  offer = update;
  win = new AppWindow(() => aboutOptions(PAGE_BUILD, offer, updateStart));
  held.ipc = (m) => win.ipc(m);
  vi.stubGlobal("fetch", async (url: string) => {
    if (url === "/start") return new Response(null, { status: win.start() });
    const { status, headers, body } = await win.rx();
    return new Response(body, { status, headers });
  });
  await act(async () => root.render(<App />));
  void start({ location: { hash: "", search: "", pathname: "/", host: "app" }, history: { replaceState: () => {} }, fetch: globalThis.fetch });
  await until("the chat", () => connection.getState().status === "ready");
  await frame();
}
/** The engine starts again and says this. */
async function again(update?: UpdateInfo): Promise<void> {
  offer = update;
  win.end();
  await until("the end", () => buttons("Start again").length);
  await press("Start again");
  await until("the chat", () => connection.getState().status === "ready");
  await frame();
}
async function yes(): Promise<void> {
  await press("Update");
  await press("Update and open again");
}

beforeEach(() => {
  hand.real = true;
  localStorage.clear();
  sessionStorage.clear();
  slot.setState(emptySlot);
  connection.setState({ status: "connecting", message: undefined, retry: undefined, end: undefined, shellUnread: undefined, project: undefined });
  app.setState({ toasts: [], sessions: [], panel: null, update: null, updateTell: false });
  chatSheet.setState({ sheet: null });
  openPage(null);
  box = document.createElement("div");
  document.body.append(box);
  root = createRoot(box);
});
afterEach(async () => {
  controller?.stop();
  await act(async () => root.unmount());
  box.remove();
  vi.unstubAllGlobals();
});

it("the_line_shows_only_a_checked_version", async () => {
  await open(UPDATES.new);
  expect(line()).toBe("0.3.3 is outUpdateWhat changed");
  const link = box.querySelector<HTMLAnchorElement>(".update-line a")!;
  expect([link.href, link.target, link.rel]).toEqual(["https://github.com/rpribau/Haecceity/releases/tag/v0.3.3", "_blank", "noopener noreferrer"]);
  // Not three numbers: no version, so no line, no link and no word of it.
  for (const latest of [null, "", "0.3", "v0.3.3", "0.3.3-rc.1", "00.3.3", "0.3.3\n", "0.3.3/../../evil", "<b>9</b>\u202e", `1.0.${"9".repeat(40)}`, 3]) {
    await again({ latest: latest as string, install: true, tell: false });
    expect(line(), String(latest)).toBeNull();
    expect(app.getState().update).toEqual({ state: "none" });
  }
  await again(); // an engine that does not look: an older one, or the check is off
  expect(line()).toBeNull();
});

it("no_button_when_the_engine_cannot_install", async () => {
  await open(UPDATES["from source"]);
  expect(line()).toBe("0.3.3 is outWhat changed");
  expect(buttons("Update")).toHaveLength(0);
  await act(async () => openPage("settings", "about"));
  await until("the section", () => box.querySelector(".about-updates")?.textContent?.includes("Update it the way you installed it."));
  expect(buttons("Update")).toHaveLength(0);
});

it("a_failed_update_is_not_shown_as_installed", async () => {
  const said = "error: the checksum of hae\u202e does not match";
  await open(UPDATES.new, { end: { ok: false, version: "0.3.3", lines: [said] } });
  await yes();
  await until("the end", () => line()?.startsWith("Not updated."));
  expect(line()).toBe("Not updated. Run hae update in a terminal to see why.");
  expect(box.textContent).not.toContain("is installed");
  expect(win.opens).toEqual([]); // the window is not told to open again
  await act(async () => openPage("settings", "about"));
  await until("the lines", () => box.querySelector(".about-lines"));
  expect(box.querySelector(".about-lines")!.textContent).toBe("error: the checksum of hae\\u{202e} does not match");
});

it("the question comes first, and only its yes from a person's hand updates", async () => {
  await open(UPDATES.new, { end: { ok: true, version: "0.3.4", lines: [] } });
  await press("Update");
  const dialog = box.querySelector('[role="dialog"]')!;
  expect(dialog.querySelector("h2")!.textContent).toBe("Update Haecceity to 0.3.3?");
  expect(dialog.textContent).toContain("Then Haecceity closes and opens again with the same folders. Your chats are kept.");
  expect(dialog.textContent).not.toMatch(/turn|typing/);
  await press("Not now");
  expect(box.querySelector('[role="dialog"]')).toBeNull();
  await press("Update");
  hand.real = false;
  await press("Update and open again");
  expect(starts()).toEqual([]);
  hand.real = true;
  await press("Update and open again");
  expect(starts()).toEqual([{}]); // no version and no address goes to the engine
  // The version is the one the engine installed.
  await until("the end", () => line() === "0.3.4 is installed. Quit and open Haecceity to use it.");
  expect(win.opens).toEqual(["u"]);
});

it("a turn that runs and a message being typed are named in the one question, and the window is told", async () => {
  await open(UPDATES.new, { end: { ok: true, version: "0.3.3", lines: [] } });
  await act(async () => slot.setState({ busy: true }));
  await frame();
  sessionStorage.setItem(draftKey("ses_a"), "half a message");
  await press("Update");
  const said = box.querySelector('[role="dialog"]')!.textContent;
  expect(said).toContain(`A turn is running in ${connection.getState().project!.name}. It stops when Haecceity opens again.`);
  expect(said).toContain("The message you are typing is not kept.");
  await press("Update and open again");
  await until("the end", () => win.opens.length);
  expect(win.opens).toEqual(["utold"]);
});

it.each([
  ["up_to_date", null],
  ["could_not_check", "Could not check for a new version. Try again later.Update"],
  ["restart", "Haecceity was already updated. Quit it and open it again."],
  ["running", "Updating to 0.3.3…"], // asked again until the other program is done
  ["not_a_person", "Not updated. Run hae update in a terminal to see why."],
] as const)("refused: %s", async (refuse, words) => {
  await open(UPDATES.new, { refuse });
  await yes();
  await act(() => new Promise((r) => setTimeout(r, 60)));
  expect(line()).toBe(words);
  expect(win.opens).toEqual([]);
});

it("an engine that ends during the update did not update", async () => {
  await open(UPDATES.new);
  await yes();
  await until("the update", () => line() === "Updating to 0.3.3…");
  await act(async () => win.end());
  await until("the end", () => line()?.startsWith("Not updated."));
});

it("the sentence of the first start stays until OK, and stands before the version", async () => {
  await open({ ...UPDATES.new, tell: true });
  expect(line()).toContain("Once a day Haecceity asks GitHub whether a new version is out.");
  expect(line()).not.toContain("0.3.3");
  await press("OK");
  expect(line()).toContain("0.3.3 is out");
});
