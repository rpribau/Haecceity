// The controller against the mock host: catalogs, prompts and the queue, commands, reconnect with replay, resync,
// a ring too short for replay, a refused token, a session live in another slot.
import { beforeEach, describe, expect, it } from "vitest";
import { command, createMockWire, MOCK_DEFAULTS, MOCK_MODELS, type MockWireOptions } from "../e2e/mock-wire";
import type { ModelChoice } from "../src/gen";
import { app, commandFor, Controller, groupSessions, levels, levelWord, modeCycle, type WebActions } from "../src/state/app";
import { emptySlot, ONE_AT_A_TIME } from "../src/state/slot";
import { connection, slot } from "../src/state/store";
import { saveToken } from "../src/wire/pair";
import { FakeSocket, mockFactory } from "./fake-socket";

const tick = (ms = 0) => new Promise((r) => setTimeout(r, ms));
const until = async (check: () => boolean, ms = 2000) => {
  const end = Date.now() + ms;
  while (!check()) {
    if (Date.now() > end) throw new Error("timed out");
    await tick(5);
  }
};

const none: WebActions = { run: () => false };

function blocks(): string[] {
  return slot.getState().blocks.map((b) =>
    b.kind === "user" ? `user: ${b.text}` : b.kind === "assistant" ? `assistant: ${b.text}` : `${b.kind}`,
  );
}

let timers: (() => void)[] = [];

async function connected(options: MockWireOptions = {}, token = MOCK_DEFAULTS.token) {
  const mock = createMockWire({ pace: 5, ...options });
  const sockets: FakeSocket[] = [];
  const c = new Controller({
    url: "ws://x/ws",
    token,
    socket: mockFactory(mock, sockets),
    search: "",
    setTimer: (run) => timers.push(run),
    now: () => 0,
  });
  const ok = await c.connect();
  return { mock, c, sockets, ok };
}

beforeEach(() => {
  timers = [];
  slot.setState(emptySlot);
  connection.setState({ status: "connecting", message: undefined, retry: undefined });
  app.setState({ sessions: [], query: "", commands: [], models: [], agents: [], toasts: [], panel: null });
});

describe("controller", () => {
  it("opens a session and loads the catalogs", async () => {
    const { ok } = await connected({
      yoloAllowed: true,
      sessions: [{ id: "ses_old", title: "Old <b>work</b>", updated_ms: 1, history: [{ role: "user", content: "hi" }] }],
    });
    expect(ok).toBe(true);
    await until(() => app.getState().sessions.length === 1);
    expect(connection.getState().status).toBe("ready");
    expect(slot.getState().slot).toBe("s1");
    expect(app.getState().commands.length).toBeGreaterThan(5);
    expect(app.getState().models.length).toBe(MOCK_MODELS.length);
    expect(app.getState().yoloAllowed).toBe(true);
  });

  it("a session that cannot open is said on the page, which stops saying Connecting (T94-001)", async () => {
    const mock = createMockWire({ pace: 5 });
    const sockets: FakeSocket[] = [];
    const socket = mockFactory(mock, sockets);
    const c = new Controller({
      url: "ws://x/ws",
      token: MOCK_DEFAULTS.token,
      socket: (url) => {
        const s = socket(url);
        const send = s.send.bind(s);
        s.send = (data: string) => {
          const m = JSON.parse(data) as { id: number; method: string };
          if (m.method !== "session/open") return send(data);
          const error = { code: -32603, message: "the engine stopped before it started: no such agent" };
          queueMicrotask(() => s.onmessage?.({ data: JSON.stringify({ jsonrpc: "2.0", id: m.id, error }) } as MessageEvent));
        };
        return s;
      },
      search: "",
      setTimer: (run) => timers.push(run),
      now: () => 0,
    });
    await c.connect();
    expect(connection.getState()).toMatchObject({ status: "closed", message: expect.stringContaining("no such agent") });
  });

  it("sends a prompt, queues the next while busy, and shows each when its turn starts", async () => {
    const { c } = await connected();
    expect(c.submit("first", none)).toBe(true);
    expect(c.submit("second", none)).toBe(true);
    await until(() => slot.getState().waiting.some((w) => w.text === "second"));
    await until(() => blocks().length === 4 && !slot.getState().busy);
    expect(blocks()).toEqual(["user: first", "assistant: echo: first", "user: second", "assistant: echo: second"]);
    expect(slot.getState().waiting).toEqual([]);
  });

  it("a prompt over the 4 MiB limit stays in the editor with the limit named; the connection stays (UI.md §11 row 57)", async () => {
    const { c, sockets } = await connected();
    const sent = sockets[0]!.sent.length;
    expect(c.submit("x".repeat(5 * 1024 * 1024), none)).toBe(false);
    expect(app.getState().toasts.at(-1)).toMatchObject({ tone: "error" });
    expect(app.getState().toasts.at(-1)?.text).toContain("over the 4 MiB limit");
    expect(sockets[0]!.sent.length).toBe(sent);
    expect(connection.getState().status).toBe("ready");
  });

  it("a side question has its row at once, busy or not, and never a request of the chat", async () => {
    const { c } = await connected({ replies: { "btw why?": { text: "because", data: { question: "why?" } } }, commands: [command("btw", "aside", "engine", { takes_args: true, busy: "now" })] });
    expect(c.submit("/btw  why? ", none)).toBe(true);
    expect(slot.getState().blocks).toMatchObject([{ kind: "command", name: "btw", text: "", data: { question: "why?" } }]);
    await until(() => slot.getState().blocks.some((b) => b.kind === "command" && b.text === "because"));
    expect(slot.getState().blocks).toHaveLength(1);
  });

  it("sends commands as the engine expects, and keeps one that must wait", async () => {
    const { c } = await connected({ pace: 50 });
    expect(c.submit("/status", none)).toBe(true);
    await until(() => slot.getState().blocks.some((b) => b.kind === "command"));
    c.submit("go", none);
    await until(() => slot.getState().busy);
    expect(c.submit("/review", none)).toBe(false);
    expect(app.getState().toasts.at(-1)?.text).toContain("waits until the turn ends");
    expect(c.submit("/status", none)).toBe(true);
    expect(c.submit("/stop", { run: (name, _a, ctl) => (name === "stop" ? (void ctl.op({ type: "interrupt" }), true) : false) })).toBe(true);
    await until(() => !slot.getState().busy);
    expect(slot.getState().blocks.some((b) => b.kind === "notice" && b.text === "interrupted")).toBe(true);
  });

  it("holds what is sent during New chat (twice) for the chat that opens (T86-002)", async () => {
    const { c, sockets } = await connected();
    const before = slot.getState().slot;
    c.submit("/new", none);
    c.submit("/new", none);
    expect(c.submit("are you there", none)).toBe(true);
    await until(() => blocks().includes("assistant: echo: are you there"));
    const sent = sockets[0]!.sent.map((f) => JSON.parse(f) as { method: string; params: { slot?: string; op?: { type: string } } });
    const input = sent.filter((f) => f.params.op?.type === "user_input");
    expect(input).toHaveLength(1);
    expect(input[0]!.params.slot).toBe(slot.getState().slot);
    expect(slot.getState().slot).not.toBe(before);
    expect(sent.filter((f) => f.method === "session/detach")).toHaveLength(2);
    expect(c.switching).toBe(false);
  });

  it("a reply lost with the chat that was left does not take the next chat's (T115-005)", async () => {
    const { c, sockets } = await connected();
    // The old chat's reply never reaches the tab.
    const socket = sockets[0]!;
    const deliver = socket.onmessage!.bind(socket);
    let swallowed = false;
    socket.onmessage = (m) => {
      if (!swallowed && String(m.data).includes('"command_reply"')) swallowed = true;
      else deliver(m);
    };
    const lost = commandFor(c, "knowledge").then(
      () => "answered",
      () => "dropped",
    );
    await until(() => swallowed);
    await c.newChat();
    let answered = false;
    void commandFor(c, "knowledge").then(() => (answered = true));
    await until(() => answered);
    expect(await lost).toBe("dropped");
  });

  it("reconnects after a drop and replays what it missed, once", async () => {
    const { mock, c } = await connected();
    c.submit("before", none);
    await until(() => !slot.getState().busy && blocks().length === 2);
    mock.drop();
    await until(() => connection.getState().status === "reconnecting");
    expect(connection.getState().retry?.attempt).toBe(1);
    mock.emit("s1", { type: "text_delta", text: "missed while away" });
    mock.emit("s1", { type: "turn_finished", reason: { type: "completed" } });
    timers.shift()!();
    await until(() => connection.getState().status === "ready");
    await until(() => blocks().includes("assistant: missed while away"));
    expect(blocks().filter((b) => b === "assistant: missed while away")).toHaveLength(1);
    expect(slot.getState().seq).toBe(mock.slots.get("s1")!.seq);
  });

  it("backs off while the server is away", async () => {
    const { mock, sockets } = await connected();
    mock.drop();
    await until(() => connection.getState().status === "reconnecting");
    // the next attempts fail to open: 0.5 s, 1 s, 2 s …
    const failing = sockets.length;
    expect(failing).toBe(1);
    expect(connection.getState().retry).toEqual({ attempt: 1, at: 500 });
  });

  it("the rate limit of subagents is a status, not a toast (SA7d)", async () => {
    const { mock } = await connected();
    const before = app.getState().toasts.length;
    mock.emit("s1", { type: "error", message: ONE_AT_A_TIME });
    await until(() => slot.getState().oneAtATime === true);
    expect(app.getState().toasts.length).toBe(before);
  });

  it("a startup line is drawn once and not toasted; an engine error is toasted (WE14)", async () => {
    const { mock } = await connected();
    const before = app.getState().toasts.length;
    mock.emit("s1", { type: "error", message: "config: Web tools are on. A search sends your query" });
    await until(() => slot.getState().blocks.some((b) => b.kind === "notice" && b.startup && b.tone === "info"));
    expect(app.getState().toasts.length).toBe(before);
    mock.emit("s1", { type: "error", message: "model returned 500" });
    await until(() => app.getState().toasts.length === before + 1);
    expect(app.getState().toasts.at(-1)).toMatchObject({ tone: "error", text: "model returned 500" });
  });

  it("a resync re-attaches after the last seq and catches up", async () => {
    const { mock } = await connected();
    mock.emitHidden("s1", { type: "text_delta", text: "lost frame" });
    mock.resync("s1");
    await until(() => blocks().includes("assistant: lost frame"));
  });

  it("a gap older than the ring is a snapshot", async () => {
    const { mock } = await connected({ ring: 2 });
    mock.drop();
    await until(() => connection.getState().status === "reconnecting");
    for (let i = 0; i < 5; i++) mock.emit("s1", { type: "error", message: `e${i}` });
    timers.shift()!();
    await until(() => connection.getState().status === "ready");
    expect(slot.getState().seq).toBe(mock.slots.get("s1")!.seq);
  });

  it("a refused token on reconnect clears it and asks for a new link", async () => {
    saveToken("stale-token-0123456789abc");
    const { ok } = await connected({}, "stale-token-0123456789abc");
    expect(ok).toBe(false);
    expect(connection.getState().status).toBe("unpaired");
    expect(localStorage.getItem("hae.token")).toBeNull();
  });

  it("opening a session live in another slot switches to that slot", async () => {
    const { c, mock } = await connected({ sessions: [{ id: "ses_a", title: "A", updated_ms: 1, history: [] }] });
    // another tab has ses_a open in s2
    const other = mock.connection(() => {}, () => {});
    other(JSON.stringify({ jsonrpc: "2.0", id: 1, method: "initialize", params: { wire: 1, token: MOCK_DEFAULTS.token, client: { name: "t", version: "0" }, capabilities: {} } }));
    other(JSON.stringify({ jsonrpc: "2.0", id: 2, method: "session/open", params: { resume: "ses_a" } }));
    await c.op({ type: "load_session", id: "ses_a" });
    await until(() => slot.getState().slot === "s2");
    expect(slot.getState().sessionId).toBe("ses_a");
  });
});

describe("helpers", () => {
  it("levels follow the model, as the TUI's", () => {
    const m: ModelChoice = { id: "m", provider: "p", context_window: 1, reasoning: true, verified_budgets: [4096], note: null };
    expect(levels(m).map(levelWord)).toEqual(["off", "medium", "high"]);
    expect(levels({ ...m, reasoning: false })).toEqual([]);
  });

  it("the mode cycle has yolo only when allowed", () => {
    expect(modeCycle(false)).toEqual(["manual", "accept-edits", "auto", "plan"]);
    expect(modeCycle(true)).toContain("yolo");
  });

  it("groups sessions by day", () => {
    const now = new Date(2026, 11, 12, 15).getTime();
    const day = 86_400_000;
    const g = groupSessions(
      [
        { id: "a", updated_ms: now - 1000, created_ms: 0, model: "m" },
        { id: "b", updated_ms: now - day, created_ms: 0, model: "m" },
        { id: "c", updated_ms: now - 5 * day, created_ms: 0, model: "m" },
      ],
      now,
    );
    expect(g.map((x) => [x.label, x.items.map((s) => s.id)])).toEqual([
      ["Today", ["a"]],
      ["Yesterday", ["b"]],
      ["Earlier", ["c"]],
    ]);
  });
});
