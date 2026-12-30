// Several places against the mock host (SIDEBAR.md §2.3, §7.3): one mock engine a place, the home engine's list, and
// the two parents: the app's window (`ipc`, `/rx`, `/start?p=`) and `hae serve` (one WebSocket a place). For the page
// tests of SB7 to SB10.
import type { ChatState, PlaceChat, PlaceEdit, PlaceProject, PlacesListResult } from "../src/gen";
import type { SocketFactory, SocketLike } from "../src/wire/client";
import { createMockWire, MOCK_DEFAULTS, type MockSession, type MockWire, type MockWireOptions } from "./mock-wire";

export interface PlaceFixture extends Partial<PlaceProject> {
  id: string;
  /** Taken off the list. */
  off?: boolean;
  sessions?: MockSession[];
  options?: MockWireOptions;
}

interface Engine {
  mock: MockWire;
  feed: (text: string) => void;
}
type Rpc = { id?: number; method?: string; params?: Record<string, unknown>; result?: Record<string, unknown> };

export class PlacesHost {
  /** The engines that are awake, by place (`-`: the home one). */
  readonly engines = new Map<string, MockWire>();
  /** The state each live chat has in `session/list`. */
  readonly states: Record<string, ChatState> = {};
  /** Every line of the page, by place, as it was sent. */
  readonly lines: { place: string; line: string }[] = [];
  /** What a place's next start ends with, instead of starting. */
  readonly refuse: Record<string, object> = {};
  readonly died = new Set<string>();
  readonly starts: string[] = [];
  /** `session/move` puts a chat with no folder in a project. */
  readonly moved: Record<string, string> = {};
  /** An error for a method of the home engine. */
  readonly fail: Record<string, [number, string, unknown?]> = {};

  constructor(readonly fixtures: PlaceFixture[]) {}

  /** `folders/list` and `places/open` (the id it gives), when a test has folders. */
  folders: { list(params: unknown): Promise<unknown>; open(path: string): string } | null = null;

  /** `places/edit`. */
  private edit(id: string, op: PlaceEdit): void {
    const f = this.of(id)!;
    if (op === "fold" || op === "unfold") f.folded = op === "fold";
    else if (op === "off" || op === "back") f.off = op === "off";
    else {
      const listed = this.fixtures.filter((x) => x.id !== "-" && !x.off);
      const other = this.fixtures.indexOf(listed[listed.indexOf(f) + (op === "up" ? -1 : 1)]!);
      this.fixtures[this.fixtures.indexOf(f)] = this.fixtures[other]!;
      this.fixtures[other] = f;
    }
  }

  /** Behind `hae serve`: the page has its own chooser. */
  web = false;

  private of = (place: string) => this.fixtures.find((f) => f.id === place);
  private sessionsOf = (place: string): MockSession[] => {
    const moved = Object.entries(this.moved).filter(([, to]) => to === place).map(([id]) => id);
    const own = (this.of(place)?.sessions ?? []).filter((s) => !(s.id in this.moved) || this.moved[s.id] === place);
    return own.concat(this.fixtures.flatMap((f) => (f.id === place ? [] : (f.sessions ?? []).filter((s) => moved.includes(s.id)))));
  };

  list(): PlacesListResult {
    const listed = this.fixtures.filter((f) => !f.off);
    const chats: PlaceChat[] = listed.flatMap(({ id }) =>
      this.sessionsOf(id).map((s) => ({ id: s.id, title: s.title ?? null, updated_ms: s.updated_ms, created_ms: s.updated_ms, ...(id !== "-" && { place: id }) })),
    );
    chats.sort((a, b) => b.updated_ms - a.updated_ms);
    const projects = listed.filter((f) => f.id !== "-").map(({ sessions: _, options: __, off: ___, ...p }) => ({ name: p.id, path: `~/code/${p.id}`, ...p }));
    return { machine: "marlin", home: "~", projects, chats, folders: [] };
  }

  /** A connection of a page to a place's engine, which starts if it sleeps. */
  connect(place: string, send: (text: string) => void, close: (code: number) => void): (text: string) => void {
    let mock = this.engines.get(place);
    if (!mock) {
      const f = this.of(place);
      mock = createMockWire({ pace: 5, project: { root: `/work/${place}`, name: f?.name ?? place }, sessions: this.sessionsOf(place), ...f?.options });
      this.engines.set(place, mock);
    }
    const mine = mock;
    const asked = new Map<number, string>();
    const feed = mine.connection((text) => {
      if (this.engines.get(place) !== mine) return;
      const m = JSON.parse(text) as Rpc;
      const method = m.id === undefined ? undefined : asked.get(m.id);
      if (m.result && method === "initialize" && place === "-") Object.assign(m.result, { no_project: true, ...(this.web && { folders: { machine: "marlin", browse: true } }) });
      if (m.result && method === "session/list") m.result.sessions = (m.result.sessions as { id: string }[]).map((s) => ({ ...s, state: this.states[s.id] }));
      send(JSON.stringify(m));
    }, close);
    return (text) => {
      const m = JSON.parse(text) as Rpc;
      if (m.id !== undefined && m.method) asked.set(m.id, m.method);
      const answer = (body: object) => queueMicrotask(() => send(JSON.stringify({ jsonrpc: "2.0", id: m.id, ...body })));
      if (place === "-" && this.fail[m.method!]) {
        const [code, message, data] = this.fail[m.method!]!;
        return answer({ error: { code, message, data } });
      }
      if (place === "-" && m.method === "places/list") return answer({ result: this.list() });
      if (place === "-" && m.method === "places/edit") {
        this.edit(String(m.params!.id), m.params!.op as PlaceEdit);
        return answer({ result: {} });
      }
      if (place === "-" && this.folders && m.method === "folders/list") return void this.folders.list(m.params).then((result) => answer({ result: result as object }));
      if (place === "-" && this.folders && m.method === "places/open") return answer({ result: { id: this.folders.open(String(m.params!.path)) } });
      if (place === "-" && m.method === "places/open") return answer({ result: { id: this.fixtures.at(-1)!.id } });
      if (place === "-" && m.method === "session/move") {
        const { session, to } = m.params as { session: string; to: string };
        for (const s of mine.slots.values())
          if (s.sessionId === session) send(JSON.stringify({ jsonrpc: "2.0", method: "session/closed", params: { slot: s.id, session_id: session, reason: "closed" } }));
        this.moved[session] = to;
        return answer({ result: {} });
      }
      // The real engine asks the app for no token; the mock host knows browsers only.
      if (m.method === "initialize") m.params!.token ??= MOCK_DEFAULTS.token;
      feed(JSON.stringify(m));
    };
  }

  /** A chat's state changed, and its engine says so. */
  say(place: string, chat: string, state?: ChatState): void {
    if (state) this.states[chat] = state;
    else delete this.states[chat];
    this.engines.get(place)?.sessionsChanged();
  }
}

/** The app's window over several engines. */
export class PlacesWindow {
  runs: { turns: number; terminals: number; waiting: boolean; places?: string[] }[] = [];
  /** Every other verb of the page: `p`, `pm`, `pf<id>`, `o<chat>`, `f<chat>`, `t…`, `u`. */
  verbs: string[] = [];
  asks = 0;
  private readonly feeds = new Map<string, Engine["feed"]>();
  private waiting: string[] = [];
  private wake: (() => void) | null = null;
  private over = false;

  constructor(readonly host: PlacesHost) {}

  /** The window itself is gone: `/rx` answers 410 from now on. */
  close(): void {
    this.over = true;
    this.wake?.();
  }

  /** Lines for the page as they stand on the channel. */
  raw(...lines: string[]): void {
    this.waiting.push(...lines);
    this.wake?.();
  }
  /** One of the window's own words. */
  word(w: object): void {
    this.raw(`!\t${JSON.stringify(w)}`);
  }

  /** The engine of a place is gone; with `stopped` only `/start?p=` brings it back. */
  end(place: string, how: object = { end: "stopped", detail: "" }): void {
    this.host.engines.delete(place);
    this.feeds.delete(place);
    if ((how as { end: string }).end === "stopped") this.host.died.add(place);
    this.word({ place, ...how });
  }

  ipc(message: string): void {
    if (message[0] === "s") return void this.runs.push(JSON.parse(message.slice(1)));
    if (message[0] !== "w") return void this.verbs.push(message);
    const [, place, line] = /^w(-|[0-9a-f]{8})\t(.*)$/s.exec(message) ?? [];
    if (!place) return; // dropped whole (R1)
    this.host.lines.push({ place, line: line! });
    if (this.host.died.has(place)) return this.word({ place, end: "stopped", detail: "" });
    const no = this.host.refuse[place];
    if (no) return this.word({ place, ...no });
    let feed = this.feeds.get(place);
    if (!feed) {
      feed = this.host.connect(place, (text) => this.raw(`${place}\t${text}`), () => {});
      this.feeds.set(place, feed);
    }
    feed(line!);
  }

  async rx(): Promise<{ status: number; headers: Record<string, string>; body: string }> {
    this.asks += 1;
    if (this.asks > 1) throw new Error("two /rx at once");
    while (!this.waiting.length && !this.over) await new Promise<void>((r) => (this.wake = r));
    this.asks -= 1;
    if (!this.waiting.length) return { status: 410, headers: {}, body: JSON.stringify({ end: "stopped", detail: "" }) };
    return { status: 200, headers: {}, body: this.waiting.splice(0).map((l) => `${l}\n`).join("") };
  }

  start(place: string): number {
    this.host.starts.push(place);
    return this.host.died.delete(place) ? 204 : 409;
  }
}

/** `hae serve` over several engines: the socket of `/ws` and of `/ws?place=<id>`. */
export function placesSockets(host: PlacesHost): { factory: SocketFactory; close(place: string, code: number, reason?: string): void } {
  host.web = true;
  const open = new Map<string, SocketLike & { readyState: number }>();
  const close = (place: string, code: number, reason = "") => {
    const socket = open.get(place);
    if (!socket) return;
    open.delete(place);
    socket.readyState = 3;
    queueMicrotask(() => socket.onclose?.({ code, reason }));
  };
  const factory: SocketFactory = (url) => {
    const place = new URL(url).searchParams.get("place") ?? "-";
    let feed: (text: string) => void;
    const socket: SocketLike & { readyState: number } = {
      readyState: 0,
      send: (line) => {
        host.lines.push({ place, line });
        feed(line);
      },
      close: (code = 1000) => close(place, code),
      onopen: null,
      onmessage: null,
      onclose: null,
      onerror: null,
    };
    open.set(place, socket);
    queueMicrotask(() => {
      const no = host.refuse[place] as { end: string } | undefined;
      if (no) return close(place, 1013, no.end);
      feed = host.connect(place, (text) => queueMicrotask(() => socket.onmessage?.({ data: text })), (code) => close(place, code));
      socket.readyState = 1;
      socket.onopen?.({});
    });
    return socket;
  };
  return { factory, close };
}
