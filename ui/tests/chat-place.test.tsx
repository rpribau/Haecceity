// SB9 (SIDEBAR.md §8.2, §8.3): the place of the chat on screen in jsdom, over several mock engines behind `hae serve`:
// the box's label and modes, the empty chat, the asks of a chat with no folder, the move, forgetting, a gone folder.
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { bashAsk, planAsk, waitingOn } from "../e2e/ask-fixtures";
import { MOCK_DEFAULTS } from "../e2e/mock-wire";
import { PlacesHost, placesSockets, type PlaceFixture } from "../e2e/places-host";
import { askSummary } from "../src/dialogs/Cards";
import { openPlaceSheet } from "../src/dialogs/PlaceSheets";
import type { AgentEvent, Message, PermissionRequest, Snapshot } from "../src/gen";
import { leftRows } from "../src/render/Rewind";
import { controller, start } from "../src/start";
import { openPage } from "../src/state/dialogs";
import { home, tilde } from "../src/state/home";
import { places } from "../src/state/places";
import { emptySlot, fromSnapshot, reduce, startupLine, type Block } from "../src/state/slot";
import { connection, slot } from "../src/state/store";
import { App } from "../src/views/App";
import { modesHere } from "../src/views/Composer";
import { PlaceHeader } from "../src/views/Header";
import { connected, start as openTerminal, terminals } from "../src/terminal/state";
import { HARBOUR, reset, TAMARIND, toasts } from "./places-helpers";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
const hand = vi.hoisted(() => ({ real: true }));
vi.mock("../src/dialogs/gesture", async (load) => ({ ...(await load<typeof import("../src/dialogs/gesture")>()), trustedOk: (e: { isTrusted: boolean }) => hand.real || e.isTrusted }));

const [T, H] = [TAMARIND!, HARBOUR!];
const EVIL = "har\u202ebour <b>x</b>";
const HOME = "/Users/alice";
const chat = (id: string, said: string) => ({ id, title: said, updated_ms: 1, history: [{ role: "user", content: said }] }) as never;

let host: PlacesHost;
let box: HTMLDivElement;
let root: Root | null = null;
const wait = (ms = 60) => act(async () => void (await new Promise((r) => setTimeout(r, ms))));

async function open({ search = "", script = [] as AgentEvent[], snapshot = {} as Partial<Snapshot>, tamarind = {} as Partial<PlaceFixture>, more = [] as PlaceFixture[] } = {}) {
  host = new PlacesHost([
    { id: "-", sessions: [chat("ses_loose", "sort \u202e the invoices")], options: { snapshot, script, replies: { pwd: { text: "", data: { project_root: null, cwd: HOME } } } } },
    { id: T, name: "tamarind", path: "~/code/tamarind", sessions: [chat("ses_tam", "fix the parser")], options: { knowledge: true, chats: {} }, ...tamarind },
    { id: H, name: EVIL, path: `~/code/${EVIL}`, sessions: [chat("ses_har", "draw the map")] },
    ...more,
  ]);
  const { factory } = placesSockets(host);
  await act(async () => {
    root = createRoot(box);
    root.render(<App />);
  });
  await act(async () => {
    await start({
      location: { hash: `#pair=${MOCK_DEFAULTS.secret}`, pathname: "/", search, host: "127.0.0.1:53817" },
      history: { replaceState: () => {} },
      fetch: (async () => new Response(JSON.stringify({ token: MOCK_DEFAULTS.token }))) as unknown as typeof fetch,
      socket: factory,
    });
  });
  await wait(120);
}

beforeEach(() => {
  reset();
  home.setState({ path: null });
  hand.real = true;
  box = document.createElement("div");
  document.body.append(box);
});
afterEach(async () => {
  controller?.stop();
  act(() => root?.unmount());
  root = null;
  box.remove();
});

const all = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)];
const one = (selector: string) => document.querySelector<HTMLElement>(selector);
const button = (words: string, inside = "body") => all(`${inside} button`).find((b) => b.textContent!.includes(words)) as HTMLButtonElement | undefined;
const press = async (words: string, inside?: string) => {
  expect(button(words, inside), words).toBeTruthy();
  await act(async () => button(words, inside)!.click());
  await wait();
};
const editor = () => one('textarea[aria-label="Message"]') as HTMLTextAreaElement;
const sent = (place: string, method: string) => host.lines.filter((l) => l.place === place).map((l) => JSON.parse(l.line)).filter((m) => m.method === method);
const label = () => one(".composer .sb-place");
const dialog = () => one('[role="dialog"]');

it("a chat with no folder says its place, what it may do and only its two modes", async () => {
  await open();
  expect(label()!.title).toBe("This chat works from your home folder");
  expect(label()!.querySelector('[aria-hidden="true"]:not(svg)')!.textContent).toBe("~");
  const empty = one(".empty-ready")!.textContent!;
  expect(empty).toContain("Your home folder");
  expect(empty).toContain("The agent asks before it opens a folder, changes a file or runs a command.");
  expect(empty).toContain("Going back does not put files back here.");

  const shiftTab = async () => {
    await act(async () => void editor().dispatchEvent(new KeyboardEvent("keydown", { key: "Tab", shiftKey: true, bubbles: true, cancelable: true })));
    await wait();
    return slot.getState().mode;
  };
  expect([await shiftTab(), await shiftTab()]).toEqual(["plan", "manual"]);

  await act(async () => one(".mode-pick")!.click());
  await wait();
  const rows = all(".mode-menu button") as HTMLButtonElement[];
  expect(rows.map((b) => b.disabled)).toEqual([false, true, true, false]);
  expect(rows[1]!.textContent).toContain("Needs a project: edits run unasked; commands ask");
});

it("a chat of a project keeps every mode, and one project alone shows no label", async () => {
  expect(modesHere(true, false)).toEqual(["manual", "accept-edits", "auto", "yolo", "plan"]);
  expect(modesHere(true, true)).toEqual(["manual", "plan"]);
  await open({ search: "?session=ses_tam" });
  expect(label()!.title).toBe("This chat works in ~/code/tamarind");
  await act(async () => places.setState({ many: false, list: null }));
  await wait();
  expect(label()).toBeNull();
});

it("a_folder_name_is_shown_through_visible", async () => {
  await open({ search: "?session=ses_har" });
  const shown = () => {
    for (const el of all(".sb-place, .connection-banner, .band-title, .sb-pick, .ch-dlg, .sb-moved")) {
      expect(el.outerHTML).not.toMatch(/[\u202a-\u202e\u2066-\u2069]/);
      expect(el.querySelector("b b")).toBeNull();
    }
  };
  expect(label()!.textContent).toContain("har\\u{202e}bour <b>x</b>");
  shown();
  await act(async () => openPage("knowledge"));
  await wait();
  expect(one("main.place .band-title")!.textContent).toBe("Knowledge · har\\u{202e}bour <b>x</b>");
  shown();
  await act(async () => openPage(null));
  await act(async () => openPlaceSheet({ kind: "move", chat: "ses_loose", title: "sort \u202e the invoices", back: () => {} }));
  await wait();
  expect(dialog()!.textContent).toContain("Move “sort \\u{202e} the invoices” to a project");
  expect(dialog()!.querySelector(".sb-pick")!.textContent).toContain("har\\u{202e}bour");
  shown();
  await act(async () => slot.setState((s) => ({ ...s, blocks: fromSnapshot({ ...snap([]), moved: { after: 0, name: EVIL, path: `~/${EVIL}` } }).blocks })));
  await wait();
  expect(one(".sb-moved")!.textContent).toContain("Moved to har\\u{202e}bour <b>x</b>.");
  shown();
  // The banner of a gone folder, by the same list.
  await act(async () => places.setState((s) => ({ ...s, list: { ...s.list!, projects: s.list!.projects.map((p) => ({ ...p, gone: true })) } })));
  await wait();
  expect(one(".sb-gone")!.textContent).toContain("har\\u{202e}bour <b>x</b> is not there");
  shown();
});

// ── The asks ──
const folderAsk = (dir: string, metadata: Record<string, unknown> = {}): PermissionRequest => ({
  ...bashAsk,
  id: `f-${dir}-${String(metadata.once)}`,
  permission: "external_directory",
  patterns: [`${dir}/*`],
  always: metadata.once ? [] : [`${dir}/*`],
  metadata: { filepath: dir, parentDir: dir, ...metadata } as never,
});
const FOLDERS: [string, PermissionRequest, string, string, (string | null)[]][] = [
  ["a folder", folderAsk(`${HOME}/Documents/invoices`), "Look into this folder?", "~/Documents/invoices", [null]],
  ["the keys", folderAsk(`${HOME}/.ssh`, { once: "keys" }), "Look into the folder of your keys?", "~/.ssh", ["Asked every time: this folder is never open for a whole chat"]],
  ["the home, by list", folderAsk(HOME, { once: "home" }), "List your home folder?", "~", ["The names only, not what is inside the folders. Asked every time"]],
  ["a folder of keys", folderAsk("/Users", { once: "holds" }), "Look into this folder?", "/Users", ["Asked every time: your keys are under this folder"]],
  ["a name that is a pattern", folderAsk(`${HOME}/a*`, { once: "pattern" }), "Look into this folder?", "~/a*", ["Asked every time: its name has *, ? or \\ in it"]],
];
for (const [name, ask, title, folder, [once]] of FOLDERS) {
  it(`the ask for ${name} says what it opens`, async () => {
    await open({ script: waitingOn(ask, "list") });
    await wait();
    const card = one("section.ask")!;
    expect(card.querySelector("h2")!.textContent).toBe(title);
    expect(card.querySelector(".ask-cmd")!.textContent).toBe(folder);
    expect(!!button("for this chat", "section.ask")).toBe(!once);
    if (once) expect(card.textContent).toContain(once);
    else expect(button("for this chat", "section.ask")!.textContent).toBe(`Allow ${folder} for this chat`);
    expect(askSummary(ask)).toBe(`${title[0]!.toLowerCase()}${title.slice(1, -1)}: ${folder}`);
  });
}

it("the home asked for by another tool than list does not promise names only", async () => {
  await open({ script: waitingOn(folderAsk(HOME, { once: "home", filepath: `${HOME}/notes.md` }), "read") });
  await wait();
  const card = one("section.ask")!.textContent!;
  expect(card).toContain("Work in your home folder?");
  expect(card).toContain("For ~/notes.md");
  expect(card).not.toContain("The names only");
});

it("a folder that does not match what a yes opens is shown as the pattern itself", async () => {
  await open({ script: waitingOn({ ...folderAsk(`${HOME}/Documents`), always: [`${HOME}/*`] }, "read") });
  await wait();
  expect(one("section.ask .ask-cmd")!.textContent).toBe(`${HOME}/Documents/*`);
  expect(button("for this chat", "section.ask")!.textContent).toBe(`Allow ${HOME}/* for this chat`);
});

it("a command says the folder it runs in, and an edit that going back does not undo it", async () => {
  const at = (workdir: string) => ({ ...bashAsk, id: `c-${workdir}`, metadata: { ...(bashAsk.metadata as object), workdir, kept: false } as never });
  await open({ script: waitingOn(at(HOME)) });
  await wait();
  expect(one("section.ask")!.textContent).toContain("In ~, your home folder");
  expect(one("section.ask")!.textContent).toContain("Going back will not undo this: in a chat with no folder Haecceity keeps no copy of a file.");
  await act(async () => slot.setState((s) => ({ ...s, pending: [at(`${HOME}/Documents/invoices`)] })));
  await wait();
  expect(one("section.ask")!.textContent).toContain("In ~/Documents/invoices");
});

it("in a project the ask keeps its words, and says why it is asked every time", async () => {
  await open({ search: "?session=ses_tam" });
  await act(async () => slot.setState((s) => ({ ...s, pending: [folderAsk(`${HOME}/.ssh`, { once: "keys" })] })));
  await wait();
  const card = one("section.ask")!.textContent!;
  expect(card).toContain("Work outside the project?");
  expect(card).toContain(`${HOME}/.ssh/*`);
  expect(card).toContain("Asked every time: this folder is never open for a whole chat");
});

it("a plan with no folder starts in Manual, with nothing to choose", async () => {
  await open({ script: waitingOn(planAsk, "plan_exit") });
  await wait();
  expect(one("section.ask .ask-seg")).toBeNull();
  await press("Approve and start", "section.ask");
  expect(sent("-", "session/op").map((m) => m.params.op).filter((o) => o.type === "set_mode")).toEqual([{ type: "set_mode", mode: "manual", approve: planAsk.id }]);
});

it("~ stands for the home only where the engine named it", () => {
  expect(tilde("/Users/alice/x")).toBe("/Users/alice/x");
  expect([tilde(HOME, HOME), tilde(`${HOME}/x`, HOME), tilde(`${HOME}son/x`, HOME)]).toEqual(["~", "~/x", `${HOME}son/x`]);
});

// ── The lines of the chat ──
const snap = (history: Message[]): Snapshot => ({ seq: 1, slot: "s1", session_id: "ses_a", protocol: 5, settings: undefined as never, mode: "manual", busy: false, auto: false, history, turn: [], pending: [], trust: [], mcp: {}, todos: [] });
const kinds = (blocks: Block[]) => blocks.map((b) => (b.kind === "line" ? b.text : b.kind));

it("the line of a move stands after the messages the chat had, and stays when the chat is loaded again", () => {
  const history: Message[] = [
    { role: "user", content: "sort them" },
    { role: "assistant", content: "done" },
    { role: "user", content: "and now" },
  ];
  const line = "Moved to field-notes. From here on the agent works in ~/Documents/field-notes.";
  const moved = { after: 2, name: "field-notes", path: "~/Documents/field-notes" };
  const s = fromSnapshot({ ...snap(history), moved });
  expect(kinds(s.blocks)).toEqual(["user", "assistant", line, "user"]);
  expect(kinds(fromSnapshot({ ...snap(history.slice(0, 2)), moved }).blocks)).toEqual(["user", "assistant", line]);
  const again = (session_id: string) => reduce(s, { seq: 2, event: { type: "session_loaded", session_id, title: null, messages: history.slice(0, 1) } as never });
  expect(kinds(again("ses_a").blocks)).toEqual(["user", line]);
  expect(kinds(again("ses_b").blocks)).toEqual(["user"]);
});

it("a mode that needs a project is a notice of the start, not an error", () => {
  const text = "This chat has no folder, so it is in Manual: Accept edits and Auto need a project.";
  expect(startupLine(text)).toEqual({ tone: "info", text });
  expect(reduce(emptySlot, { seq: 1, event: { type: "error", message: text } }).blocks).toMatchObject([{ kind: "notice", startup: true, tone: "info", text }]);
});

it("going back says why it put no file back", () => {
  const left = [{ path: "a.md", why: "outside" as const }];
  expect(leftRows(left)[0]!.note).toBe("outside this project");
  places.setState((s) => ({ ...s, noFolder: true }));
  expect(leftRows(left)[0]!.note).toBe("this chat has no folder");
});

// ── The sheets ──
it("a chat moves to a project, and opens there", async () => {
  await open();
  const back = vi.fn();
  await act(async () => openPlaceSheet({ kind: "move", chat: "ses_loose", title: "invoices", back }));
  await wait();
  expect(document.activeElement!.tagName).toBe("H2");
  expect((button("Move", ".ch-dlg-a") as HTMLButtonElement).disabled).toBe(true);
  await press("tamarind", ".sb-pick");
  await press("Move", ".ch-dlg-a");
  expect(sent("-", "session/move").map((m) => m.params)).toEqual([{ session: "ses_loose", to: T }]);
  await wait(120);
  expect(dialog()).toBeNull();
  expect(slot.getState().sessionId).toBe("ses_loose");
  expect(places.getState()).toMatchObject({ shown: T, noFolder: false });
  expect(document.activeElement).toBe(editor());
  expect(back).not.toHaveBeenCalled();
});

it("a chat that runs does not move, and leaving the sheet goes back to its row", async () => {
  await open();
  host.fail["session/move"] = [-32009, "it runs", { reason: "running" }];
  const back = vi.fn();
  await act(async () => openPlaceSheet({ kind: "move", chat: "ses_loose", title: "invoices", back }));
  await wait();
  await press("tamarind", ".sb-pick");
  await press("Move", ".ch-dlg-a");
  expect(one(".ch-refuse")!.textContent).toBe("Stop it first");
  await act(async () => void one(".ch-dlg-h")!.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
  await wait();
  expect(dialog()).toBeNull();
  expect(back).toHaveBeenCalledTimes(1);
});

it("a script's click moves nothing", async () => {
  await open();
  hand.real = false;
  await act(async () => openPlaceSheet({ kind: "move", chat: "ses_loose", title: "invoices", back: () => {} }));
  await wait();
  await press("tamarind", ".sb-pick");
  await press("Move", ".ch-dlg-a");
  expect(sent("-", "session/move")).toEqual([]);
});

it("a folder picked for the move stands first, said to become a project; a refused one says why", async () => {
  await open();
  await act(async () => openPlaceSheet({ kind: "move", chat: "ses_loose", title: "invoices", back: () => {} }));
  await wait();
  await act(async () => places.setState({ picked: { for: "move", place: { id: "0000000a", name: "invoices", path: "~/Documents/invoices" } } }));
  await wait();
  const row = one('.sb-pick [aria-checked="true"]')!;
  expect(row.textContent).toBe("invoices~/Documents/invoices · becomes a project");
  expect(places.getState().picked).toBeNull();
  await act(async () => places.setState({ picked: { for: "move", why: "keys" } }));
  await wait();
  expect(one(".ch-refuse")!.textContent).toBe("Haecceity does not open this folder: it holds keys.");
  await press("Move", ".ch-dlg-a");
  expect(sent("-", "session/move")[0].params.to).toBe("0000000a");
});

it("with no project the sheet asks for a folder, and stands back while the page's chooser is open", async () => {
  await open();
  await act(async () => places.setState((s) => ({ ...s, list: { ...s.list!, projects: [] } })));
  await act(async () => openPlaceSheet({ kind: "move", chat: "ses_loose", title: "invoices", back: () => {} }));
  await wait();
  expect(dialog()!.textContent).toContain("There is no project yet. Open a folder first.");
  await press("Open a folder…", ".ch-dlg");
  expect(all('[role="dialog"]')).toHaveLength(1);
  expect(dialog()!.textContent).toContain("Choose this folder");
  await press("Cancel", ".ch-dlg");
  expect(dialog()!.textContent).toContain("Move “invoices” to a project");
  await press("Cancel", ".ch-dlg");
  expect(dialog()).toBeNull();
});

it("a chat of a sleeping project is forgotten by its own engine", async () => {
  await open({ tamarind: { sessions: [chat("ses_1", "fix the parser")] } });
  const back = vi.fn();
  await act(async () => openPlaceSheet({ kind: "forget", chat: "ses_1", title: "fix the parser", back }));
  await wait();
  expect(dialog()!.textContent).toContain("Deleted from this machine, not hidden. It cannot be undone.");
  expect(sent("-", "session/op").some((m) => String(m.params.op.args).includes("forget"))).toBe(false);
  await press("Forget this chat", ".ch-dlg-a");
  expect(sent(T, "session/op").map((m) => m.params.op.args)).toEqual(["forget ses_1", "forget ses_1 --yes"]);
  // The chats it asked from are let go, and the one on screen stayed.
  expect(sent(T, "session/detach")).toHaveLength(2);
  expect(dialog()).toBeNull();
  expect(places.getState().shown).toBe("-");
  expect(back).not.toHaveBeenCalled();
});

it("a chat with no folder is not forgotten yet, and the sheet says what to do", async () => {
  await open();
  const back = vi.fn();
  await act(async () => openPlaceSheet({ kind: "forget", chat: "ses_loose", title: "invoices", back }));
  await wait();
  expect(one(".ch-refuse")!.textContent).toBe("A chat with no folder cannot be forgotten yet. Move it to a project, and forget it there.");
  expect(sent("-", "session/op").some((m) => String(m.params.op.args).includes("forget"))).toBe(false);
  await press("Close", ".ch-dlg-a");
  expect(back).toHaveBeenCalledTimes(1);
});

// ── A gone folder ──
it("a chat whose folder is gone is read, and nothing is sent", async () => {
  await open({ search: "?session=ses_tam", tamarind: { gone: true, path: "~/code/almanac" } });
  expect(one(".sb-gone")!.textContent).toContain("The folder ~/code/almanac is not there. You can read this chat; to go on, say where the folder is now.");
  expect(editor().disabled).toBe(true);
  expect(editor().placeholder).toBe("The folder of this chat is not there");
  expect((one('.composer [aria-label="Send"]') as HTMLButtonElement).disabled).toBe(true);
  await press("Find the folder…", ".sb-gone");
  expect(dialog()!.textContent).toContain("Where is tamarind now?");
});

it("a page says whose it is", async () => {
  const title = async (words: string) => {
    await act(async () => root!.render(<PlaceHeader title={words} />));
    await wait();
    return one(".band-title")!.textContent;
  };
  root = createRoot(box);
  connection.setState({ project: { name: "tamarind", root: "/x" } });
  expect(await title("Settings")).toBe("Settings"); // one project alone: as before
  places.setState((s) => ({ ...s, many: true, shown: T }));
  expect(await title("Team")).toBe("Team · tamarind");
  expect(await title("Review")).toBe("Review");
  places.setState((s) => ({ ...s, noFolder: true, shown: "-" }));
  expect(await title("Settings")).toBe("Settings · your own");
  expect(await title("Knowledge")).toBe("Knowledge");
  expect(toasts()).toEqual([]);
});

it("a terminal asked for in a place that was left does not stand in the next one", async () => {
  localStorage.setItem("hae.terminal.seen", "1");
  const info = { folder: "~", max: 8 } as never;
  let answer = (_: unknown) => {};
  const asked: string[] = [];
  const client = (open: () => Promise<unknown>) => ({ request: (m: string) => (asked.push(m), m === "terminal/list" ? Promise.resolve({ terminals: [] }) : open()) }) as never;
  await connected(info, client(() => new Promise((r) => (answer = r))));
  await act(async () => void openTerminal());
  terminals.setState((s) => ({ ...s, sheet: null }));
  expect(asked).toContain("terminal/open");
  await connected(info, client(async () => ({})));
  await act(async () => answer({ terminal: { id: "t1", name: "zsh", shell: "zsh" } }));
  await wait();
  expect(terminals.getState().tabs).toEqual([]);
});
