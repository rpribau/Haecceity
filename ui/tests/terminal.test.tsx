// TM4: the terminals in the page (TERMINAL-PANE.md §6, §11.3, §12.2). The words, what a paste may carry, which links
// open, what a terminal's document may say, the sixteen colours, and what the page owes the host: input in the order it
// was typed, output counted once it is drawn. The document itself runs in a real browser (e2e/terminal.spec.ts,
// real-terminal.spec.ts); here its messages are sent by hand.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { TerminalAttachResult, TerminalRow } from "../src/gen";
import { allowedWhileBusy, classify, withPageCommands } from "../src/commands";
import { app } from "../src/state/app";
import { Dock } from "../src/terminal/Dock";
import { bytesOf, colours, heard, readMessage, webAddress, type ToFrame } from "../src/terminal/frame";
import { clean, head } from "../src/terminal/paste";
import { close, connected, disconnected, notified, serverStopped, start, terminals, toggle } from "../src/terminal/state";
import { TermSheetHost } from "../src/terminal/Sheets";
import { fill, W } from "../src/terminal/words";
import { ClosedError, RpcError, type WireClient } from "../src/wire/client";
import { INFO } from "../e2e/terminal-fixtures";
import { MOCK_COMMANDS } from "../e2e/mock-wire";
import "./render-helpers";

describe("the words", () => {
  it("are the approved mock's, to the letter", () => {
    // The approved terminal mock's `words` block, copied verbatim into terminal-words.txt (TERMINAL-PANE.md §6.6): the
    // test reads only what is in ui/. When the mock's words change, copy the block again.
    const mock = readFileSync(join(process.cwd(), "tests/terminal-words.txt"), "utf8");
    // The page's own: where the mock has the number written out, or no such state.
    const own = new Set<string>([W.expired, W.ended, W.offByYou, W.selected, W.sendWhyOne, W.piece, W.putLong, W.putBusy, W.putGone]);
    const all = Object.values(W).flatMap((w) => (typeof w === "string" ? [w] : [...w]));
    for (const text of all) if (!own.has(text)) expect(mock, text).toContain(JSON.stringify(text));
    expect(mock).toContain(fill(W.expired, { n: 15 }));
  });

  it("fill what is given and leave the rest", () => {
    expect(fill("{a} and {b}", { a: 1 })).toBe("1 and {b}");
    expect(fill("{a}", { a: "$& {b}" })).toBe("$& {b}");
  });
});

describe("a paste", () => {
  it("keeps tab and line ends and loses every other control character", () => {
    expect(clean("a\tb\r\nc\nd")).toBe("a\tb\r\nc\nd");
    // the end of a bracketed paste, then a command
    expect(clean("x\u001b[201~\rrm -rf ~\r")).toBe("x[201~\rrm -rf ~\r");
    const all = Array.from({ length: 0xa0 }, (_, i) => String.fromCharCode(i)).join("");
    expect([...clean(all)].filter((c) => c < " " || (c >= "\u007f" && c <= "\u009f"))).toEqual(["\t", "\n", "\r"]);
    expect(clean("é ü 漢 🦀")).toBe("é ü 漢 🦀");
  });

  it("is cut for the wire between characters", () => {
    for (const text of ["abcdef", "ééé", "a漢漢", "🦀🦀", "", "a\ud800b"]) {
      for (let max = 4; max < 14; max++) {
        let rest = text;
        const pieces: string[] = [];
        while (rest) {
          const piece = head(rest, max);
          expect(piece.length, `${text} ${max}`).toBeGreaterThan(0);
          expect(new TextEncoder().encode(piece).length).toBeLessThanOrEqual(max);
          pieces.push(piece);
          rest = rest.slice(piece.length);
        }
        expect(pieces.join("")).toBe(text.replace("\ud800", "\ufffd"));
      }
    }
  });
});

describe("a link", () => {
  it("opens for http and https only, at the address the browser reads", () => {
    expect(webAddress("https://example.com/a?b#c")).toBe("https://example.com/a?b#c");
    expect(webAddress("http://EXAMPLE.com")).toBe("http://example.com/");
    // another alphabet's letters are not hidden
    expect(webAddress("https://аpple.com/")).toBe("https://xn--pple-43d.com/");
    for (const bad of ["file:///etc/passwd", "javascript:alert(1)", "data:text/html,x", "ssh://a", "vscode://x", "/relative", "example.com", "", "https://"]) expect(webAddress(bad), bad).toBeNull();
  });
});

describe("a terminal's document", () => {
  it("is heard only from its own window and origin", () => {
    const from = {} as Window;
    expect(heard({ source: from, origin: location.origin }, from)).toBe(true);
    expect(heard({ source: {} as Window, origin: location.origin }, from)).toBe(false);
    expect(heard({ source: from, origin: "http://evil.example" }, from)).toBe(false);
    expect(heard({ source: null, origin: location.origin }, null)).toBe(false);
  });

  it("says only the messages of the design, each field checked", () => {
    expect(readMessage({ type: "size", cols: 80, rows: 24, more: 1 })).toEqual({ type: "size", cols: 80, rows: 24 });
    expect(readMessage({ type: "input", data: "ls\r" })).toEqual({ type: "input", data: "ls\r" });
    expect(readMessage({ type: "drawn", bytes: 0 })).toEqual({ type: "drawn", bytes: 0 });
    expect(readMessage({ type: "key", combo: "shift+f6" })).toEqual({ type: "key", combo: "shift+f6" });
    const bad: unknown[] = [
      null, "input", 3, [], {}, { type: "paste", text: "x" }, { type: "input", data: 3 }, { type: "input" }, { type: "size", cols: 0, rows: 3 }, { type: "size", cols: 2.5, rows: 3 },
      { type: "ready", cols: "80", rows: 24 }, { type: "drawn", bytes: -1 }, { type: "drawn", bytes: Infinity }, { type: "selection", text: "x", top: NaN, bottom: 1 }, { type: "link", url: {} },
      { type: "key", combo: "ctrl+k" }, { type: "constructor" },
    ];
    for (const m of bad) expect(readMessage(m), JSON.stringify(m)).toBeNull();
  });

  it("base64 is counted in bytes", () => {
    for (const n of [0, 1, 2, 3, 4, 100]) expect(bytesOf(Buffer.alloc(n).toString("base64"))).toBe(n);
  });
});

describe("the sixteen colours", () => {
  const css = readFileSync(join(process.cwd(), "src/theme.css"), "utf8");
  const block = (head: string) => new Map([...css.slice(css.indexOf(head)).split("\n}")[0]!.matchAll(/(--[\w-]+):\s*(#[0-9a-f]{6})/g)].map((m) => [m[1]!, m[2]!]));
  const light = block(":root {");
  const dark = new Map([...light, ...block(':root[data-theme="dark"] {')]);
  const lum = (hex: string) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((x) => (x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4)).reduce((n, x, i) => n + x * [0.2126, 0.7152, 0.0722][i]!, 0);
  it.each([["light", light], ["dark", dark]] as const)("read at 4.5:1 or more on the terminal's ground (%s)", (name, tokens) => {
    const { background, cursorAccent: _, selectionBackground, ...inks } = colours((t) => tokens.get(t)!, name === "dark");
    expect(Object.keys(inks)).toHaveLength(18);
    for (const [k, v] of Object.entries(inks)) {
      expect(v, k).toMatch(/^#[0-9a-f]{6}$/);
      const [a, b] = [lum(v), lum(background)].sort((x, y) => y - x) as [number, number];
      expect((a + 0.05) / (b + 0.05), k).toBeGreaterThanOrEqual(4.5);
    }
    expect(selectionBackground).toMatch(/^#[0-9a-f]{6}$/);
  });
});

describe("/terminal", () => {
  it("is the page's and never the engine's, unless the person made one", () => {
    expect(classify("/terminal", MOCK_COMMANDS)).toEqual({ kind: "web", name: "terminal", args: "" });
    const listed = withPageCommands(MOCK_COMMANDS, { attach: false, terminal: true });
    expect(listed.filter((c) => c.name === "terminal")).toHaveLength(1);
    expect(classify("/terminal x", listed)).toEqual({ kind: "web", name: "terminal", args: "x" });
    expect(allowedWhileBusy(classify("/terminal", listed), listed)).toBe(true);
    const own = MOCK_COMMANDS.concat({ ...MOCK_COMMANDS.at(-1)!, name: "terminal" });
    expect(classify("/terminal", withPageCommands(own, { attach: false, terminal: true }))).toMatchObject({ kind: "op", op: { type: "run_command", name: "terminal" } });
    expect(withPageCommands(MOCK_COMMANDS, { attach: false, terminal: false })).toEqual(MOCK_COMMANDS);
  });
});

// ── The page and the host ──

const row = (n: number, over: Partial<TerminalRow> = {}): TerminalRow => ({ id: `t${n}`, name: `Terminal ${n}`, shell: "zsh", cols: 80, rows: 24, created_ms: n, ...over });
const b64 = (text: string) => Buffer.from(text).toString("base64");
type Handler = (params: Record<string, unknown>) => unknown;
let host: Record<string, Handler>;
let calls: [string, Record<string, unknown>][];
let root: HTMLElement;
let drawnBy: Root;
const client = {
  request: async (method: string, params: Record<string, unknown>) => {
    calls.push([method, params]);
    const h = host[method];
    return h ? h(params) : {};
  },
} as unknown as WireClient;
const refuse = (reason: string, more = {}) => () => {
  throw new RpcError(-32009, reason, { reason, ...more });
};
const of = (method: string) => calls.filter(([m]) => m === method).map(([, p]) => p);
/** Lets the store tell React, and timers of up to `ms` run. */
const settle = (ms = 40) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)));
const frames = () => [...root.querySelectorAll("iframe")];
const told = new Map<Window, ToFrame[]>();
const say = async (frame: HTMLIFrameElement, data: unknown, origin = location.origin) => {
  window.dispatchEvent(new MessageEvent("message", { data, origin, source: frame.contentWindow }));
  await settle();
};
const ready = async (frame: HTMLIFrameElement) => {
  const got: ToFrame[] = [];
  told.set(frame.contentWindow!, got);
  frame.contentWindow!.postMessage = ((m: ToFrame) => void got.push(m)) as Window["postMessage"];
  await say(frame, { type: "ready", cols: 90, rows: 20 });
  return got;
};
const button = (name: string | RegExp) => [...root.querySelectorAll("button")].find((b) => (typeof name === "string" ? (b.getAttribute("aria-label") ?? b.textContent) === name : name.test(b.textContent ?? "")))!;

beforeEach(async () => {
  vi.useFakeTimers();
  localStorage.setItem("hae.terminal.seen", "1");
  calls = [];
  host = {
    "terminal/list": () => ({ terminals: [] }),
    "terminal/open": () => ({ terminal: row(1) }),
    "terminal/attach": (p) => ({ terminal: row(Number(String(p.id).slice(1))), replay: b64("before"), cut: false }) satisfies TerminalAttachResult,
  };
  root = document.body.appendChild(document.createElement("div"));
  drawnBy = createRoot(root);
  await act(async () =>
    drawnBy.render(
      <>
        <Dock offline={false} onCombo={() => {}} />
        <TermSheetHost />
      </>,
    ),
  );
});
afterEach(async () => {
  await connected(null, client);
  await settle();
  // Its listener goes with it, or every dock of the tests before hears the next one's messages.
  await act(async () => drawnBy.unmount());
  root.remove();
  app.setState({ toasts: [] });
  localStorage.clear();
  vi.useRealTimers();
});
const opened = async () => {
  await connected(INFO, client);
  await toggle();
  await settle();
  return frames()[0]!;
};

describe("typing", () => {
  it("goes in the order it was typed, one write at a time, and waits when the host is full", async () => {
    let refusals = 2;
    host["terminal/write"] = () => (refusals-- > 0 ? refuse("busy")() : {});
    const frame = await opened();
    await ready(frame);
    window.dispatchEvent(new MessageEvent("message", { data: { type: "input", data: "a" }, origin: location.origin, source: frame.contentWindow }));
    window.dispatchEvent(new MessageEvent("message", { data: { type: "input", data: "b" }, origin: location.origin, source: frame.contentWindow }));
    await settle(400);
    const got = of("terminal/write").map((p) => p.data);
    // the refused ones were asked again, nothing was lost or turned round
    expect(got.at(-1)).toBe("ab");
    expect(got).toHaveLength(3);
  });

  it("from another window, another origin or into an ended terminal goes nowhere", async () => {
    const frame = await opened();
    await ready(frame);
    await say(frame, { type: "input", data: "x" }, "http://evil.example");
    window.dispatchEvent(new MessageEvent("message", { data: { type: "input", data: "x" }, origin: location.origin, source: window }));
    notified("terminal/exit", { id: "t1", exit: { reason: "exited", code: 1 } });
    await say(frame, { type: "input", data: "x" });
    expect(of("terminal/write")).toEqual([]);
    expect(root.querySelector(".tm-foot")!.textContent).toContain("This terminal ended (exit 1).");
  });

  it("into a lost connection is dropped, not kept for the next one", async () => {
    host["terminal/write"] = () => {
      throw new ClosedError();
    };
    const frame = await opened();
    await ready(frame);
    await say(frame, { type: "input", data: "rm x\r" });
    disconnected();
    host["terminal/write"] = () => ({});
    host["terminal/list"] = () => ({ terminals: [row(1)] });
    calls = [];
    await connected(INFO, client);
    await settle(300);
    expect(of("terminal/write")).toEqual([]);
  });
});

describe("output", () => {
  it("waits for the document, is counted once drawn, and a replay is not counted", async () => {
    host["terminal/list"] = () => ({ terminals: [row(1)] });
    await connected(INFO, client);
    notified("terminal/output", { id: "t1", data: b64("12345") });
    await settle();
    const got = await ready(frames()[0]!);
    expect(got.filter((m) => m.type === "write" || m.type === "reset")).toEqual([{ type: "reset" }, { type: "write", data: b64("before"), replay: true }, { type: "write", data: b64("12345") }]);
    await say(frames()[0]!, { type: "drawn", bytes: 6 });
    await settle(100);
    expect(of("terminal/ack")).toEqual([]);
    await say(frames()[0]!, { type: "drawn", bytes: 5 });
    await settle(100);
    expect(of("terminal/ack")).toEqual([{ id: "t1", bytes: 5 }]);
  });

  it("acknowledges a flood at once, and again when the host refused", async () => {
    let n = 0;
    host["terminal/ack"] = () => {
      if (n++ === 0) throw new RpcError(-32010, "too many requests");
      return {};
    };
    const frame = await opened();
    await ready(frame);
    window.dispatchEvent(new MessageEvent("message", { data: { type: "drawn", bytes: 300_000 }, origin: location.origin, source: frame.contentWindow }));
    expect(of("terminal/ack")).toEqual([{ id: "t1", bytes: 300_000 }]);
    await settle(300);
    expect(of("terminal/ack")).toEqual([{ id: "t1", bytes: 300_000 }, { id: "t1", bytes: 300_000 }]);
  });

  it("marks a tab that is not in front, but not for the redraw after an attach", async () => {
    host["terminal/list"] = () => ({ terminals: [row(1), row(2)] });
    await connected(INFO, client);
    notified("terminal/output", { id: "t2", data: b64("redraw") });
    expect(terminals.getState().tabs.map((t) => t.dot)).toEqual([false, false]);
    await settle(1500);
    notified("terminal/output", { id: "t1", data: b64("x") });
    notified("terminal/output", { id: "t2", data: b64("x") });
    await settle();
    expect(terminals.getState().tabs.map((t) => t.dot)).toEqual([false, true]);
    expect(root.querySelectorAll('[role="tab"]')[1]!.textContent).toContain("new output");
  });
});

describe("the size", () => {
  it("is told at most every 100 ms, the last one always", async () => {
    const frame = await opened();
    await ready(frame);
    await settle(200);
    calls = [];
    for (let cols = 91; cols <= 100; cols++) window.dispatchEvent(new MessageEvent("message", { data: { type: "size", cols, rows: 20 }, origin: location.origin, source: frame.contentWindow }));
    await settle(150);
    expect(of("terminal/resize")).toEqual([{ id: "t1", cols: 100, rows: 20 }]);
  });
});

describe("opening", () => {
  it("asks the first time in a browser, and only then", async () => {
    localStorage.clear();
    await connected(INFO, client);
    await toggle();
    await settle();
    expect(calls.map(([m]) => m)).toEqual(["terminal/list"]);
    expect(root.querySelector('[role="dialog"]')!.textContent).toContain("starting in ~/work/tamarind. It is yours alone");
    await act(async () => button(W.open).click());
    await settle();
    expect(of("terminal/open")).toHaveLength(1);
    expect(localStorage.getItem("hae.terminal.seen")).toBe("1");
  });

  it("asks where to start when the project's git settings start a program", async () => {
    host["terminal/open"] = (p) => (p.folder ? { terminal: row(1) } : refuse("ask_folder", { names: ["core.fsmonitor\u202e"] })());
    await connected(INFO, client);
    await toggle();
    await settle();
    const ask = root.querySelector('[role="dialog"]')!;
    expect(ask.textContent).toContain("This project's git settings or hooks start a program (core.fsmonitor\\u{202e}).");
    expect(terminals.getState().open).toBe(false);
    await act(async () => button(W.home).click());
    await settle();
    expect(of("terminal/open").at(-1)).toMatchObject({ folder: "home" });
    expect(terminals.getState().open).toBe(true);
  });

  it("says why a shell did not start, and tries again in its place", async () => {
    host["terminal/open"] = () => {
      throw new RpcError(-32009, "no shell found", { reason: "not_started" });
    };
    await connected(INFO, client);
    await start();
    await settle();
    expect(root.querySelector(".tm-foot")!.textContent).toContain("The terminal did not start: no shell found.");
    expect(frames()).toHaveLength(0);
    host["terminal/open"] = () => ({ terminal: row(1) });
    await act(async () => button(W.fresh).click());
    await settle();
    expect(terminals.getState().tabs).toHaveLength(1);
    expect(frames()).toHaveLength(1);
  });

  it("stops at the host's number", async () => {
    host["terminal/list"] = () => ({ terminals: Array.from({ length: 8 }, (_, i) => row(i + 1)) });
    await connected(INFO, client);
    await start();
    await settle();
    expect(of("terminal/open")).toEqual([]);
    expect(app.getState().toasts.map((t) => t.text)).toEqual(["8 terminals are open. Close one to open another."]);
  });

  it("offers nothing where the host offers none", async () => {
    await connected(null, client);
    await toggle();
    await start();
    expect(calls).toEqual([]);
    expect(terminals.getState().open).toBe(false);
  });
});

describe("closing and losing", () => {
  it("asks first when a program runs", async () => {
    await opened();
    host["terminal/list"] = () => ({ terminals: [row(1, { busy: true })] });
    await close(terminals.getState().front);
    await settle();
    expect(of("terminal/close")).toEqual([]);
    expect(root.querySelector('[role="dialog"]')!.textContent).toContain("Close this terminal?A program is still running in it.");
    await act(async () => button(W.closeIt).click());
    await settle();
    expect(of("terminal/close")).toEqual([{ id: "t1" }]);
    expect(terminals.getState()).toMatchObject({ tabs: [], open: false });
  });

  it("after a reconnect takes back its own, says which ended, and leaves another page's", async () => {
    host["terminal/list"] = () => ({ terminals: [row(1), row(2), row(3, { elsewhere: true })] });
    const first = connected(INFO, client);
    await settle(500);
    await first;
    expect(terminals.getState().tabs.map((t) => t.elsewhere)).toEqual([false, false, true]);
    disconnected();
    calls = [];
    host["terminal/list"] = () => ({ terminals: [row(1), row(3, { elsewhere: true })] });
    await connected(INFO, client);
    await settle();
    expect(of("terminal/attach").map((p) => p.id)).toEqual(["t1"]);
    expect(terminals.getState().tabs.map((t) => t.end?.kind)).toEqual([undefined, "lost", undefined]);
  });

  it("keeps the last text, greyed and without buttons, when the server stopped", async () => {
    const got = await ready(await opened());
    serverStopped();
    await settle();
    expect(got.at(-1)).toEqual({ type: "over", grey: true });
    const foot = root.querySelector(".tm-foot")!;
    expect(foot.textContent).toBe(W.stopped);
    expect(foot.querySelector("button")).toBeNull();
  });

  it("shows the line of another page's terminal and takes it on demand", async () => {
    await ready(await opened());
    notified("terminal/detached", { id: "t1" });
    await settle();
    expect(frames()).toHaveLength(0);
    expect(root.querySelector(".tm-away")!.textContent).toContain(W.elsewhere);
    await act(async () => button(W.show).click());
    await settle();
    expect(of("terminal/attach")).toHaveLength(1);
    expect(frames()).toHaveLength(1);
  });
});
