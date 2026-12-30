// DA3: the page inside the desktop app (DESKTOP-APP.md §3): its stand-in for the socket, no pairing, what it tells the
// window, the engine's end and its return.
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const held = vi.hoisted(() => {
  const h = { ipc: (_: string) => {} };
  // Before the page's modules load: they look once.
  (globalThis as { ipc?: unknown }).ipc = { postMessage: (m: string) => h.ipc(m) };
  return h;
});

import { AppWindow } from "../e2e/app-window";
import type { MockWireOptions } from "../e2e/mock-wire";
import { aboutOptions, UPDATES } from "../e2e/about-fixtures";
import { DOCS, PAGE_BUILD, Running } from "../src/pages/settings/About";
import { sectionOf } from "../src/pages/settings/sections";
import { fillEditor } from "../src/state/attach";
import { emptySlot } from "../src/state/slot";
import { app } from "../src/state/app";
import { openPage } from "../src/state/dialogs";
import { changing, openChange } from "../src/state/queue";
import { connection, slot } from "../src/state/store";
import { controller, start } from "../src/start";
import { setTheme } from "../src/theme";
import { App } from "../src/views/App";
import { appSocket, installLine } from "../src/wire/app";
import { WireClient } from "../src/wire/client";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let win: AppWindow;
let root: Root;
let box: HTMLDivElement;

const until = async (what: string, done: () => unknown) => {
  const by = Date.now() + 3000;
  while (!done()) {
    if (Date.now() > by) throw new Error(`no ${what}: ${JSON.stringify(connection.getState())} ${box.textContent}`);
    await act(() => new Promise((r) => setTimeout(r, 10)));
  }
};
const now = () => win.runs.at(-1);

function inWindow(window: AppWindow): void {
  win = window;
  held.ipc = (m) => window.ipc(m);
  vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
    if (url === "/rx") {
      const { status, headers, body } = await window.rx();
      return new Response(body, { status, headers });
    }
    if (url === "/start" && init?.method === "POST") return new Response(null, { status: window.start() });
    throw new Error(`the page asked for ${url}`);
  });
}

async function open(window = new AppWindow(), { hash = "", search = "" } = {}): Promise<void> {
  inWindow(window);
  await act(async () => root.render(<App />));
  void start({
    location: { hash, search, pathname: "/", host: "app" },
    history: { replaceState: () => {} },
    fetch: globalThis.fetch,
  });
}
const button = (name: string) => [...box.querySelectorAll("button")].find((b) => b.textContent?.trim() === name || b.getAttribute("aria-label") === name);
const press = (name: string) => act(async () => button(name)!.click());
const banner = () => box.querySelector(".stage .connection-banner")?.textContent ?? "";

beforeEach(() => {
  localStorage.clear();
  sessionStorage.clear();
  slot.setState(emptySlot);
  connection.setState({ status: "connecting", message: undefined, retry: undefined, end: undefined, shellUnread: undefined, project: undefined });
  app.setState({ toasts: [], sessions: [], panel: null });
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

describe("the channel", () => {
  it("a_line_from_the_app_reaches_the_client_once_and_in_order", async () => {
    inWindow(new AppWindow());
    let after = 0;
    const client = await WireClient.open("", appSocket({ after: () => after++, unread: () => {} }));
    const got: number[] = [];
    client.onNotification((n) => got.push((n.params as { seq: number }).seq));
    const line = (seq: number) => JSON.stringify({ jsonrpc: "2.0", method: "session/event", params: { slot: "s1", seq, event: { type: "turn_started" } } });
    win.deliver(line(1), line(2));
    await until("the first answer", () => got.length === 2);
    for (let i = 3; i <= 40; i++) win.deliver(line(i));
    await until("every line", () => got.length === 40);
    expect(got).toEqual(Array.from({ length: 40 }, (_, i) => i + 1));
    expect(after).toBeGreaterThan(1); // more than one answer: the page asked again
    const closed = vi.fn();
    client.onClose(closed);
    // The lines before the end are not lost.
    win.deliver(line(41));
    win.end({ end: "stopped", detail: "why" });
    await until("the end", () => closed.mock.calls.length);
    expect(got.at(-1)).toBe(41);
    expect(closed.mock.calls[0]![0]).toMatchObject({ end: { end: "stopped", detail: "why" } });
  });

  it("the_app_never_writes_a_token", async () => {
    const wrote = vi.spyOn(Storage.prototype, "setItem");
    await open(new AppWindow(), { hash: "#pair=mock-pair-secret-0123456789" });
    await until("the chat", () => connection.getState().status === "ready");
    expect(wrote.mock.calls.map(([key]) => key).filter((key) => /token/i.test(key))).toEqual([]);
    expect(localStorage.getItem("hae.token")).toBeNull();
    const first = JSON.parse(win.lines[0]!);
    expect(first.method).toBe("initialize");
    expect(first.params).not.toHaveProperty("token");
    expect(win.lines.join("\n")).not.toContain("mock-pair-secret");
    wrote.mockRestore();
  });

  it("the window keeps the theme", async () => {
    inWindow(new AppWindow());
    setTheme("light");
    setTheme("system");
    expect(win.themes).toEqual(["light", "system"]);
  });
});

describe("what runs is told to the window", () => {
  it("at the start, at each change and never twice, also while no frame is drawn", async () => {
    await open();
    await until("the chat", () => connection.getState().status === "ready" && now());
    expect(win.runs).toEqual([{ turns: 0, terminals: 0, waiting: false }]);
    // A hidden window draws no frame (DA7): nothing of the page is drawn, and the window still hears.
    const [real, frames] = [requestAnimationFrame, [] as FrameRequestCallback[]];
    vi.stubGlobal("requestAnimationFrame", (draw: FrameRequestCallback) => frames.push(draw));
    win.mock.emit("s1", { type: "turn_started" });
    await until("a turn", () => now()?.turns === 1);
    win.mock.emit("s1", { type: "permission_requested", request: { id: "ask_1", session_id: "ses", permission: "bash", patterns: ["ls"], title: "ls", metadata: {}, always: [] } as never });
    await until("an ask", () => now()?.waiting);
    win.mock.emit("s1", { type: "permission_resolved", request_id: "ask_1", reply: { type: "once" } });
    win.mock.emit("s1", { type: "turn_finished", reason: { type: "completed" } });
    await until("the end", () => now()?.turns === 0);
    expect(now()).toEqual({ turns: 0, terminals: 0, waiting: false });
    const said = win.runs.map((r) => JSON.stringify(r));
    expect(said.every((r, i) => r !== said[i - 1])).toBe(true);
    // First the real one: a frame asked for while these run would be lost, and its store silent for good.
    vi.stubGlobal("requestAnimationFrame", real);
    await act(async () => frames.forEach((draw) => draw(0)));
  });

  it("a chat that works on behind another one counts until it is done", async () => {
    await open(new AppWindow(() => ({ attach: { hold: true } })));
    await until("the chat", () => connection.getState().status === "ready");
    await act(async () => void controller!.op({ type: "user_input", text: "go on" }));
    await until("a turn", () => now()?.turns === 1);
    await act(() => controller!.newChat());
    await until("the new chat", () => slot.getState().slot === "s2");
    expect(now()?.turns).toBe(1);
    await act(async () => void controller!.op({ type: "user_input", text: "and this" }));
    await until("two turns", () => now()?.turns === 2);
    win.mock.emit("s1", { type: "turn_finished", reason: { type: "completed" } });
    await until("one turn", () => now()?.turns === 1);
    await until("it is left", () => win.lines.some((l) => l.includes("session/detach") && l.includes('"s1"')));
    // The one on screen is the page's own again.
    expect(win.lines.some((l) => l.includes("session/detach") && l.includes('"s2"'))).toBe(false);
  });
});

describe("the engine's end", () => {
  it("is said in every place, starts again by a click only, and brings the chat back", async () => {
    const session = { id: "ses_old", title: "Retry budget", updated_ms: 1, history: [{ role: "user", content: "hello" }] } as never;
    await open(new AppWindow(() => ({ sessions: [session] })), { search: "?session=ses_old" });
    await until("the chat", () => connection.getState().status === "ready" && box.textContent?.includes("hello"));
    win.mock.emit("s1", { type: "turn_started" });
    win.mock.emit("s1", { type: "tool_call_started", call: { id: "c1", name: "bash", arguments: '{"command":"sleep 9"}' } });
    await until("a call", () => box.querySelector(".tool-running"));
    const lines = win.lines.length;
    win.end({ end: "stopped", detail: "last \u202ewords" });
    await until("the line", () => banner());
    expect(banner()).toContain("The engine stopped. Your chats are saved up to the last step.");
    expect(banner()).toContain("last \\u{202e}words");
    expect(box.textContent).not.toMatch(/hae serve|Reconnecting|lost/);
    expect(box.querySelector(".tool-running")).toBeNull();
    expect(box.querySelector(".tool-row")?.textContent).toMatch(/^Ransleep 9stopped(?! by you)/);
    expect(now()).toEqual({ turns: 0, terminals: 0, waiting: false });
    await act(async () => openPage("settings"));
    await until("the settings", () => box.querySelector("main.place"));
    expect(box.querySelector("main.place .connection-banner")?.textContent).toContain("The engine stopped.");
    await act(async () => openPage(null));
    // Nothing by itself.
    await act(() => new Promise((r) => setTimeout(r, 700)));
    expect(win.lines.length).toBe(lines);
    await press("Start again");
    await until("the chat again", () => connection.getState().status === "ready" && !banner());
    expect(slot.getState().sessionId).toBe("ses_old");
    expect(box.textContent).toContain("hello");
    expect(app.getState().toasts).toEqual([]);
    await until("what runs, said to the new engine's window", () => win.runs.length > 1 && now()?.turns === 0);
  });

  it("a chat that was never saved comes back empty, with what was written in the editor", async () => {
    await open();
    await until("the chat", () => slot.getState().sessionId);
    // The mock engine numbers its chats from 1 each time: the second one's name is not given again.
    await act(() => controller!.newChat());
    await until("a second chat", () => slot.getState().slot === "s2");
    const editor = () => box.querySelector("textarea")!.value;
    await act(async () => fillEditor({ text: "half a thought" }));
    await until("what was written", () => editor() === "half a thought");
    const before = slot.getState().sessionId;
    win.end();
    await until("the line", () => banner());
    await press("Start again");
    await until("the chat again", () => connection.getState().status === "ready");
    await until("another chat", () => slot.getState().sessionId !== before);
    await until("the draft", () => editor() === "half a thought");
    expect(app.getState().toasts).toEqual([]);
  });

  it("a waiting message comes back once, as it was being changed", async () => {
    await open(new AppWindow(() => ({ attach: { hold: true } })));
    await until("the chat", () => slot.getState().sessionId);
    await act(async () => void controller!.op({ type: "user_input", text: "go on" }));
    await until("a turn", () => slot.getState().busy);
    for (const text of ["first", "second"]) await act(async () => void controller!.op({ type: "user_input", text }));
    await until("two that wait", () => slot.getState().waiting.length === 2);
    const { slot: id, waiting } = slot.getState();
    await act(async () => openChange({ slot: id, seq: waiting[1]!.seq, text: "second, better", was: "second" }));
    win.end();
    const editor = () => box.querySelector("textarea.editor, form[aria-label=Composer] textarea") as HTMLTextAreaElement;
    await until("both in the editor", () => editor().value.includes("better") && editor().value.includes("first"));
    expect(editor().value.match(/second/g)).toHaveLength(1);
    expect(changing.getState().list).toEqual([]);
    expect(box.textContent).not.toContain("already started");
  });

  it("another version takes the place of the chat, with the install line", async () => {
    const window = new AppWindow();
    window.end({ end: "version", engine: "0.3.1", app: "0.3.2" });
    await open(window);
    await until("the words", () => box.textContent?.includes("Haecceity was updated."));
    expect(box.textContent).toContain("In a terminal, run hae update. Then quit Haecceity and open it again.If that does not help, run the install line again:");
    expect(box.querySelector(".install-line")?.textContent).toContain("main/install.sh | sh");
    expect(button("Copy the install line")).toBeTruthy();
    expect(button("Start again")).toBeUndefined();
  });

  it("the shell that did not answer is said on a new chat and on the set-up", async () => {
    const window = new AppWindow();
    window.shellUnread = true;
    await open(window);
    await until("the line", () => box.querySelector(".stage .shell-unread"));
    expect(box.querySelector(".shell-unread")!.textContent).toContain("Haecceity could not read your shell’s settings.");
    await act(async () => openPage("setup"));
    await until("the line there", () => box.querySelector("main.place .shell-unread"));
  });
});

describe("Settings › About in the app", () => {
  const about = async (options: () => MockWireOptions) => {
    await open(new AppWindow(options));
    await until("the chat", () => connection.getState().status === "ready");
    await act(async () => openPage("settings", "about"));
    await until("the section", () => box.querySelector("#set-about-updates .about-updates"));
    return box.querySelector<HTMLElement>(".sbody")!;
  };

  it("the Update button is here and in no browser, and only where the engine can update itself", async () => {
    const said = await about(() => aboutOptions(PAGE_BUILD, UPDATES.new));
    expect(said.textContent).toContain("0.3.3 is out. You have 0.3.2.");
    expect(button("Update")).toBeTruthy();
    expect(said.querySelector(".install-line")).toBeNull();
  });

  it("a copy that was built from source has no button, and says why", async () => {
    const said = await about(() => aboutOptions(PAGE_BUILD, UPDATES["from source"]));
    expect(button("Update")).toBeUndefined();
    expect(said.textContent).toContain("Update it the way you installed it.");
  });

  it("Documentation is a link of a new window, and the page asks the window for nothing", async () => {
    const said = await about(() => aboutOptions(PAGE_BUILD));
    const docs = said.querySelector<HTMLAnchorElement>("a")!;
    expect([docs.getAttribute("href"), docs.target]).toEqual([DOCS, "_blank"]);
    const told: string[] = [];
    held.ipc = (m) => void told.push(m);
    docs.addEventListener("click", (e) => e.preventDefault()); // jsdom opens nothing
    await act(async () => docs.click());
    expect(told.filter((m) => m[0] !== "w")).toEqual([]); // `w`: Settings still reads its lists from the engine
  });

  it("updated while it was open: by the build, and by the version that the window refused", async () => {
    const said = await about(() => aboutOptions("0123456789ab"));
    expect(said.textContent).toContain(`This page is of another build (${PAGE_BUILD}) than the Haecceity that runs (0123456789ab). Haecceity was updated. In a terminal, run hae update. Then quit Haecceity and open it again. If that does not help, run the install line again.`);
    await act(async () => {
      connection.setState({ status: "outdated", end: { end: "version", engine: "0.3.1", app: "0.3.2" } });
      root.render(<Running />);
    });
    expect(box.textContent).toContain("This window is 0.3.2 and its engine is 0.3.1.");
  });
});

describe("the words of the app", () => {
  it("the install line names a pre-release and nothing that is not a version", () => {
    expect(installLine("0.3.2", null)).toMatch(/install\.sh \| sh$/);
    expect(installLine("0.3.2-rc.2", "0.3.2-rc.10")).toMatch(/\| HAE_VERSION=0\.3\.2-rc\.10 sh$/);
    expect(installLine("0.3.2-rc.1", "0.3.2")).toMatch(/\| sh$/);
    expect(installLine("0.4.0-rc.1", "0.3.2")).toMatch(/HAE_VERSION=0\.4\.0-rc\.1 sh$/);
    for (const bad of ["1.0.0-a; rm -rf ~", "1.0.0-$(id)", "1.0.0-a\nid", "x"]) expect(installLine(bad, null)).toMatch(/\| sh$/);
  });

  it("no server, browser or pairing in the settings of the app", () => {
    expect(sectionOf("server").rows.map((r) => r.id)).toEqual(["export", "doctor"]);
    expect(sectionOf("appearance").lede).toBe("How this page looks. Kept on this computer.");
  });

  it("a chat's row never loads the page again", async () => {
    await open(new AppWindow(() => ({ sessions: [{ id: "ses_a", title: "Old one", updated_ms: 1, history: [] }] })));
    await until("the row", () => box.querySelector("a.session-row"));
    const event = new MouseEvent("click", { bubbles: true, cancelable: true, metaKey: true });
    await act(async () => void box.querySelector("a.session-row")!.dispatchEvent(event));
    expect(event.defaultPrevented).toBe(true);
    const middle = new MouseEvent("auxclick", { bubbles: true, cancelable: true, button: 1 });
    await act(async () => void box.querySelector("a.session-row")!.dispatchEvent(middle));
    expect(middle.defaultPrevented).toBe(true);
  });
});
