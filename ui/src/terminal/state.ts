// The terminals of this page (TERMINAL-PANE.md §6, §10, §11.3): the tabs, what each one's document is owed, and the
// calls to the host. A terminal's bytes pass through here to its document and are kept nowhere (R10): the host's
// replay and the emulator's own scrollback hold them. `localStorage` gets the dock's height and one flag.
import type { TerminalAttachResult, TerminalExit, TerminalFolder, TerminalInfo, TerminalListResult, TerminalOutputParams, TerminalRefusal, TerminalResult, TerminalRow } from "../gen";
import { toast } from "../state/app";
import { openPage, pages } from "../state/dialogs";
import { createStore } from "../state/store";
import { visible } from "../text/visible";
import { inApp } from "../wire/app";
import { ClosedError, RpcError, type WireClient } from "../wire/client";
import { bytesOf, colours, heard, readMessage, webAddress, type Combo, type ToFrame } from "./frame";
import { head } from "./paste";
import { fill, W } from "./words";

/** Why a tab's terminal takes no more typing. `lost`: not in the host's list any more. */
export type End = { kind: "exit"; exit: TerminalExit } | { kind: "failed"; reason: string } | { kind: "lost" } | { kind: "stopped" };

export interface Tab {
  key: number;
  /** The host's; null for one that never started. */
  id: string | null;
  name: string;
  shell: string;
  /** Output since it was last in front. */
  dot: boolean;
  /** The host dropped its oldest output. */
  cut: boolean;
  /** Another page shows it. */
  elsewhere: boolean;
  /** A program other than its shell is in front, as the host last said. */
  busy: boolean;
  end: End | null;
}

export type TermSheet = { kind: "first"; at?: number } | { kind: "folder"; names: string[]; at?: number } | { kind: "close"; key: number } | { kind: "link"; url: string } | { kind: "send"; name: string; text: string };

export interface TermState {
  /** What the host offers; null: no terminal anywhere in the page. */
  info: TerminalInfo | null;
  open: boolean;
  tabs: Tab[];
  /** The key of the tab in front. */
  front: number;
  sheet: TermSheet | null;
  menu: boolean;
  renaming: number | null;
  /** Text selected in the tab in front, and where its rows are (pixels of its document). */
  selection: { text: string; top: number; bottom: number } | null;
  /** Counts the times the focus must go into the terminal (Dock.tsx takes it there). */
  focus: number;
  /** The ring is for a person who came by key, until they type. */
  ring: boolean;
}

const EMPTY: TermState = { info: null, open: false, tabs: [], front: 0, sheet: null, menu: false, renaming: null, selection: null, focus: 0, ring: false };
export const terminals = createStore<TermState>(EMPTY);
const set = (update: Partial<TermState>) => terminals.setState(update);
const get = () => terminals.getState();
export const frontTab = (s: TermState): Tab | undefined => s.tabs.find((t) => t.key === s.front);

/** What a tab's document and the host are owed; not state, nothing draws it. */
interface Live {
  frame: HTMLIFrameElement | null;
  ready: boolean;
  /** For the document, until it is ready. */
  queue: ToFrame[];
  /** Bytes given to the document and not yet drawn; of them the first `skip` are not the host's to count. */
  undrawn: number;
  skip: number;
  /** Drawn and not yet acknowledged. */
  owed: number;
  acking?: ReturnType<typeof setTimeout>;
  typed: string;
  writing: boolean;
  size: Size;
  /** The size the host was last told. */
  told: Size;
  sizing?: ReturnType<typeof setTimeout>;
  sizedAt: number;
  /** Redrawing after an attach is no news. */
  quietUntil: number;
}
interface Size {
  cols: number;
  rows: number;
}

const ACK_AFTER_MS = 50;
/** Acknowledged at once from here on: 64 KiB steps would pass the host's 200 requests a second in a flood. */
const ACK_AT = 256 * 1024;
const RESIZE_EVERY_MS = 100;
const WRITE_EVERY_MS = 16;
const RETRY_MS = 100;
const QUIET_MS = 1000;

const lives = new Map<number, Live>();
let nextKey = 1;
let client: WireClient | null = null;
/** The tabs of before are being asked for. */
let loading: Promise<void> = Promise.resolve();
let opening = false;

const sleep = (ms: number) => new Promise((done) => setTimeout(done, ms));
const liveOf = (key: number): Live => {
  let live = lives.get(key);
  if (!live) {
    const size = { cols: 80, rows: 24 };
    live = { frame: null, ready: false, queue: [], undrawn: 0, skip: 0, owed: 0, typed: "", writing: false, size, told: size, sizedAt: 0, quietUntil: 0 };
    lives.set(key, live);
  }
  return live;
};
const tabOf = (key: number) => get().tabs.find((t) => t.key === key);
const byId = (id: string) => get().tabs.find((t) => t.id === id);
const change = (key: number, update: Partial<Tab>) => terminals.setState((s) => ({ ...s, tabs: s.tabs.map((t) => (t.key === key ? { ...t, ...update } : t)) }));

async function request<T>(method: string, params: unknown): Promise<T> {
  if (!client) throw new ClosedError();
  return client.request<T>(method, params);
}
const refusal = (e: unknown): TerminalRefusal | undefined => (e instanceof RpcError ? (e.data as { reason?: TerminalRefusal } | null | undefined)?.reason : undefined);
/** Refused for now only: the host's queue is full, or too many requests were sent this second. */
const passing = (e: unknown): boolean => !(e instanceof ClosedError) && (!(e instanceof RpcError) || e.code === -32010 || refusal(e) === "busy");
export const complain = (e: unknown) => toast(e instanceof ClosedError ? inApp ? "Not connected." : "Not connected to hae serve." : visible(e instanceof Error ? e.message : String(e)), "error");

// ── The tab's document ──

const post = (live: Live, m: ToFrame) => {
  if (live.ready) live.frame?.contentWindow?.postMessage(m, location.origin);
  else live.queue.push(m);
};

function write(live: Live, data: string, replay = false): void {
  live.undrawn += bytesOf(data);
  post(live, replay ? { type: "write", data, replay } : { type: "write", data });
}

const token = (name: string) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();
const theme = (): ToFrame => ({
  type: "theme",
  colours: colours(token, document.documentElement.dataset.theme === "dark"),
  grey: token("--ink-3"),
  font: token("--font-mono"),
  size: parseFloat(token("--t-mono")) || 12.5,
});
/** The page's theme changed: every terminal follows. */
export const retheme = () => lives.forEach((live) => live.ready && post(live, theme()));
const nameIn = (live: Live, name: string) => post(live, { type: "name", name: fill(W.pane, { name: visible(name) }) });

/** The document of a tab came or went (its element in Dock.tsx). */
export function frameMounted(key: number, frame: HTMLIFrameElement): () => void {
  const live = liveOf(key);
  live.frame = frame;
  return () => {
    Object.assign(live, { frame: null, ready: false, queue: [], undrawn: 0, skip: 0 });
    if (!tabOf(key)) lives.delete(key);
  };
}

function ready(tab: Tab, live: Live, size: Size): void {
  const again = live.ready;
  live.ready = true;
  const waiting = live.queue;
  live.queue = [];
  post(live, theme());
  nameIn(live, tab.name);
  for (const m of again ? [] : waiting) post(live, m);
  resized(tab, live, size);
  // Focused before it could hear it.
  if (document.activeElement === live.frame) post(live, { type: "focus" });
  // The document loaded a second time by itself: what it had drawn is gone.
  if (again && tab.id) void attach(tab.key, tab.id);
}

/** Everything the documents say. `onCombo` gets the page's own keys. */
export function listen(onCombo: (combo: Combo) => void): () => void {
  const onMessage = (e: MessageEvent) => {
    const found = [...lives].find(([, live]) => heard(e, live.frame?.contentWindow));
    const tab = found && tabOf(found[0]);
    const m = tab && readMessage(e.data);
    if (!m) return;
    const live = found[1];
    const front = tab.key === get().front;
    switch (m.type) {
      case "ready":
        return ready(tab, live, m);
      case "size":
        return resized(tab, live, m);
      case "input":
        if (get().ring) set({ ring: false });
        return typeInto(tab, m.data);
      case "drawn":
        return drawn(tab, live, m.bytes);
      case "selection":
        if (front) set({ selection: m.text ? { text: m.text, top: m.top, bottom: m.bottom } : null });
        return;
      case "link": {
        const url = webAddress(m.url);
        if (url && front) set({ sheet: { kind: "link", url } });
        return;
      }
      case "key":
        if (front) onCombo(m.combo);
    }
  };
  window.addEventListener("message", onMessage);
  return () => window.removeEventListener("message", onMessage);
}

/** Typed by the person, or put at their prompt by their click (put.ts). */
export function typeInto(tab: Tab, text: string): void {
  if (!tab.id || tab.end || tab.elsewhere || !client) return;
  const live = liveOf(tab.key);
  live.typed += text;
  lookSoon();
  void pump(tab.key, tab.id, live);
}

/** Typed text goes in the order it was typed: one write at a time, what came meanwhile in the next. */
async function pump(key: number, id: string, live: Live): Promise<void> {
  if (live.writing) return;
  live.writing = true;
  while (live.typed) {
    const data = head(live.typed, get().info?.max_write_bytes ?? 65_536);
    try {
      await request("terminal/write", { id, data });
      live.typed = live.typed.slice(data.length);
      await sleep(WRITE_EVERY_MS);
    } catch (e) {
      // Never kept for later: text typed into a lost connection must not reach the shell by itself.
      if (passing(e) && tabOf(key)?.id === id) await sleep(RETRY_MS);
      else live.typed = "";
    }
  }
  live.writing = false;
}

function drawn(tab: Tab, live: Live, bytes: number): void {
  live.undrawn = Math.max(0, live.undrawn - bytes);
  const skipped = Math.min(live.skip, bytes);
  live.skip -= skipped;
  live.owed += bytes - skipped;
  if (live.owed >= ACK_AT) acknowledge(tab.key, live);
  else if (live.owed && !live.acking) live.acking = setTimeout(acknowledge, ACK_AFTER_MS, tab.key, live);
}

function acknowledge(key: number, live: Live): void {
  clearTimeout(live.acking);
  live.acking = undefined;
  const bytes = live.owed;
  const id = tabOf(key)?.id;
  if (!bytes || !id) return;
  live.owed = 0;
  request("terminal/ack", { id, bytes }).catch((e) => {
    // A lost one would leave the program waiting for good.
    if (!passing(e)) return;
    live.owed += bytes;
    live.acking ??= setTimeout(acknowledge, RETRY_MS, key, live);
  });
}

function resized(tab: Tab, live: Live, { cols, rows }: Size): void {
  live.size = { cols, rows };
  live.sizing ??= setTimeout(
    () => {
      live.sizing = undefined;
      const { id, end, elsewhere } = tabOf(tab.key) ?? tab;
      if (!id || end || elsewhere || (live.size.cols === live.told.cols && live.size.rows === live.told.rows)) return;
      live.told = live.size;
      live.sizedAt = Date.now();
      request("terminal/resize", { id, ...live.size }).catch((e) => {
        if (!passing(e)) return;
        live.told = { cols: 0, rows: 0 };
        resized(tab, live, live.size);
      });
    },
    Math.max(0, live.sizedAt + RESIZE_EVERY_MS - Date.now()),
  );
}

// ── The host ──

/** A new terminal starts before its document has measured itself: the size the dock will most likely have. */
function likelySize(): Size {
  const front = lives.get(get().front);
  if (front?.ready) return front.size;
  const stage = document.querySelector<HTMLElement>(".stage");
  const [width, height] = [stage?.clientWidth ?? 0, stage?.clientHeight ?? 0];
  return width && height ? { cols: Math.max(2, Math.floor((width - 32) / 7.53)), rows: Math.max(2, Math.floor((height * 0.4 - 48) / 15)) } : { cols: 80, rows: 24 };
}

const tabFrom = (row: TerminalRow, key = nextKey++): Tab => ({ key, id: row.id, name: row.name, shell: row.shell, dot: false, cut: false, elsewhere: row.elsewhere === true, busy: row.busy === true, end: row.exit ? { kind: "exit", exit: row.exit } : null });

/** Shows the terminal here, with what the host kept of it. */
async function attach(key: number, id: string): Promise<void> {
  const live = liveOf(key);
  const size = live.ready ? live.size : likelySize();
  try {
    const r = await request<TerminalAttachResult>("terminal/attach", { id, ...size });
    if (!tabOf(key)) return; // another place came on screen
    live.told = size;
    live.owed = 0;
    live.quietUntil = Date.now() + QUIET_MS;
    post(live, { type: "reset" });
    // The host counts from here, and the replay not at all.
    live.skip = live.undrawn + bytesOf(r.replay);
    write(live, r.replay, true);
    if (r.terminal.exit) post(live, { type: "over", grey: false });
    change(key, { ...tabFrom(r.terminal, key), elsewhere: false, cut: r.cut });
    resized(tabOf(key)!, live, live.size);
  } catch (e) {
    if (refusal(e) === "gone") finish(key, { kind: "lost" });
    else if (!(e instanceof ClosedError)) complain(e);
  }
}

/** The connection is up: the terminals of before come back, and this page shows those no other one shows. */
export function connected(info: TerminalInfo | null, c: WireClient): Promise<void> {
  client = c;
  if (!info) {
    set({ ...EMPTY, focus: get().focus });
    return (loading = Promise.resolve());
  }
  set({ info });
  return (loading = load(c).catch((e) => void (e instanceof ClosedError || complain(e))));
}

async function load(c: WireClient): Promise<void> {
  const first = !get().tabs.length;
  let { terminals: rows } = await c.request<TerminalListResult>("terminal/list", {});
  if (rows.some((r) => r.elsewhere && !byId(r.id)?.elsewhere)) {
    // After a reload or a lost connection the host may not have seen yet that this page's old one is gone.
    await sleep(400);
    ({ terminals: rows } = await c.request<TerminalListResult>("terminal/list", {}));
  }
  if (client !== c) return;
  for (const tab of get().tabs) {
    if (!tab.id || tab.end || rows.some((r) => r.id === tab.id)) continue;
    if (tab.elsewhere) remove(tab.key);
    else finish(tab.key, { kind: "lost" });
  }
  const mine: Promise<void>[] = [];
  for (const row of rows) {
    const had = byId(row.id);
    if (!had) terminals.setState((s) => ({ ...s, tabs: s.tabs.concat(tabFrom(row)) }));
    else if (had.end || had.elsewhere) continue;
    else if (row.elsewhere) change(had.key, { elsewhere: true });
    if (!row.elsewhere) mine.push(attach(byId(row.id)!.key, row.id));
  }
  if (first && rows.length) set({ front: get().tabs[0]!.key, open: mine.length > 0 && pages.getState().page === "chat" });
  await Promise.all(mine);
}

/** The server that ran them is gone (it said so, or it takes this pairing no more). */
export function serverStopped(): void {
  for (const tab of get().tabs) if (tab.id && !tab.end) finish(tab.key, { kind: "stopped" });
}

/** The connection is gone; whether the terminals are is known at the next one. */
export function disconnected(): void {
  client = null;
}

function finish(key: number, end: End): void {
  const live = liveOf(key);
  live.typed = "";
  post(live, { type: "over", grey: end.kind === "stopped" });
  change(key, { end, dot: false });
}

/** A `terminal/*` notification. */
export function notified(method: string, params: unknown): void {
  const p = params as { id: string };
  const tab = byId(p.id);
  if (!tab) return;
  const live = liveOf(tab.key);
  switch (method) {
    case "terminal/output":
      write(live, (params as TerminalOutputParams).data);
      lookSoon();
      if (tab.key !== get().front && !tab.dot && Date.now() > live.quietUntil) change(tab.key, { dot: true });
      return;
    case "terminal/exit": {
      const { exit } = params as { exit: TerminalExit };
      if (exit.reason === "closed") remove(tab.key);
      else finish(tab.key, exit.reason === "stopping" ? { kind: "stopped" } : { kind: "exit", exit });
      return;
    }
    case "terminal/detached":
      live.typed = "";
      change(tab.key, { elsewhere: true });
      if (tab.key === get().front) set({ selection: null });
  }
}

// ── Whether a shell is at its prompt: only the host knows, and it is asked while a "Put in terminal" is on screen ──

const LOOK_AFTER_MS = 300;
let watching = 0;
let looking: ReturnType<typeof setTimeout> | undefined;

export async function look(): Promise<void> {
  const { terminals: rows } = await request<TerminalListResult>("terminal/list", {});
  for (const row of rows) {
    const tab = byId(row.id);
    if (tab && tab.busy !== !!row.busy) change(tab.key, { busy: !!row.busy });
  }
}

/** A program starts after a key and ends with a prompt: asked a moment after either, however much is printed. */
function lookSoon(): void {
  if (!watching) return;
  looking ??= setTimeout(() => {
    looking = undefined;
    look().catch(() => {}); // the click asks again
  }, LOOK_AFTER_MS);
}

export function watchPrompt(): () => void {
  watching++;
  lookSoon();
  return () => void watching--;
}

// ── What a person does ──

export const isFull = (s: TermState) => !!s.info && s.tabs.length >= s.info.max;
/** On the next frame: at the narrow width the chat is inert until the page has drawn without the terminal. */
const focusChat = () => requestAnimationFrame(() => document.querySelector<HTMLElement>('form[aria-label="Composer"] textarea')?.focus());
export const focusTerminal = (ring = false) => terminals.setState((s) => ({ ...s, focus: s.focus + 1, ring }));

const SEEN = "hae.terminal.seen";
const HEIGHT = "hae.terminal.height";
/** `localStorage`, which a browser may refuse. */
function stored(key: string, value?: string | null): string | null {
  try {
    if (value === undefined) return localStorage.getItem(key);
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch {
    // for this page only
  }
  return null;
}
export const heightKept = (): number | null => {
  const n = Number(stored(HEIGHT));
  return Number.isFinite(n) && n > 0 ? n : null;
};
export const keepHeight = (px: number | null) => void stored(HEIGHT, px === null ? null : String(Math.round(px)));
let seenHere = false;
export function markSeen(): void {
  seenHere = true;
  stored(SEEN, "1");
}

/** Ctrl+`, "Terminal" in Go to anything, `/terminal`: the dock comes and goes; the first time, one starts. */
export async function toggle(): Promise<void> {
  const away = pages.getState().page !== "chat";
  if (!get().info) return;
  if (away) openPage(null);
  else if (get().open) return hide();
  await loading;
  show();
}

export function show(): void {
  if (!get().tabs.length) return void start();
  set({ open: true });
  pick(get().front, true);
}

export function hide(focus = true): void {
  set({ open: false, menu: false, selection: null, ring: false });
  if (focus) focusChat();
}

/** Brings a tab to the front; `into`: and the focus into its terminal. */
export function pick(key: number, into: boolean, ring = into): void {
  if (key !== get().front) set({ selection: null });
  set({ front: key, menu: false });
  change(key, { dot: false });
  if (into) focusTerminal(ring);
}

/** "New terminal". `at`: in the place of that tab, whose terminal ended. */
export async function start({ folder, at }: { folder?: TerminalFolder; at?: number } = {}): Promise<void> {
  if (!get().info || opening) return;
  if (pages.getState().page !== "chat") openPage(null);
  set({ menu: false, sheet: null });
  await loading;
  const { info, tabs } = get();
  if (!info) return;
  const full = () => {
    set({ open: true });
    toast(fill(W.limit, { n: info.max }));
  };
  const old = at === undefined ? undefined : tabOf(at);
  if (!old && isFull(get())) return full();
  if (!seenHere && stored(SEEN) === null) return set({ sheet: { kind: "first", at } });
  opening = true;
  const asked = client;
  // Another place is on screen by now: its terminals are not these, and this one shows when the person is back.
  const left = () => client !== null && client !== asked;
  let made: Tab;
  try {
    // It ended, but the host counts it until it is closed.
    if (old?.id) await request("terminal/close", { id: old.id });
    if (left()) return;
    const size = likelySize();
    const { terminal } = await request<TerminalResult>("terminal/open", { ...size, ...(folder ? { folder } : {}) });
    if (left()) return;
    made = tabFrom(terminal);
    Object.assign(liveOf(made.key), { told: size, size });
  } catch (e) {
    if (left()) return;
    const why = refusal(e);
    if (why === "ask_folder") return set({ sheet: { kind: "folder", names: ((e as RpcError).data as { names?: string[] }).names ?? [], at } });
    if (why === "limit") return full();
    if (why === "off") return toast(W.off);
    if (why !== "not_started") return complain(e);
    let n = 1;
    while (tabs.some((t) => t.name === `${W.terminal} ${n}`)) n++;
    made = { key: nextKey++, id: null, name: old?.name ?? `${W.terminal} ${n}`, shell: "", dot: false, cut: false, elsewhere: false, busy: false, end: { kind: "failed", reason: (e as Error).message } };
  } finally {
    opening = false;
  }
  terminals.setState((s) => ({ ...s, open: true, tabs: tabOf(at ?? 0) ? s.tabs.map((t) => (t.key === at ? made : t)) : s.tabs.concat(made) }));
  pick(made.key, true, false);
  if (old && made.id && made.name !== old.name) void rename(made.key, old.name);
}

export async function rename(key: number, name: string | null): Promise<void> {
  set({ renaming: null });
  const id = tabOf(key)?.id;
  if (!name?.trim() || !id) return;
  try {
    const { terminal } = await request<TerminalResult>("terminal/rename", { id, name: name.trim() });
    change(key, { name: terminal.name });
    nameIn(liveOf(key), terminal.name);
  } catch (e) {
    complain(e);
  }
}

/** × or Delete: asks first when a program other than the shell is running. */
export async function close(key: number, sure = false): Promise<void> {
  const tab = tabOf(key);
  if (!tab) return;
  set({ menu: false, sheet: null });
  try {
    if (tab.id && !tab.end && !sure) {
      const { terminals: rows } = await request<TerminalListResult>("terminal/list", {});
      if (rows.find((r) => r.id === tab.id)?.busy) return set({ sheet: { kind: "close", key } });
    }
    if (tab.id && tab.end?.kind !== "stopped") await request("terminal/close", { id: tab.id });
  } catch (e) {
    // An ended one may go without the host: it forgets it by itself.
    if (!tab.end) return complain(e);
  }
  const { open } = get();
  remove(key);
  if (open && get().open) focusTerminal(get().ring);
  else if (open) focusChat();
}

function remove(key: number): void {
  const live = lives.get(key);
  clearTimeout(live?.acking);
  clearTimeout(live?.sizing);
  if (!live?.frame) lives.delete(key);
  terminals.setState((s) => {
    const at = s.tabs.findIndex((t) => t.key === key);
    if (at < 0) return s;
    const tabs = s.tabs.filter((t) => t.key !== key);
    const next = tabs[Math.max(0, at - 1)];
    const front = s.front === key ? (next?.key ?? 0) : s.front;
    return { ...s, tabs: tabs.map((t) => (t.key === front ? { ...t, dot: false } : t)), front, open: s.open && tabs.length > 0, renaming: s.renaming === key ? null : s.renaming, selection: s.front === key ? null : s.selection };
  });
}

/** "Show it here": the page that had it gets the line instead. */
export async function takeOver(key: number): Promise<void> {
  const id = tabOf(key)?.id;
  if (!id) return;
  await attach(key, id);
  focusTerminal();
}

/** The selected text went to the chat, where the person goes on. `covered`: the terminal lies over it. */
export function pieceGone(covered: boolean): void {
  const live = lives.get(get().front);
  if (live) post(live, { type: "unselect" });
  set({ sheet: null, selection: null });
  if (covered) hide();
  else focusChat();
}

/** A sheet closed without its action: back to where the person was. */
export function dropSheet(): void {
  set({ sheet: null });
  if (get().open) focusTerminal();
  else focusChat();
}
