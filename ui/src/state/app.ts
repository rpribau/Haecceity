// The tab's connection to `hae serve` and everything around the slot: catalogs, the session list, toasts, and
// reconnecting with backoff, replay and resync (WIRE §4.3, §6). Prompts and their queue come from the host
// (`session/prompt`, UI3), so every tab shows what any tab sent.
import type {
  AgentEvent,
  AgentInfo,
  AttachLimits,
  AttachRef,
  AttachResult,
  ClosedParams,
  CommandInfo,
  InitializeResult,
  ModelChoice,
  ModelsListResult,
  Op,
  PermissionMode,
  ResyncParams,
  SessionEventParams,
  SessionListResult,
  SessionOpenParams,
  SessionOpenResult,
  SessionPromptParams,
  SessionSummary,
  SettingsChangedParams,
  AgentsListResult,
  SubagentInfo,
} from "../gen";
import { allowedWhileBusy, classify, withPageCommands, type Action } from "../commands";
import { backoff, ClosedError, connect, ErrorCode, MAX_MESSAGE_BYTES, RpcError, TOO_BIG, type SocketFactory, type WireClient } from "../wire/client";
import { clearToken } from "../wire/pair";
import { slotOpened } from "./attach";
import { openPage, pages } from "./dialogs";
import { fromSnapshot, ONE_AT_A_TIME, prompt, reduce, startupLine, userInput } from "./slot";
import { connection, createStore, slot } from "./store";

export type Panel = null | "sessions" | "help" | "model" | "agent" | "mode";

export interface Toast {
  id: number;
  text: string;
  tone: "info" | "error";
  /** Stays until dismissed. */
  sticky: boolean;
}

export interface AppState {
  sessions: SessionSummary[];
  query: string;
  commands: CommandInfo[];
  models: ModelChoice[];
  /** Starred model ids (`ui.favorite_models`), in starred order (UIB1). */
  favorites: string[];
  agents: AgentInfo[];
  /** The subagents the `@` list offers (SA7c); the engine decides again from its own when the text arrives. */
  subagents: SubagentInfo[];
  yoloAllowed: boolean;
  /** SB1: the server's isolation line while the isolation of the agent's commands is not fully on (`initialize`). */
  isolationWarning: string | null;
  /** 0.3.2: the host answers `settings/*` (`InitializeResult.settings`); false keeps `/config set`. */
  hostSettings: boolean;
  /** 0.3.2: what one message may carry; null: a host that takes no attachments and no steer. */
  attach: AttachLimits | null;
  /** The `rev` of the last `settings/changed` (another window wrote): an open Settings reads again. */
  settingsRev: string | null;
  toasts: Toast[];
  panel: Panel;
}

export const app = createStore<AppState>({
  sessions: [],
  query: "",
  commands: [],
  models: [],
  favorites: [],
  agents: [],
  subagents: [],
  yoloAllowed: false,
  isolationWarning: null,
  hostSettings: false,
  attach: null,
  settingsRev: null,
  toasts: [],
  panel: null,
});

let toastId = 0;

export function toast(text: string, tone: Toast["tone"] = "info", sticky = tone === "error"): void {
  const id = ++toastId;
  app.setState((s) => ({ ...s, toasts: s.toasts.concat({ id, text, tone, sticky }).slice(-5) }));
  if (!sticky) setTimeout(() => dismiss(id), 6000);
}

export function dismiss(id: number): void {
  app.setState((s) => ({ ...s, toasts: s.toasts.filter((t) => t.id !== id) }));
}

/** Shift+Tab's order (the TUI's): manual → accept edits → auto → (yolo →) plan → manual. */
export function modeCycle(yolo: boolean): PermissionMode[] {
  return yolo ? ["manual", "accept-edits", "auto", "yolo", "plan"] : ["manual", "accept-edits", "auto", "plan"];
}

export const MODE_WORDS: Record<PermissionMode, { word: string; line: string }> = {
  manual: { word: "manual", line: "asks before edits and commands" },
  "accept-edits": { word: "accept edits", line: "edits run unasked; commands ask" },
  auto: { word: "auto", line: "runs tools unasked, except trust and repeated failures" },
  yolo: { word: "YOLO", line: "approves every tool call, .env and outside the project included" },
  plan: { word: "plan mode", line: "reads and plans; changes nothing until you approve the plan" },
};

/** A thinking level as the engine sees it: thinking on or off, and the picker budget (`null` = high). */
export type Level = { thinking: boolean; budget: number | null };

/** The level codes the engine reads as words (`hae_provider::profile`): `high` has none. UIB1 adds Claude
 * Code's `xhigh` and `max` above it, offered where the model's row lists them. */
const LEVEL_CODES: Record<number, string> = { 1024: "low", 4096: "medium", 16384: "xhigh", 32768: "max" };

export function levelWord(l: Level): string {
  if (!l.thinking) return "off";
  return (l.budget !== null && LEVEL_CODES[l.budget]) || "high";
}

/** `off`, the verified named levels below `high`, `high`, those above it; nothing for a model without reasoning (the
 * TUI's `levels`). */
export function levels(model: ModelChoice): Level[] {
  if (!model.reasoning) return [];
  const named = (codes: number[]) => codes.filter((b) => model.verified_budgets.includes(b)).map((b) => ({ thinking: true, budget: b }));
  return [{ thinking: false, budget: null }, ...named([1024, 4096]), { thinking: true, budget: null }, ...named([16384, 32768])];
}

export interface ControllerDeps {
  url: string;
  token: string;
  socket?: SocketFactory;
  /** `?session=` of the address, and a way to update it. */
  search: string;
  setSession?: (id: string) => void;
  /** Injectable for tests. */
  setTimer?: (run: () => void, ms: number) => unknown;
  now?: () => number;
}

let setupShown = false;

/** The live connection; reconnects by itself. */
const LATE_MS = 10_000;
const LATE = "hae serve has not answered for 10 seconds. Look at the terminal where it runs.";

export class Controller {
  client: WireClient | null = null;
  private attempt = 0;
  private stopped = false;
  private timer: unknown = null;

  constructor(private readonly deps: ControllerDeps) {}

  private get setTimer() {
    return this.deps.setTimer ?? ((run: () => void, ms: number) => setTimeout(run, ms));
  }

  /** Connect, load the catalogs, open (or re-attach) the slot. False when the token is refused. */
  async connect(): Promise<boolean> {
    let opened: { client: WireClient; info: InitializeResult };
    // T94-001: a server that does not answer is said on the page, which otherwise shows "Connecting…" for good.
    const late = setTimeout(() => {
      if (connection.getState().status === "connecting") connection.setState({ message: LATE });
    }, LATE_MS);
    try {
      opened = await connect(this.deps.url, this.deps.token, this.deps.socket);
    } catch (error) {
      if (error instanceof RpcError && error.code === ErrorCode.Unauthorized) {
        clearToken();
        this.stopped = true;
        connection.setState({
          status: "unpaired",
          retry: undefined,
          message: "This browser's pairing ended (hae serve restarted?). Open a new link.",
        });
        return false;
      }
      clearTimeout(late);
      this.scheduleReconnect();
      return false;
    }
    const { client, info } = opened;
    this.client = client;
    this.attempt = 0;
    app.setState({ yoloAllowed: info.yolo_allowed, isolationWarning: info.isolation_warning ?? null, hostSettings: info.settings === true, attach: info.attach ?? null });
    client.onNotification((n) => this.notified(n.method, n.params));
    client.onClose((e) => this.closed(e));
    try {
      await this.resume(client);
      clearTimeout(late);
      connection.setState({ status: "ready", project: info.project, server: info.server, message: undefined, retry: undefined });
      // 0.3.1 FR4: no usable model yet, so the page opens on the set-up (once per page load; a reconnect never moves it)
      if (info.setup_needed && !setupShown) {
        setupShown = true;
        if (pages.getState().page === "chat") openPage("setup");
      }
      await this.loadCatalogs(client);
    } catch (error) {
      clearTimeout(late);
      if (!(error instanceof ClosedError)) {
        toast(errorText(error), "error");
        if (connection.getState().status !== "ready") connection.setState({ status: "closed", message: errorText(error) });
      }
    }
    return true;
  }

  /** First connect: open `?session=` or a new session. Reconnect: attach after the last `seq`, or reopen. */
  private async resume(client: WireClient): Promise<void> {
    const current = slot.getState();
    if (current.slot) {
      try {
        const result = await client.request<AttachResult>("session/attach", { slot: current.slot, after_seq: current.seq });
        if (result.mode === "snapshot") slot.setState(fromSnapshot(result.snapshot));
        return;
      } catch (error) {
        if (!(error instanceof RpcError && error.code === -32004)) throw error;
        // the slot is gone (idle close, server restart): reopen its session
        return this.open(client, { resume: current.sessionId });
      }
    }
    const resume = new URLSearchParams(this.deps.search).get("session");
    return this.open(client, resume ? { resume } : {});
  }

  /** Notifications that arrive before `session/open` answers (WIRE §2 "Order"), folded after its snapshot. */
  private early: { method: string; params: SessionEventParams | SessionPromptParams }[] | null = null;

  private async open(client: WireClient, params: SessionOpenParams): Promise<void> {
    this.early = [];
    try {
      const opened = await client.request<SessionOpenResult>("session/open", params);
      let state = fromSnapshot(opened.snapshot);
      for (const { method, params: p } of this.early) {
        if (p.slot !== state.slot) continue;
        state = method === "session/prompt" ? prompt(state, p as SessionPromptParams) : reduce(state, p as SessionEventParams);
      }
      forgetWaiters("attach");
      forgetWaiters("snippet");
      slotOpened(state.sessionId, state.slot, opened.attached);
      slot.setState(state);
      this.deps.setSession?.(state.sessionId);
    } finally {
      this.early = null;
    }
  }

  private async loadCatalogs(client: WireClient): Promise<void> {
    const [commands, models, agents] = await Promise.all([
      client.request<{ commands: CommandInfo[] }>("commands/list", {}),
      client.request<ModelsListResult>("models/list", {}),
      client.request<AgentsListResult>("agents/list", {}),
    ]);
    this.setCommands(commands.commands);
    app.setState({ models: models.models, favorites: models.favorites ?? [], agents: agents.agents, subagents: agents.subagents ?? [] });
    await this.refreshSessions();
  }

  private setCommands(list: CommandInfo[]): void {
    app.setState({ commands: app.getState().attach ? withPageCommands(list) : list });
  }

  /** A chooser opened: a provider's live list can arrive after the connection (T93-001). */
  async refreshModels(): Promise<void> {
    try {
      const m = await this.client?.request<ModelsListResult>("models/list", {});
      if (m) app.setState({ models: m.models, favorites: m.favorites ?? [] });
    } catch (error) {
      if (!(error instanceof ClosedError)) toast(errorText(error), "error");
    }
  }

  async refreshSessions(query = app.getState().query): Promise<void> {
    if (!this.client) return;
    app.setState({ query });
    const result = await this.client.request<SessionListResult>("session/list", query ? { query } : {});
    if (app.getState().query === query) app.setState({ sessions: result.sessions });
  }

  private notified(method: string, params: unknown): void {
    switch (method) {
      case "session/prompt": {
        const p = params as SessionPromptParams;
        if (this.early) return void this.early.push({ method, params: p });
        if (p.slot === slot.getState().slot) slot.setState((s) => prompt(s, p));
        return;
      }
      case "session/event": {
        const p = params as SessionEventParams;
        if (this.early) return void this.early.push({ method, params: p });
        if (p.slot !== slot.getState().slot) return;
        const before = slot.getState();
        const e = p.event;
        const waiter = e.type === "command_reply" ? takeWaiter(e.name) : undefined;
        slot.setState((s) => {
          const next = reduce(s, { seq: p.seq, event: e });
          // A reply a page asked for goes to the page, not the transcript (UI7d); its seq still counts.
          return waiter ? { ...next, blocks: s.blocks } : next;
        });
        if (waiter && e.type === "command_reply") waiter(e);
        // A prompt snippet was saved or deleted: the `/` list has it, or has it no more.
        if (snippetsChanged(e)) void this.client?.request<{ commands: CommandInfo[] }>("commands/list", {}).then((r) => this.setCommands(r.commands), () => {});
        if (e.type === "knowledge_updated") {
          knowledgeUpdates.setState({ last: e });
          if (e.capped && !cappedSaid) {
            cappedSaid = true;
            toast("The map is full: what the rest of this build found is not on it. Settings › Knowledge and chats › More raises “Most things on the map” or adds to “Folders left out”.");
          }
        }
        if (e.type === "team_updated") teamUpdates.setState({ last: e });
        // TKL: the proposer's question (§6.3) is a card at the work line (slot.card, dialogs/Cards.tsx `CardQuestion`);
        // a turn that starts with it unanswered leaves the typed command as the fallback, the title as text.
        if (e.type === "turn_started" && before.card) toast(cardQuestion(before.card.card, before.card.title), "info", true);
        this.afterEvent(p, before.sessionId);
        return;
      }
      case "session/resync": {
        const p = params as ResyncParams;
        if (p.slot === slot.getState().slot && this.client) void this.resume(this.client).catch((e) => toast(errorText(e), "error"));
        return;
      }
      case "session/closed": {
        const p = params as ClosedParams;
        if (p.slot !== slot.getState().slot || !this.client) return;
        if (p.reason === "server_stopping") return; // the socket closes next: reconnect handles it
        void this.open(this.client, { resume: p.session_id }).catch((e) => toast(errorText(e), "error"));
        return;
      }
      case "host/sessions_changed":
        void this.refreshSessions().catch(() => {});
        return;
      case "settings/changed": {
        // Sent to every other paired window after a write (SETTINGS-UI.md §6.5). The setting's name in the file is for
        // Details only (Q7), so the toast does not list the keys.
        const p = params as SettingsChangedParams;
        app.setState({ settingsRev: p.rev });
        toast(p.keys.length === 1 ? "A setting was changed in another window." : "Settings were changed in another window.");
        return;
      }
    }
  }

  /** Errors also toast; a newly loaded session's id goes to the address. */
  private afterEvent(p: SessionEventParams, sessionBefore: string): void {
    const e = p.event;
    // A startup line is drawn once in the transcript, not toasted as an error.
    if (e.type === "error" && !startupLine(e.message) && e.message !== ONE_AT_A_TIME) toast(e.message, "error");
    else if (e.type === "session_loaded" && e.session_id !== sessionBefore) this.deps.setSession?.(e.session_id);
    // A session's file is written by its first turn and its time changes with each one; the host announces only
    // opens and switches (UI11 found a new chat missing from the list until the next switch).
    else if (e.type === "turn_finished") void this.refreshSessions().catch(() => {});
  }

  private closed(error: ClosedError): void {
    this.client = null;
    if (this.stopped) return;
    if (error.code === 1008) {
      connection.setState({ status: "unpaired", retry: undefined, message: "hae serve refused this browser. Open a new link." });
      return;
    }
    this.scheduleReconnect();
  }

  private scheduleReconnect(): void {
    const delay = backoff(this.attempt);
    const now = (this.deps.now ?? Date.now)();
    this.attempt += 1;
    connection.setState({ status: "reconnecting", retry: { attempt: this.attempt, at: now + delay }, message: undefined });
    this.timer = this.setTimer(() => void this.connect(), delay);
  }

  /** "Retry now" in the banner. */
  retryNow(): void {
    if (this.client || this.stopped) return;
    if (this.timer) clearTimeout(this.timer as ReturnType<typeof setTimeout>);
    void this.connect();
  }

  stop(): void {
    this.stopped = true;
    if (this.timer) clearTimeout(this.timer as ReturnType<typeof setTimeout>);
    this.client?.close();
  }

  /** A wire request on this connection (pages: `trust/list`); throws `RpcError` or `ClosedError`. */
  async request<T>(method: string, params: unknown): Promise<T> {
    if (!this.client) throw new ClosedError();
    return this.client.request<T>(method, params);
  }

  /** Send `op` to this tab's slot and let the caller word a refusal (cards and pages); throws `RpcError`. */
  async send(op: Op): Promise<void> {
    const s = slot.getState();
    if (!this.client || !s.slot) throw new ClosedError();
    await this.client.request("session/op", { slot: s.slot, op });
  }

  /** Send `op` to this tab's slot; a refusal becomes a toast. */
  async op(op: Op): Promise<boolean> {
    if (this.leaving) {
      try {
        await this.leaving;
      } catch {
        // the change failed (its caller says why): the words go back to the editor
        if (op.type === "user_input") window.dispatchEvent(new CustomEvent("hae:compose", { detail: op.text }));
        return false;
      }
    }
    const s = slot.getState();
    if (!this.client || !s.slot) {
      toast("Not connected: the message was not sent.", "error");
      return false;
    }
    try {
      await this.client.request("session/op", { slot: s.slot, op });
      return true;
    } catch (error) {
      if (error instanceof RpcError && error.code === -32006 && op.type === "load_session") {
        // live in another slot (D10): show that one here instead
        await this.switchTo(op.id);
        return true;
      }
      toast(errorText(error), "error");
      return false;
    }
  }

  /** Show `id` in this tab: detach the current slot and open (or attach to) the session's. */
  async switchTo(id: string): Promise<void> {
    await this.leaveFor({ resume: id });
  }

  /** New chat: a new slot, whose engine loads the config as it is now (a saved setting applies to new chats; the
   * engine's own `new_session` keeps the config it was opened with). The old chat stays in the list. */
  async newChat(): Promise<void> {
    await this.leaveFor({}).catch((e) => toast(errorText(e), "error"));
  }

  /** The chat change under way. Until it ends the slot on screen is one this tab has left, so `op` waits (T86-002). */
  private leaving: Promise<void> | null = null;
  get switching(): boolean {
    return this.leaving !== null;
  }

  /** Resolves when no chat change is under way. */
  async settled(): Promise<void> {
    await this.leaving?.catch(() => {});
  }

  /** One change at a time: a second New chat leaves the slot the first one opened. */
  private leaveFor(params: SessionOpenParams): Promise<void> {
    const done: Promise<void> = (this.leaving ?? Promise.resolve())
      .catch(() => {})
      .then(async () => {
        const client = this.client;
        if (!client) return;
        const s = slot.getState();
        if (s.slot) await client.request("session/detach", { slot: s.slot }).catch(() => {});
        await this.open(client, params);
      })
      .finally(() => {
        if (this.leaving === done) this.leaving = null;
      });
    this.leaving = done;
    return done;
  }

  /** The composer's Enter, or its Steer. Returns true when the editor should clear. `refused`: it had not gone after
   * all, so what was typed and attached is given back. */
  submit(line: string, actions: WebActions, { attachments = [], steer = false, refused }: Sending = {}): boolean {
    const { commands } = app.getState();
    const action: Action = classify(line, commands);
    const busy = slot.getState().busy;
    const carried = attachments.length ? { attachments } : {};
    if ((action.kind === "empty" || (action.kind === "prompt" && !action.text)) && !attachments.length) {
      if (action.kind === "prompt") toast("Write what to do now after /steer.");
      return false;
    }
    // UI.md §11 row 57: over the host's limit (1 KiB kept for the envelope) the draft stays and the page says why.
    if (line.length > (MAX_MESSAGE_BYTES - 1024) / 6 && new TextEncoder().encode(JSON.stringify(line)).length > MAX_MESSAGE_BYTES - 1024) {
      toast(TOO_BIG, "error");
      return false;
    }
    if (busy && !allowedWhileBusy(action, commands)) {
      toast("A command waits until the turn ends (it stays in the editor).", "info");
      return false;
    }
    switch (action.kind) {
      case "empty":
      case "prompt": {
        // The host echoes it to every tab (`session/prompt`); it shows as waiting, then as the turn's user row.
        const text = action.kind === "prompt" ? action.text : "";
        const now = busy && (steer || (action.kind === "prompt" && action.steer));
        void this.op({ type: now ? "steer" : "user_input", text, ...carried }).then((ok) => ok || refused?.());
        return true;
      }
      case "op":
        if (action.op.type === "command" && action.op.name === "new" && !action.op.args.trim()) {
          void this.newChat();
          return true;
        }
        if (action.echo && !busy) slot.setState((s) => userInput(s, line.trim()));
        if (action.op.type === "run_command" && attachments.length) void this.op({ ...action.op, ...carried }).then((ok) => ok || refused?.());
        else void this.op(action.op);
        return true;
      case "web":
        return actions.run(action.name, action.args, this);
    }
  }
}

/** What goes with a sent line besides its text. */
export interface Sending {
  attachments?: AttachRef[];
  /** Stop what is running and follow this now; with no turn it is an ordinary message. */
  steer?: boolean;
  refused?: () => void;
}

export type CommandReplyEvent = Extract<AgentEvent, { type: "command_reply" }>;
export type KnowledgeUpdatedEvent = Extract<AgentEvent, { type: "knowledge_updated" }>;

/** The last `knowledge_updated` of this tab's slot (KC5): the Knowledge page reloads when it changes. `slot.ts` ignores
 * the event (it is not part of a turn), so the controller hands it here. */
export const knowledgeUpdates = createStore<{ last: KnowledgeUpdatedEvent | null }>({ last: null });

let cappedSaid = false; // the `knowledge.max_nodes` toast is shown once per page load

export type TeamUpdatedEvent = Extract<AgentEvent, { type: "team_updated" }>;

/** A card in a sentence and the `/card` command that links this chat to it: `#42` and its number for a forge card; for
 * a team-only card its title, and its key in the command (T96-011). */
export function cardWords(card: string, title: string): { name: string; number: string | null; command: string } {
  const number = card.includes("#") ? card.slice(card.lastIndexOf("#") + 1) : null;
  return { name: number ? `#${number}` : `"${title.replace(/\s+/g, " ")}"`, number, command: `/card ${number ?? card}` };
}

/** The card question's words: `/card <n>` links the session; otherwise it stays a "maybe". */
export function cardQuestion(card: string, title: string): string {
  const { name, number, command } = cardWords(card, title);
  const quoted = number ? ` "${title.replace(/\s+/g, " ")}"` : "";
  return `On card ${name}${quoted}? Type ${command} to link this chat to it; otherwise it stays a "maybe".`;
}
/** The last `team_updated` (KNOWLEDGE-CORE-2 §10.4): the Team place and the sidebar read `/team` again. Never inside a
 * turn (the engine's outbox rule), so it is not part of the transcript. */
export const teamUpdates = createStore<{ last: TeamUpdatedEvent | null }>({ last: null });

const snippetsChanged = (e: AgentEvent): boolean => {
  const data = e.type === "command_reply" && e.name === "snippet" ? e.data : e.type === "tool_call_finished" ? e.metadata : null;
  const said = data as { saved?: unknown; deleted?: unknown; snippet?: unknown } | null | undefined;
  return !!(e.type === "tool_call_finished" ? said?.snippet && said.saved : said?.saved || said?.deleted);
};

type Waiter = ((e: CommandReplyEvent) => void) & { gone?: () => void };
const waiters = new Map<string, Waiter[]>();

function takeWaiter(name: string): ((e: CommandReplyEvent) => void) | undefined {
  const list = waiters.get(name);
  const first = list?.shift();
  if (list && !list.length) waiters.delete(name);
  return first;
}

/** Another slot is on screen: a reply of the one before never comes, and must not hold up the finder's next question. */
function forgetWaiters(name: string): void {
  const list = waiters.get(name) ?? [];
  waiters.delete(name);
  for (const w of list) w.gone?.();
}

/** Run the engine command `/name args` for a page: its reply comes back here and stays out of the transcript. */
export async function commandFor(controller: Controller, name: string, args = ""): Promise<CommandReplyEvent> {
  return new Promise((resolve, reject) => {
    const list = waiters.get(name) ?? [];
    const waiter: Waiter = Object.assign((e: CommandReplyEvent) => resolve(e), { gone: () => reject(new ClosedError()) });
    list.push(waiter);
    waiters.set(name, list);
    controller.send({ type: "command", name, args }).catch((error) => {
      const at = list.indexOf(waiter);
      if (at >= 0) list.splice(at, 1);
      reject(error);
    });
  });
}

const lines = new Map<string, Promise<unknown>>();

/** [`commandFor`], one at a time per command name: a reply is matched by its name and the engine may answer beside
 *  a turn in any order, while a slow `/team` must hold no `/card` (T93-003). The pages share these lines. */
export function commandInTurn(controller: Controller, name: string, args = ""): Promise<CommandReplyEvent> {
  const next = (lines.get(name) ?? Promise.resolve()).then(() => commandFor(controller, name, args));
  lines.set(name, next.catch(() => {}));
  return next;
}

/** What the web front end does for its own commands (the views supply panels and focus). */
export interface WebActions {
  run(name: string, args: string, controller: Controller): boolean;
}

export function errorText(error: unknown): string {
  if (error instanceof RpcError) return error.message;
  if (error instanceof ClosedError) return "The connection to hae serve closed.";
  return error instanceof Error ? error.message : String(error);
}

/** Group a session list as the sidebar shows it: Today, Yesterday, Earlier. */
export function groupSessions(sessions: SessionSummary[], now: number): { label: string; items: SessionSummary[] }[] {
  const day = new Date(now);
  day.setHours(0, 0, 0, 0);
  const today = day.getTime();
  const yesterday = today - 86_400_000;
  const groups = [
    { label: "Today", items: [] as SessionSummary[] },
    { label: "Yesterday", items: [] as SessionSummary[] },
    { label: "Earlier", items: [] as SessionSummary[] },
  ];
  for (const s of sessions) groups[s.updated_ms >= today ? 0 : s.updated_ms >= yesterday ? 1 : 2]!.items.push(s);
  return groups.filter((g) => g.items.length);
}
