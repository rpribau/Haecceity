// SB7: the pool of the page in the desktop app (SIDEBAR.md §2.3, §2.4, §7.3): a client a place over one channel.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const held = vi.hoisted(() => {
  const h = { ipc: (_: string) => {} };
  // Before the page's modules load: they look once.
  Object.assign(globalThis, { ipc: { postMessage: (m: string) => h.ipc(m) }, haePlaces: true });
  return h;
});

import { PlacesWindow, type PlacesHost } from "../e2e/places-host";
import { places, stateOfChat, takePicked, works } from "../src/state/places";
import { connection, slot } from "../src/state/store";
import { controller, start } from "../src/start";
import { openPage, pages } from "../src/state/dialogs";
import { terminals } from "../src/terminal/state";
import { readWord } from "../src/wire/places";
import { HARBOUR, reset, TAMARIND, threePlaces, toasts, until } from "./places-helpers";

const [T, H] = [TAMARIND!, HARBOUR!];
let win: PlacesWindow;
let host: PlacesHost;

async function open(search = "", h = threePlaces(), before = (_: PlacesWindow) => {}): Promise<void> {
  host = h;
  win = new PlacesWindow(host);
  held.ipc = (m) => win.ipc(m);
  vi.stubGlobal("fetch", async (url: string) => {
    if (url === "/rx") {
      const { status, headers, body } = await win.rx();
      return new Response(body, { status, headers });
    }
    return new Response(null, { status: win.start(new URL(url, "http://x").searchParams.get("p")!) });
  });
  before(win);
  await start({ location: { hash: "", search, pathname: "/", host: "app" }, history: { replaceState: () => {} }, fetch: globalThis.fetch });
}
const ready = () => connection.getState().status === "ready";
const now = () => win.runs.at(-1);
const sent = (place: string, method: string) => host.lines.filter((l) => l.place === place).map((l) => JSON.parse(l.line)).filter((m) => m.method === method);

beforeEach(reset);
afterEach(async () => {
  controller?.stop();
  win.close(); // its request for lines ends with it
  await new Promise((r) => setTimeout(r, 10));
  vi.unstubAllGlobals();
  Object.assign(globalThis, { haePlaces: true });
});

describe("a client a place", () => {
  it("opens on a new chat with no folder, and wakes no project", async () => {
    await open();
    expect(ready()).toBe(true);
    expect(places.getState()).toMatchObject({ many: true, noFolder: true, shown: "-" });
    expect(connection.getState().project).toBeUndefined();
    expect(places.getState().list!.projects.map((p) => p.id)).toEqual([T, H]);
    expect([...host.engines.keys()]).toEqual(["-"]);
    expect(win.verbs.filter((v) => v[0] === "o")).toEqual([`o${slot.getState().sessionId}`]);
  });

  it("a_line_reaches_the_client_of_its_place_only", async () => {
    await open();
    await controller!.openChat("ses_tam");
    // Both engines call their first slot `s1`: neither the lines nor what the page sends may mix.
    expect(slot.getState().slot).toBe(`${T}:s1`);
    expect(slot.getState().sessionId).toBe("ses_tam");
    const event = (text: string) => JSON.stringify({ jsonrpc: "2.0", method: "session/event", params: { slot: "s1", seq: 900, event: { type: "error", message: text } } });
    win.raw(`-\t${event("of the home")}`, `${H}\t${event("of harbour")}`, `nonsense\t${event("of nobody")}`, event("of no place"), `${T}\t${event("of tamarind")}`);
    await until("the event", () => JSON.stringify(slot.getState().blocks).includes("of tamarind"));
    expect(JSON.stringify(slot.getState().blocks)).not.toMatch(/of (the home|harbour|nobody|no place)/);
    await controller!.op({ type: "user_input", text: "for tamarind" });
    expect(sent(T, "session/op").at(-1).params).toMatchObject({ slot: "s1", op: { text: "for tamarind" } });
    expect(sent("-", "session/op")).toEqual([]);
    // What was meant for a chat of another place is not sent at all.
    await expect(controller!.client!.request("session/op", { slot: "s1", op: { type: "interrupt" } })).rejects.toThrow("another project");
    expect(sent(T, "session/op")).toHaveLength(1);
  });

  it("a_change_of_place_detaches_and_keeps_the_turn", async () => {
    await open();
    await controller!.openChat("ses_tam");
    await controller!.op({ type: "user_input", text: "go on" });
    await until("a turn", () => slot.getState().busy && now()?.turns === 1);
    host.say(T, "ses_tam", "running");
    openPage("settings");
    await controller!.openChat("ses_har");
    expect(slot.getState()).toMatchObject({ slot: `${H}:s1`, sessionId: "ses_har", busy: false });
    expect(pages.getState().page).toBe("chat");
    await until("the detach", () => sent(T, "session/detach").length);
    expect(sent(T, "session/detach")[0].params).toEqual({ slot: "s1" });
    expect(sent(T, "session/op").some((m) => m.params.op.type === "interrupt")).toBe(false);
    // It works on, the window hears where, and the row says so.
    await until("what runs", () => now()?.turns === 1 && now()?.places?.includes(T));
    expect(now()).toEqual({ turns: 1, terminals: 0, waiting: false, places: [T] });
    expect(works(places.getState(), T)).toBe(true);
    host.say(T, "ses_tam", "waiting");
    await until("an ask", () => now()?.waiting);
    expect(stateOfChat(places.getState(), T, "ses_tam")).toBe("waiting");
    // Back: the same slot, with the turn in it.
    await controller!.openChat("ses_tam");
    expect(slot.getState()).toMatchObject({ slot: `${T}:s1`, busy: true });
    host.say(T, "ses_tam");
    host.engines.get(T)!.endTurn("s1");
    await until("the end", () => now()?.turns === 0);
    expect(now()!.places).toEqual([]);
    expect(host.lines.filter((l) => JSON.parse(l.line).method === "initialize").map((l) => l.place)).toEqual(["-", T, H]);
  });

  it("a_stopped_place_does_not_stop_the_others", async () => {
    await open();
    await controller!.openChat("ses_tam");
    await controller!.openChat("ses_har");
    // Behind: the chat on screen goes on.
    win.end(T, { end: "stopped", detail: "last words" });
    await until("it is known", () => places.getState().live[T]?.state === "stopped");
    expect(places.getState().live[T]!.detail).toBe("last words");
    expect(ready()).toBe(true);
    await controller!.op({ type: "user_input", text: "still here" });
    await until("the turn", () => slot.getState().busy);
    // A click shows it stopped, and starts nothing.
    const lines = sent(T, "initialize").length;
    await controller!.openChat("ses_tam");
    expect(connection.getState()).toMatchObject({ status: "stopped", end: { end: "stopped", detail: "last words" }, project: { name: "tamarind" } });
    expect(slot.getState().slot).toBe("");
    expect([host.starts, sent(T, "initialize").length]).toEqual([[], lines]);
    // Another one can be opened all the same.
    await controller!.openChat("ses_har");
    expect(ready()).toBe(true);
    await controller!.openChat("ses_tam");
    await controller!.startAgain();
    expect(host.starts).toEqual([T]);
    expect(ready()).toBe(true);
    expect(slot.getState()).toMatchObject({ slot: `${T}:s1`, sessionId: "ses_tam" });
    expect(toasts()).toEqual([]);
  });

  it("the home engine's end is the page's; the projects' engines go on and come back with it", async () => {
    await open();
    await controller!.openChat("ses_tam");
    win.end("-");
    await until("the end", () => connection.getState().status === "stopped");
    host.engines.get(T)!.emit("s1", { type: "error", message: "said meanwhile" } as never);
    await until("its line", () => JSON.stringify(slot.getState().blocks).includes("said meanwhile"));
    await controller!.startAgain();
    expect([host.starts, ready(), slot.getState().sessionId]).toEqual([["-"], true, "ses_tam"]);
    expect(sent(T, "initialize")).toHaveLength(1);
  });

  it("a place that slept wakes for the chat on screen, which is not mixed up with another window's", async () => {
    await open();
    await controller!.openChat("ses_tam");
    const before = host.engines.get(T);
    win.end(T, { end: "asleep" });
    await until("it woke", () => host.engines.get(T) !== before && ready() && slot.getState().sessionId === "ses_tam");
    expect(sent(T, "session/attach")).toEqual([]);
    expect(host.starts).toEqual([]);
  });

  it("a fifth project and one of another version are said, and the chat on screen stays", async () => {
    await open();
    await controller!.openChat("ses_tam");
    host.refuse[H] = { end: "full" };
    await controller!.openChat("ses_har");
    expect(toasts().at(-1)).toContain("Four projects are working, and that is the most at once.");
    host.refuse[H] = { end: "version" };
    await controller!.newChat(H);
    // R22: the name is the disk's.
    expect(toasts().at(-1)).toBe("Haecceity was updated. Start it again to open har\\u{202e}bour.");
    expect(ready()).toBe(true);
    expect(slot.getState().sessionId).toBe("ses_tam");
    expect(places.getState().shown).toBe(T);
  });

  it("the page names a chat's engine for a rename, and wakes it", async () => {
    await open();
    await controller!.renameChat("ses_har", "Coast");
    expect(sent(H, "session/rename")[0].params).toEqual({ id: "ses_har", title: "Coast" });
    expect(slot.getState().slot).toBe("s1");
    expect(places.getState().shown).toBe("-");
  });

  it("a live terminal of a place behind counts until it exits, and the dock is the place's", async () => {
    await open();
    await controller!.openChat("ses_tam");
    terminals.setState({ tabs: [{ key: 1, id: "t9", name: "zsh", shell: "zsh", dot: false, cut: false, elsewhere: false, busy: false, end: null }] });
    await controller!.openChat("ses_har");
    expect(terminals.getState().tabs).toEqual([]);
    expect(controller!.running().terminals).toBe(1);
    win.raw(`${T}\t${JSON.stringify({ jsonrpc: "2.0", method: "terminal/exit", params: { id: "t9", exit: { reason: "exited" } } })}`);
    await until("its end", () => now()?.terminals === 0);
  });
});

describe("the window's words", () => {
  it("a picked folder opens a new chat in it; a refused one is said", async () => {
    await open();
    controller!.openFolder();
    win.word({ picked: { id: H, name: "harbour", path: "~/code/harbour" }, for: "open" });
    await until("the project", () => places.getState().shown === H && ready());
    expect(slot.getState().blocks).toEqual([]);
    win.word({ picked: { why: "keys" }, for: "open" });
    await until("the words", () => toasts().includes("Haecceity does not open this folder: it holds keys."));
    controller!.chooseForMove();
    win.word({ picked: { id: T, name: "tamarind", path: "~/code/tamarind" }, for: "move" });
    await until("it is kept for the sheet", () => places.getState().picked);
    expect(places.getState().shown).toBe(H);
    expect(takePicked()).toEqual({ for: "move", place: { id: T, name: "tamarind", path: "~/code/tamarind" } });
    controller!.findFolder(T);
    expect(win.verbs.filter((v) => v[0] === "p")).toEqual(["p", "pm", `pf${T}`]);
  });

  it("a start in a folder opens there, and not on a chat with no folder first", async () => {
    await open("", threePlaces(), (w) => w.word({ go: T }));
    await until("the project", () => places.getState().shown === T && ready());
    expect(sent(T, "session/open")).toHaveLength(1);
  });

  it("a chat of another window is brought forward there", async () => {
    await open();
    win.word({ elsewhere: ["ses_tam", "../etc", 7] });
    await until("it is known", () => places.getState().elsewhere.length);
    expect(places.getState().elsewhere).toEqual(["ses_tam"]);
    await controller!.openChat("ses_tam");
    expect(win.verbs).toContain("fses_tam");
    expect(places.getState().shown).toBe("-");
  });

  it("a word that is none is dropped", () => {
    for (const bad of ["", "null", "[]", "{", '{"go":"/etc"}', '{"go":"3FA9C1D2"}', '{"place":"x","end":"full"}', '{"place":"-","end":"other"}', '{"picked":{"id":"../x"},"for":"open"}', '{"picked":{"why":"home"},"for":"steal"}'])
      expect(readWord(bad), bad).toBeNull();
  });
});

describe("a chat that moves", () => {
  it("is closed there and opened in the project, once", async () => {
    await open("?session=ses_loose");
    expect(slot.getState().sessionId).toBe("ses_loose");
    await controller!.moveChat("ses_loose", T);
    expect(places.getState().shown).toBe(T);
    expect(slot.getState()).toMatchObject({ slot: `${T}:s1`, sessionId: "ses_loose" });
    expect(sent("-", "session/open")).toHaveLength(1);
    expect(toasts()).toEqual([]);
  });

  it("stays when it is refused", async () => {
    await open("?session=ses_loose");
    host.fail["session/move"] = [-32009, "a turn runs", { reason: "running" }];
    await expect(controller!.moveChat("ses_loose", T)).rejects.toThrow("a turn runs");
    expect(slot.getState()).toMatchObject({ slot: "s1", sessionId: "ses_loose" });
  });
});

describe("one place, as before", () => {
  it("a home engine that has no list yet, and a window that names no places, change nothing", async () => {
    const h = threePlaces();
    h.fail["places/list"] = [-32601, "not built yet"];
    await open("", h);
    expect(places.getState()).toMatchObject({ many: false, noFolder: true, list: null });
    expect(ready()).toBe(true);
    expect(toasts()).toEqual([]);
    await until("what runs", now);
    expect(now()).toEqual({ turns: 0, terminals: 0, waiting: false });
    controller?.stop();

    Object.assign(globalThis, { haePlaces: undefined });
    const said: string[] = [];
    held.ipc = (m) => void said.push(m);
    void start({ location: { hash: "", search: "", pathname: "/", host: "app" }, history: { replaceState: () => {} }, fetch: (() => new Promise(() => {})) as never });
    await until("the first line", () => said.some((m) => m.startsWith('w{"jsonrpc"')));
  });
});
