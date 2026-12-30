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
  PlaceEdit,
  PermissionMode,
  PlacesListResult,
  PlacesRefusal,
  ResyncParams,
  SessionEventParams,
  SessionListResult,
  SessionOpenParams,
  SessionOpenResult,
  SessionPromptParams,
  SessionQueueChangedParams,
  SessionSummary,
  SettingsChangedParams,
  UpdateEndedParams,
  UpdateRefusal,
  AgentsListResult,
  SubagentInfo,
} from "../gen";
import { allowedWhileBusy, classify, withPageCommands, type Action } from "../commands";
import { backoff, ClosedError, connect, ErrorCode, MAX_MESSAGE_BYTES, queueEdit, RpcError, sessionRename, TOO_BIG, updateStart, type SocketFactory, type WireClient } from "../wire/client";
import { inApp, openAgain, sayRunning, startEngine, type End, type Running } from "../wire/app";
import { askForward, askPicker, isPlace, placeUrl, sayShown, type PlaceEnd, type Word } from "../wire/places";
import { clearToken } from "../wire/pair";
import { visible } from "../text/visible";
import * as terminals from "../terminal/state";
import type { Choosing } from "../views/FolderChooser";
import { carryDraft, slotOpened, type Compose } from "./attach";
import { openPage, pages } from "./dialogs";
import { HOME, NO_PLACES, placeOfChat, places, projectOf, type PlaceId, type Picked, type PlaceLive, type PlacesVerbs } from "./places";
import { changing, queueLost, queueTold } from "./queue";
import { askedAside, emptySlot, engineEnded, fromSnapshot, ONE_AT_A_TIME, prompt, queueChanged, reduce, startupLine, unaskedAside, userInput, type SlotState } from "./slot";
import { connection, createStore, slot } from "./store";
import { GOES_BACK, saidOf } from "./rewind";

export type Panel = null | "sessions" | "help" | "model" | "agent" | "mode";

/** The settings that change what a connection was offered at its `initialize`. The app has no folder chooser of its own. */
export const OFFERED = inApp ? ["terminal.enabled"] : ["terminal.enabled", "folders.browse"];

export interface Toast {
  id: number;
  text: string;
  tone: "info" | "error";
  /** Stays until dismissed. */
  sticky: boolean;
  /** The act can be taken back while the toast stands. */
  undo?: () => void;
}

/** What is known of a newer version (UPDATE.md §7.1, §8). */
export type UpdateState =
  /** None is known, which is not "this is the newest" [U28]. */
  | { state: "none" }
  /** The engine asked just now, and this is the newest. */
  | { state: "current" }
  /** `install`: the engine can update itself (the desktop app only [U21]). */
  | { state: "new"; version: string; install: boolean }
  /** The person said yes, and could not be served: GitHub did not answer. */
  | { state: "unchecked"; version: string }
  /** `lines`: the installer's last ones, as the engine escaped them. */
  | { state: "updating" | "installed" | "failed"; version: string; lines: string[] }
  /** Another update replaced the program under this engine. */
  | { state: "restart" };

/** Three numbers and nothing else, as the engine reads them: anything else is no version, so no line and no link. */
const VERSION = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;
const readUpdate = ({ update }: InitializeResult): UpdateState | null => {
  if (!update) return null;
  const { latest, install } = update;
  return typeof latest === "string" && latest.length <= 32 && VERSION.test(latest) ? { state: "new", version: latest, install: install === true } : { state: "none" };
};
/** Another program checks (seconds) or updates (minutes): asked again after this long. */
const BUSY_MS = 5000;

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
  /** null: this Haecceity does not look for a newer version, or the check is off. */
  update: UpdateState | null;
  /** The sentence of the first start waits for the person's OK (UPDATE.md §8). */
  updateTell: boolean;
  /** The `rev` of the last `settings/changed` (another window wrote): an open Settings reads again. */
  settingsRev: string | null;
  /** How often the page connected: the host lets a connection write only what it read on that connection. */
  connects: number;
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
  update: null,
  updateTell: false,
  settingsRev: null,
  connects: 0,
  toasts: [],
  panel: null,
});

let toastId = 0;

export function toast(text: string, tone: Toast["tone"] = "info", sticky = tone === "error", undo?: () => void): void {
  const id = ++toastId;
  app.setState((s) => ({ ...s, toasts: s.toasts.concat({ id, text, tone, sticky, undo }).slice(-5) }));
  if (!sticky) setTimeout(() => dismiss(id), undo ? 10_000 : 6000);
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
  /** The app has none. */
  token?: string;
  socket?: SocketFactory;
  /** The app, when its window carries several places: a socket each. In a browser the address names the place. */
  place?: (id: PlaceId) => SocketFactory;
  /** The page's own folder chooser, for a browser. */
  choose?: (open: Choosing) => void;
  /** `?session=` and `?place=` of the address, and a way to update them. */
  search: string;
  setSession?: (id: string, place?: PlaceId) => void;
  /** Injectable for tests. */
  setTimer?: (run: () => void, ms: number) => unknown;
  now?: () => number;
}

let setupShown = false;

/** The live connection; reconnects by itself. */
const LATE_MS = 10_000;
const LATE = inApp
  ? "The engine has not answered for 10 seconds. Wait a little longer, or quit Haecceity and open it again."
  : "hae serve has not answered for 10 seconds. Look at the terminal where it runs.";

const liveTerminals = (): string[] => terminals.terminals.getState().tabs.flatMap((t) => (t.id && !t.end ? [t.id] : []));

/** A turn runs, or is about to, or the chat is being compacted outside of one. */
const works = (s: SlotState): boolean => s.busy || !!s.starting || s.compacting;

/** One awake engine this page is connected to. */
interface Awake {
  client: WireClient;
  info: InitializeResult;
  /** Its terminals that live, while another place is on screen. */
  terminals: Set<string>;
}

/** Why the system's picker gave no project (SIDEBAR.md §8.4). */
const NOT_OPENED: Partial<Record<PlacesRefusal, string>> = {
  home: "That is your home folder. Chats with no folder already work from it.",
  keys: "Haecceity does not open this folder: it holds keys.",
  protected: "Haecceity keeps its own files there: it cannot be a project.",
  gone: "That folder is not there any more.",
  listed: "That folder is a project of the list already.",
};
/** `why` absent: the page was not told. */
export const notOpened = (why?: PlacesRefusal): string => (why && NOT_OPENED[why]) ?? "That folder cannot be opened.";
const FULL = "Four projects are working, and that is the most at once. Wait for one, or stop one.";
const ELSEWHERE = "Open in your other window: that window comes to the front.";

const refusal = (error: unknown): PlacesRefusal | undefined => (error instanceof RpcError ? (error.data as { reason?: PlacesRefusal } | null | undefined)?.reason : undefined);

/** The places' own state, changed for one of them. */
function setLive(id: PlaceId, change: Partial<PlaceLive> | null): void {
  places.setState((s) => {
    const { [id]: was, ...live } = s.live;
    return { ...s, live: change ? { ...live, [id]: { state: "awake", detail: "", chats: {}, ...was, ...change } } : live };
  });
}

export class Controller implements PlacesVerbs {
  /** The engine of the place on screen. */
  client: WireClient | null = null;
  /** Every engine this page is connected to; with one place only `HOME`. */
  private readonly pool = new Map<PlaceId, Awake>();
  private readonly waking = new Map<PlaceId, Promise<Awake>>();
  /** What the next first chat is; with a place that stopped, what was asked of it. */
  private want: SessionOpenParams;
  /** The window said where to go before there was a chat. */
  private goFirst: PlaceId | null = null;
  private attempt = 0;
  private stopped = false;
  private renewing = false;
  private timer: unknown = null;

  constructor(private readonly deps: ControllerDeps) {
    places.setState(NO_PLACES);
    const session = new URLSearchParams(deps.search).get("session");
    this.want = session ? { resume: session } : {};
  }

  private get setTimer() {
    return this.deps.setTimer ?? ((run: () => void, ms: number) => setTimeout(run, ms));
  }

  private get many(): boolean {
    return places.getState().many;
  }
  private get shown(): PlaceId {
    return places.getState().shown;
  }

  /** The connection to a place's engine, made when there is none: that starts an engine that sleeps. */
  private wake(id: PlaceId): Promise<Awake> {
    const held = this.pool.get(id);
    if (held) return Promise.resolve(held);
    const live = places.getState().live[id];
    if (live?.state === "stopped") return Promise.reject(new ClosedError(undefined, { end: "stopped", detail: live.detail }));
    let waking = this.waking.get(id);
    if (!waking) {
      waking = this.reach(id).finally(() => this.waking.delete(id));
      this.waking.set(id, waking);
    }
    return waking;
  }

  private async reach(id: PlaceId): Promise<Awake> {
    const { url, token, socket, place } = this.deps;
    if (this.many) setLive(id, { state: "starting" });
    try {
      const { client, info } = await connect(placeUrl(url, id), token, place?.(id) ?? socket, id === HOME ? "" : id);
      if (this.stopped) client.close();
      const engine: Awake = { client, info, terminals: new Set() };
      this.pool.set(id, engine);
      client.onNotification((n) => this.heard(id, engine, n.method, n.params));
      client.onClose((e) => this.closed(id, engine, e));
      // The update is the program's, not a project's: only the home engine's word counts.
      if (id === HOME) app.setState({ update: readUpdate(info), updateTell: app.getState().updateTell || info.update?.tell === true });
      if (this.many) {
        setLive(id, { state: "awake", chats: {} });
        void this.readChats(id, engine).catch(() => {});
      }
      return engine;
    } catch (error) {
      const end = (error as ClosedError).end;
      if (this.many) setLive(id, end?.end === "stopped" ? { state: "stopped", detail: end.detail, chats: {} } : null);
      throw error;
    }
  }

  /** The client of a place's engine, woken if it sleeps (what asks something of a chat that is not on screen). */
  async at(id: PlaceId): Promise<WireClient> {
    try {
      return (await this.wake(id)).client;
    } catch (error) {
      throw new Error(this.why(id, error));
    }
  }

  private nameOf(id: PlaceId): string {
    return visible(projectOf(places.getState(), id)?.name ?? "this project");
  }

  /** Why a place did not open. */
  private why(id: PlaceId, error: unknown): string {
    const end = (error as ClosedError).end?.end;
    if (end === "full") return FULL;
    if (end === "version") return `Haecceity was updated. Start it again to open ${this.nameOf(id)}.`;
    return end === "stopped" ? `The engine of ${this.nameOf(id)} stopped.` : errorText(error);
  }

  private connecting = false;

  /** Connect, load the catalogs, open (or re-attach) the slot. False when the token is refused. */
  async connect(): Promise<boolean> {
    this.connecting = true;
    const ok = await this.join().finally(() => (this.connecting = false));
    const go = this.goFirst;
    if (ok && go) this.go(go);
    return ok;
  }

  private async join(): Promise<boolean> {
    let home: Awake;
    // T94-001: a server that does not answer is said on the page, which otherwise shows "Connecting…" for good.
    const late = setTimeout(() => {
      if (connection.getState().status === "connecting") connection.setState({ message: LATE });
    }, LATE_MS);
    try {
      home = await this.wake(HOME);
    } catch (error) {
      if (error instanceof RpcError && error.code === ErrorCode.Unauthorized) {
        clearToken();
        terminals.serverStopped();
        this.stopped = true;
        connection.setState({
          status: "unpaired",
          retry: undefined,
          message: "This browser's pairing ended (hae serve restarted?). Open a new link.",
        });
        return false;
      }
      clearTimeout(late);
      // The window has checked the versions already: an engine that refuses us is another version all the same.
      if (inApp) this.ended(HOME, (error as ClosedError).end ?? { end: "version", engine: null, app: "" });
      else this.scheduleReconnect();
      return false;
    }
    this.attempt = 0;
    try {
      if (home.info.no_project && (this.deps.place || !inApp)) await this.readLobby(home);
      let [id, engine] = [this.first(), home];
      try {
        engine = await this.wake(id);
      } catch (error) {
        const { end } = error as ClosedError;
        const drawn = slot.getState().slot !== "";
        if (end?.end !== "stopped" && !drawn) {
          // The page opens on a chat with no folder instead, and says why.
          toast(this.why(id, error), "error");
          [id, this.want] = [HOME, {}];
        } else {
          clearTimeout(late);
          if (!end && !inApp) return this.scheduleReconnect(), false;
          if (end?.end !== "stopped") toast(this.why(id, error), "error");
          this.show(id, null);
          return this.ended(id, end ?? { end: "stopped", detail: "" }), false;
        }
      }
      if (this.client !== engine.client) {
        this.show(id, engine);
        await this.resume(engine.client);
      }
      clearTimeout(late);
      // 0.3.1 FR4: no usable model yet, so the page opens on the set-up (once per page load; a reconnect never moves it)
      if (home.info.setup_needed && !setupShown) {
        setupShown = true;
        if (pages.getState().page === "chat") openPage("setup");
      }
      await this.arrived(engine);
      for (const lost of this.lost) void this.wake(lost).catch(() => {});
      this.lost.clear();
    } catch (error) {
      clearTimeout(late);
      if (!(error instanceof ClosedError)) {
        toast(errorText(error), "error");
        if (connection.getState().status !== "ready") connection.setState({ status: "closed", message: errorText(error) });
      }
    }
    return true;
  }

  /** The home engine lists the projects, and the page can reach their engines: there are several places. */
  private async readLobby(home: Awake): Promise<void> {
    try {
      const list = await home.client.request<PlacesListResult>("places/list", {});
      places.setState({ many: true, list, folders: home.info.folders ?? null });
      void this.readChats(HOME, home).catch(() => {});
    } catch (error) {
      if (error instanceof ClosedError) throw error;
      // Not built in this engine: one place, as before.
      if (!(error instanceof RpcError && error.code === ErrorCode.MethodNotFound)) toast(errorText(error), "error");
    }
  }

  /** The place the page opens in: the one on screen; at the start the window's word, the chat's of the address, or the
   * address's own (a chat nothing was said in is on no list). */
  private first(): PlaceId {
    const s = places.getState();
    if (!s.many || slot.getState().slot || s.shown !== HOME) return s.shown;
    const go = this.goFirst;
    if (go && projectOf(s, go)) {
      [this.goFirst, this.want] = [null, {}];
      return go;
    }
    const place = new URLSearchParams(this.deps.search).get("place");
    return (this.want.resume && placeOfChat(s, this.want.resume)) || (isPlace(place) && projectOf(s, place) ? place : HOME);
  }

  /** Makes a place the one on screen; `engine` null: it stopped. The caller puts its chat in the slot in the same step,
   * so nothing is ever sent to one place about a chat of another. */
  private show(id: PlaceId, engine: Awake | null): void {
    const { shown } = places.getState();
    if (shown !== id) {
      const left = this.pool.get(shown);
      if (left) left.terminals = new Set(liveTerminals());
      this.others.clear();
      void terminals.connected(null, (engine ?? left)?.client as WireClient); // the dock is the place's
      if (!engine) terminals.disconnected();
      app.setState({ sessions: [], query: "" });
      openPage(null);
      // What the sidebar read of the other place's team is read again.
      teamUpdates.setState({ last: { type: "team_updated", syncing: false, directives: 0, new_directives: 0, cards: 0, withheld: 0, pending_publish: false } });
    }
    this.client = engine?.client ?? null;
    if (!engine) return places.setState({ shown: id, noFolder: id === HOME });
    const { info } = engine;
    places.setState({ shown: id, noFolder: info.no_project === true });
    app.setState({ connects: app.getState().connects + 1, yoloAllowed: info.yolo_allowed, isolationWarning: info.isolation_warning ?? null, hostSettings: info.settings === true, attach: info.attach ?? null });
  }

  /** The place on screen has its chat: the rest of it. */
  private async arrived({ client, info }: Awake): Promise<void> {
    const { server, web_ui } = (this.pool.get(HOME)?.info ?? info) as InitializeResult;
    // The folder of an engine with no project is Haecceity's own, and is not shown.
    connection.setState({ status: "ready", project: info.no_project ? undefined : info.project, server: { ...server, web_ui }, message: undefined, retry: undefined, end: undefined });
    void terminals.connected(info.terminal ?? null, client);
    await this.loadCatalogs(client);
  }

  /** First connect: open `?session=` or a new session. Reconnect: attach after the last `seq`, or reopen. */
  private async resume(client: WireClient): Promise<void> {
    const current = slot.getState();
    if (current.slot) {
      // Another window can have woken the place's new engine: a slot of that number is then its chat, not this one.
      if (this.slotsGone) return this.reopen(client, current.sessionId);
      try {
        const result = await client.request<AttachResult>("session/attach", { slot: current.slot, after_seq: current.seq });
        if (slot.getState().slot !== current.slot) return;
        if (result.mode === "snapshot") {
          dropWaiters(); // their replies are not in a snapshot
          slot.setState(fromSnapshot(result.snapshot));
        }
        return;
      } catch (error) {
        if (!(error instanceof RpcError && error.code === -32004)) throw error;
        // the slot is gone (idle close, server restart): reopen its session
        return this.reopen(client, current.sessionId);
      }
    }
    const { want } = this;
    await (want.resume ? this.reopen(client, want.resume) : this.open(client, want));
    this.want = {};
  }

  /** Opens a chat again. The app's engine is a new one after each reload and each end: a chat nothing was said in has
   * no file, so a new one takes its place, with what waits in the editor. */
  private async reopen(client: WireClient, id: string): Promise<void> {
    try {
      await this.open(client, { resume: id });
    } catch (error) {
      if (!((inApp || this.many) && error instanceof RpcError && error.code === -32004)) throw error;
      const said = slot.getState().blocks.findLast((b) => b.kind === "user");
      await this.open(client, {});
      carryDraft(id, slot.getState().sessionId, said?.kind === "user" ? said.text : "");
    }
  }

  /** Read the chat again from the host: what is on screen is not what the engine has. */
  async reread(): Promise<void> {
    const s = slot.getState();
    const result = await this.request<AttachResult>("session/attach", { slot: s.slot });
    if (result.mode !== "snapshot" || slot.getState().slot !== s.slot) return;
    slot.setState((now) => ({ ...fromSnapshot(result.snapshot), hold: now.hold }));
  }

  /** Notifications that arrive before `session/open` answers (WIRE §2 "Order"), folded after its snapshot. */
  private early: { client: WireClient; list: { method: string; params: SessionEventParams | SessionPromptParams | SessionQueueChangedParams }[] } | null = null;

  /** `arrive` runs in the step that puts the chat on screen: a change of place. */
  private async open(client: WireClient, params: SessionOpenParams, arrive?: () => void): Promise<void> {
    const early = (this.early = { client, list: [] as NonNullable<Controller["early"]>["list"] });
    try {
      const opened = await client.request<SessionOpenResult>("session/open", params);
      if (!arrive && this.client !== client) return void client.request("session/detach", { slot: opened.slot }).catch(() => {}); // the person went to another place
      let state = fromSnapshot(opened.snapshot);
      for (const { method, params: p } of early.list) {
        if (p.slot !== state.slot) continue;
        state =
          method === "session/prompt" ? prompt(state, p as SessionPromptParams) : method === "session/queue_changed" ? queueChanged(state, p as SessionQueueChangedParams) : reduce(state, p as SessionEventParams);
      }
      dropWaiters(); // before the slot changes: what is pending was asked of the old one
      arrive?.();
      slotOpened(state.sessionId, state.slot, opened.attached);
      if (!opened.attached) queueLost(state.slot);
      slot.setState(state);
      this.slotsGone = false;
      this.others.delete(state.slot);
      this.sayChat(state.sessionId);
    } finally {
      if (this.early === early) this.early = null;
    }
  }

  /** The engine that had the slot on screen is gone, so its slots are. */
  private slotsGone = false;

  private sayChat(id: string): void {
    this.deps.setSession?.(id, this.many && this.shown !== HOME ? this.shown : undefined);
    if (this.deps.place) sayShown(id);
  }

  private async loadCatalogs(client: WireClient): Promise<void> {
    await this.readCatalogs(client);
    await this.refreshSessions();
  }

  /** A setting was saved, here or in another window: the `/`, `@` and model lists as the files are now. */
  refreshCatalogs(): void {
    if (this.client) void this.readCatalogs(this.client).catch(() => {});
  }

  private async readCatalogs(client: WireClient): Promise<void> {
    const [commands, models, agents] = await Promise.all([
      client.request<{ commands: CommandInfo[] }>("commands/list", {}),
      client.request<ModelsListResult>("models/list", {}),
      client.request<AgentsListResult>("agents/list", {}),
    ]);
    if (this.client !== client) return; // another place is on screen by now
    this.setCommands(commands.commands);
    app.setState({ models: models.models, favorites: models.favorites ?? [], agents: agents.agents, subagents: agents.subagents ?? [] });
  }

  private setCommands(list: CommandInfo[]): void {
    app.setState({ commands: withPageCommands(list, { attach: !!app.getState().attach, terminal: !!terminals.terminals.getState().info }) });
  }

  /** A chooser opened: a provider's live list can arrive after the connection (T93-001). */
  async refreshModels(): Promise<void> {
    try {
      const client = this.client;
      const m = await client?.request<ModelsListResult>("models/list", {});
      if (m && client === this.client) app.setState({ models: m.models, favorites: m.favorites ?? [] });
    } catch (error) {
      if (!(error instanceof ClosedError)) toast(errorText(error), "error");
    }
  }

  async refreshSessions(query = app.getState().query): Promise<void> {
    const { client, shown } = this;
    if (!client) return;
    app.setState({ query });
    const result = await client.request<SessionListResult>("session/list", query ? { query } : {});
    const engine = this.pool.get(shown);
    if (this.many && engine) {
      void this.refreshPlaces().catch(() => {});
      if (!query) this.takeChats(shown, engine, result.sessions);
      else void this.readChats(shown, engine).catch(() => {});
    }
    if (app.getState().query !== query || this.client !== client) return;
    // No event carries a new title: another window's rename of the open chat is read off the list.
    const title = (list: SessionSummary[]) => list.find((s) => s.id === slot.getState().sessionId)?.title;
    const [was, now] = [title(app.getState().sessions), title(result.sessions)];
    app.setState({ sessions: result.sessions });
    if (was !== undefined && now && now !== was) slot.setState((s) => ({ ...s, title: now }));
  }

  /** Give any chat a title, open or not; throws. The chat's own engine does it, and wakes for it. */
  async renameChat(id: string, title: string): Promise<void> {
    const client = this.many ? await this.at(placeOfChat(places.getState(), id) ?? this.shown) : this.client;
    if (!client) throw new ClosedError();
    await sessionRename(client, { id, title });
    app.setState((s) => ({ ...s, sessions: s.sessions.map((c) => (c.id === id ? { ...c, title } : c)) }));
    if (slot.getState().sessionId === id) slot.setState((s) => ({ ...s, title }));
    await this.refreshPlaces().catch(() => {});
  }

  /** What a place's chats do now, for its rows and for what runs. */
  private async readChats(id: PlaceId, engine: Awake): Promise<void> {
    const { sessions } = await engine.client.request<SessionListResult>("session/list", {});
    this.takeChats(id, engine, sessions);
  }

  private takeChats(id: PlaceId, engine: Awake, sessions: SessionSummary[]): void {
    if (this.pool.get(id) !== engine) return;
    const chats = Object.fromEntries(sessions.flatMap((s) => (s.state ? [[s.id, s.state]] : [])));
    setLive(id, { chats });
  }

  private reading: Promise<void> | null = null;
  private stale = false;

  /** Reads the list again; asked while it is read, it is read once more. */
  refreshPlaces(): Promise<void> {
    if (!this.many) return Promise.resolve();
    this.stale = true;
    return (this.reading ??= (async () => {
      try {
        while (this.stale) {
          this.stale = false;
          places.setState({ list: await this.request<PlacesListResult>("places/list", {}) });
        }
      } finally {
        this.reading = null;
      }
    })());
  }

  async editPlace(id: PlaceId, op: PlaceEdit): Promise<void> {
    await this.request("places/edit", { id, op });
    await this.refreshPlaces();
  }

  /** The page's own chooser, in a browser; it asks the engine itself. */
  private choose(how: Pick<Choosing, "move" | "find" | "cancel" | "done">): void {
    const { list, folders } = places.getState();
    if (list && folders) this.deps.choose?.({ client: this, places: list, browse: folders.browse, ...how });
  }

  /** What was chosen, for the sheet that asked. */
  private keepPicked(picked: Picked): void {
    void this.refreshPlaces()
      .catch(() => {})
      .then(() => places.setState({ picked }));
  }

  openFolder(cancel?: () => void): void {
    if (this.deps.place) askPicker("open");
    else this.choose({ cancel, done: ({ id }) => this.go(id) });
  }

  chooseForMove(cancel?: () => void): void {
    if (this.deps.place) askPicker("move");
    else this.choose({ move: true, cancel, done: (place) => this.keepPicked({ for: "move", place }) });
  }

  findFolder(id: PlaceId, cancel?: () => void): void {
    if (this.deps.place) askPicker({ find: id });
    else this.choose({ find: projectOf(places.getState(), id), cancel, done: (place) => this.keepPicked({ for: "find", place }) });
  }

  /** A word of the app's window (SIDEBAR.md §7.3). */
  heed(w: Word): void {
    if ("place" in w) {
      // Of a place this page has no connection to.
      if (w.end.end === "stopped") setLive(w.place, { state: "stopped", detail: w.end.detail, chats: {} });
    } else if ("elsewhere" in w) places.setState({ elsewhere: w.elsewhere });
    else if ("go" in w) this.go(w.go);
    else if (w.for !== "open") {
      this.keepPicked("id" in w.picked ? { for: w.for, place: w.picked } : { for: w.for, why: w.picked.why });
    } else if ("id" in w.picked) this.go(w.picked.id);
    else toast(notOpened(w.picked.why), "error");
  }

  /** A folder was opened: its project is on the list, and a new chat of it on screen. */
  private go(id: PlaceId): void {
    // While it connects, `connect` goes there: before a first chat, or after it.
    this.goFirst = this.connecting || !this.pool.has(HOME) ? id : null;
    if (this.goFirst) return;
    openPage(null);
    void this.refreshPlaces()
      .catch(() => {})
      .then(() => this.newChat(id));
  }

  /** The chat that moves: its engine closes it, and the page does not open it again there. */
  private moving: { chat: string; closed: boolean } | null = null;

  async moveChat(chat: string, to: PlaceId): Promise<void> {
    const moving = { chat, closed: false };
    this.moving = moving;
    try {
      await this.request("session/move", { session: chat, to });
      await this.refreshPlaces().catch(() => {});
      if (slot.getState().sessionId === chat) await this.leaveFor({ resume: chat }, to);
    } catch (error) {
      if (moving.closed && slot.getState().sessionId === chat && this.client) await this.open(this.client, { resume: chat }).catch(() => this.client && this.open(this.client, {}).catch(() => {}));
      throw error;
    } finally {
      this.moving = null;
    }
  }

  async openChat(id: string): Promise<void> {
    const s = places.getState();
    if (s.elsewhere.includes(id)) {
      askForward(id);
      return toast(ELSEWHERE);
    }
    const place = placeOfChat(s, id) ?? s.shown;
    if (id === slot.getState().sessionId) return;
    if (place === s.shown && this.client) return void (await this.op({ type: "load_session", id }));
    await this.leaveFor({ resume: id }, place).catch((e) => toast(errorText(e), "error"));
  }

  /** The app's chats that work on while another one is on screen: this page stays with them until they are done, so that
   * the window knows what it would stop. */
  private readonly others = new Map<string, SlotState>();

  private other(method: string, params: unknown): void {
    const id = (params as { slot?: string } | undefined)?.slot ?? "";
    const s = this.others.get(id);
    if (!s) return;
    const client = this.client;
    if (method === "session/closed") return void this.others.delete(id);
    if (method === "session/resync") {
      this.request<AttachResult>("session/attach", { slot: id }).then(
        (r) => client === this.client && r.mode === "snapshot" && this.others.has(id) && this.keep(fromSnapshot(r.snapshot)),
        () => this.others.delete(id),
      );
    } else if (method === "session/prompt") this.keep(prompt(s, params as SessionPromptParams));
    else if (method === "session/queue_changed") this.keep(queueChanged(s, params as SessionQueueChangedParams));
    else if (method === "session/event") this.keep(reduce(s, params as SessionEventParams));
  }

  private keep(s: SlotState): void {
    if (works(s) || s.pending.length || s.waiting.length || s.steering.length) return void this.others.set(s.slot, s);
    this.others.delete(s.slot);
    const client = this.client;
    // Not while a chat opens: it may be this one.
    void this.settled().then(() => slot.getState().slot !== s.slot && client?.request("session/detach", { slot: s.slot }).catch(() => {}));
  }

  /** Tells the window what runs. Called where the wire's lines are handled, never from a store's listener: those wait
   * for a frame, and a hidden window draws none (DA7). */
  sayRunning(): void {
    sayRunning(this.running());
  }

  running(): Running {
    const chats = [slot.getState(), ...this.others.values()];
    const here = {
      turns: chats.filter(works).length,
      terminals: liveTerminals().length,
      waiting: chats.some((s) => s.pending.length > 0),
    };
    const { many, live, shown } = places.getState();
    if (!many) return here;
    // The chats this page follows are known sooner than the lists say; every other one is as its engine's list has it.
    const followed = new Set(chats.map((s) => s.sessionId));
    const runs = new Set(here.turns ? [shown] : []);
    for (const [id, { chats: rows }] of Object.entries(live))
      for (const [chat, state] of Object.entries(rows)) {
        if (state === "failed" || (id === shown && followed.has(chat))) continue;
        here.turns += 1;
        here.waiting ||= state === "waiting";
        runs.add(id);
      }
    for (const [id, engine] of this.pool) if (id !== shown) here.terminals += engine.terminals.size;
    return { ...here, places: [...runs].sort() };
  }

  /** The question before the update named the turns that run here, so the window need not ask about them again. */
  private told = false;

  /** The person's yes in the app: the engine decides the version, installs it and says how it ended (UPDATE.md §5.4). */
  startUpdate(told: boolean): void {
    const now = app.getState().update;
    const client = this.pool.get(HOME)?.client;
    if (!now || !client || (now.state !== "new" && now.state !== "unchecked")) return;
    this.told = told;
    app.setState({ update: { state: "updating", version: now.version, lines: [] } });
    this.askUpdate(client, now.version);
  }

  private askUpdate(client: WireClient, version: string): void {
    // The end may be here before the answer is: only an update that still goes on is changed.
    const mine = () => app.getState().update?.state === "updating" && this.pool.get(HOME)?.client === client;
    const still = (update: UpdateState) => mine() && app.setState({ update });
    updateStart(client).then(
      (r) => still({ state: "updating", version: r.version, lines: [] }),
      (error) => {
        const reason = error instanceof RpcError ? (error.data as { reason?: UpdateRefusal } | undefined)?.reason : undefined;
        if (reason === "up_to_date") still({ state: "current" });
        else if (reason === "could_not_check") still({ state: "unchecked", version });
        else if (reason === "restart") still({ state: "restart" });
        else if (reason === "running") this.setTimer(() => mine() && this.askUpdate(client, version), BUSY_MS);
        else still({ state: "failed", version, lines: [] });
      },
    );
  }

  private updated({ ok, version, lines }: UpdateEndedParams): void {
    app.setState({ update: { state: ok ? "installed" : "failed", version, lines } });
    if (ok) openAgain(this.told);
  }

  private heard(id: PlaceId, engine: Awake, method: string, params: unknown): void {
    if (engine.client === this.client) return this.notified(method, params);
    // A place that is not on screen. Its chat may be opening; else only what its rows and the window need is taken.
    if (this.early?.client === engine.client && (method === "session/prompt" || method === "session/queue_changed" || method === "session/event")) {
      this.early.list.push({ method, params: params as SessionEventParams });
    } else if (method === "host/sessions_changed") {
      void this.readChats(id, engine).catch(() => {});
      void this.refreshPlaces().catch(() => {});
    } else if (method === "terminal/exit") engine.terminals.delete((params as { id: string }).id);
    else if (method === "update/ended" && id === HOME) this.updated(params as UpdateEndedParams);
  }

  private notified(method: string, params: unknown): void {
    const early = this.early?.client === this.client ? this.early?.list : undefined;
    if (method.startsWith("terminal/")) return terminals.notified(method, params);
    this.other(method, params);
    switch (method) {
      case "session/prompt": {
        const p = params as SessionPromptParams;
        if (early) return void early.push({ method, params: p });
        if (p.slot === slot.getState().slot) slot.setState((s) => prompt(s, p));
        return;
      }
      case "session/queue_changed": {
        const p = params as SessionQueueChangedParams;
        if (early) return void early.push({ method, params: p });
        if (p.slot !== slot.getState().slot) return;
        slot.setState((s) => queueChanged(s, p));
        queueTold(p);
        return;
      }
      case "session/event": {
        const p = params as SessionEventParams;
        if (early) return void early.push({ method, params: p });
        if (p.slot !== slot.getState().slot) return;
        const before = slot.getState();
        const e = p.event;
        const waiter = e.type === "command_reply" ? takeWaiter(e) : undefined;
        slot.setState((s) => {
          const next = reduce(s, { seq: p.seq, event: e });
          // A reply a page asked for goes to the page, not the transcript (UI7d); its seq still counts.
          // One that goes back draws no reply, and may mark a row.
          return waiter && !(e.type === "command_reply" && GOES_BACK.includes(e.name)) ? { ...next, blocks: s.blocks } : next;
        });
        if (waiter && e.type === "command_reply") waiter.resolve(e);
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
        if (this.moving?.chat === p.session_id) return void (this.moving.closed = true);
        void this.open(this.client, { resume: p.session_id }).catch((e) => toast(errorText(e), "error"));
        return;
      }
      case "update/ended":
        return this.updated(params as UpdateEndedParams);
      case "host/sessions_changed":
        void this.refreshSessions().catch(() => {});
        return;
      case "settings/changed": {
        // Sent to every other paired window after a write (SETTINGS-UI.md §6.5). The setting's name in the file is for
        // Details only (Q7), so the toast does not list the keys.
        const p = params as SettingsChangedParams;
        app.setState({ settingsRev: p.rev });
        this.refreshCatalogs();
        if (OFFERED.some((key) => p.keys.includes(key))) this.renew();
        toast(p.keys.length === 1 ? "A setting was changed in another window." : "Settings were changed in another window.");
        return;
      }
    }
  }

  /** Errors also toast; a newly loaded session's id goes to the address. */
  private afterEvent(p: SessionEventParams, sessionBefore: string): void {
    const e = p.event;
    // A startup line is drawn once in the transcript, not toasted as an error.
    if (e.type === "error" && !startupLine(e.message) && e.message !== ONE_AT_A_TIME && !saidOf(e.message)) toast(e.message, "error");
    else if (e.type === "session_loaded" && e.session_id !== sessionBefore) this.sayChat(e.session_id);
    // A session's file is written by its first turn and its time changes with each one; the host announces only
    // opens and switches (UI11 found a new chat missing from the list until the next switch).
    else if (e.type === "turn_finished") void this.refreshSessions().catch(() => {});
  }

  /** Places with work whose connection was lost, not ended: connected again with the rest. */
  private readonly lost = new Set<PlaceId>();

  private closed(id: PlaceId, engine: Awake, error: ClosedError): void {
    if (this.pool.get(id) !== engine) return;
    this.pool.delete(id);
    const { end } = error;
    const worked = Object.values(places.getState().live[id]?.chats ?? {}).some((c) => c !== "failed");
    if (this.many) setLive(id, end?.end === "stopped" ? { state: "stopped", detail: end.detail, chats: {} } : null);
    const shown = id === this.shown;
    if (shown) {
      this.client = null;
      terminals.disconnected();
    }
    if (this.stopped) return;
    if (!shown && id !== HOME) return void (!end && worked && this.lost.add(id));
    if (shown && end?.end === "asleep") {
      // Its parent ended it while nothing ran; the chat on screen wakes it.
      this.slotsGone = true;
      connection.setState({ status: "connecting", message: undefined });
      return void this.connect();
    }
    if (inApp || end) return this.ended(id, end ?? { end: "stopped", detail: "" });
    if (this.renewing) {
      // Nothing was lost, so nothing is said.
      this.renewing = false;
      return void this.connect();
    }
    if (error.code === 1008) {
      connection.setState({ status: "unpaired", retry: undefined, message: "hae serve refused this browser. Open a new link." });
      return;
    }
    this.scheduleReconnect();
  }

  /** The engine on screen, or the home engine, which serves the whole page, is gone. It is started again by the person
   * only (DESKTOP-APP.md §3.1). */
  private ended(id: PlaceId, how: PlaceEnd): void {
    const end: End = how.end === "stopped" || how.end === "version" ? how : { end: "stopped", detail: "" };
    // The installer is stopped with its engine.
    const { update } = app.getState();
    if (id === HOME && update?.state === "updating") app.setState({ update: { ...update, state: "failed" } });
    if (id === this.shown) this.endChat();
    connection.setState({ status: end.end === "version" ? "outdated" : "stopped", end, message: undefined, retry: undefined });
    if (end.end === "version") openPage(null);
  }

  private endChat(): void {
    const s = slot.getState();
    const drawn = s.starting ? s.blocks.filter((b) => b.kind === "user").slice(-1) : [];
    // A waiting message being changed comes back by its own way (`views/Queue.tsx`), as it was typed.
    const changed = changing.getState().list.filter((c) => c.slot === s.slot && c.text !== c.was);
    const waiting = s.waiting.filter((p) => !changed.some((c) => c.seq === p.seq));
    const unsent = [...drawn, ...s.steering, ...waiting].map((p) => p.text).join("\n\n");
    // The next engine counts its chats from the start: what was open in another one must not meet a new chat.
    changing.setState(({ list }) => ({ list: list.filter((c) => c.slot === s.slot) }));
    queueLost(s.slot);
    this.others.clear();
    this.slotsGone = this.many;
    dropWaiters();
    terminals.serverStopped();
    slot.setState(engineEnded);
    // What was queued never went: back to the editor, unless something else is there.
    if (unsent) window.dispatchEvent(new CustomEvent<Compose>("hae:compose", { detail: { text: unsent, ifEmpty: true } }));
  }

  /** "Start again" under "The engine stopped": the home engine first, if it is the one that is gone. */
  async startAgain(): Promise<void> {
    if (connection.getState().status !== "stopped") return;
    await this.startPlace(this.pool.has(HOME) ? this.shown : HOME);
  }

  async startPlace(id: PlaceId): Promise<void> {
    const here = id === HOME || id === this.shown;
    if (here) connection.setState({ status: "connecting", message: undefined });
    // In a browser its parent starts it for the connection.
    if (!inApp || (await startEngine(this.deps.place && id))) {
      setLive(id, null);
      if (here) return void (await this.connect());
      return void (await this.at(id).catch((e) => toast(errorText(e), "error")));
    }
    if (here) connection.setState({ status: "stopped" });
    toast("The engine did not start. Quit Haecceity and open it again.", "error");
  }

  private scheduleReconnect(): void {
    if (this.timer !== null) return; // several places were lost at once
    const delay = backoff(this.attempt);
    const now = (this.deps.now ?? Date.now)();
    this.attempt += 1;
    connection.setState({ status: "reconnecting", retry: { attempt: this.attempt, at: now + delay }, message: undefined });
    this.timer = this.setTimer(() => {
      this.timer = null;
      void this.connect();
    }, delay);
  }

  /** "Retry now" in the banner. */
  retryNow(): void {
    if ((this.client && this.pool.has(HOME)) || this.stopped) return;
    if (this.timer) clearTimeout(this.timer as ReturnType<typeof setTimeout>);
    this.timer = null;
    void this.connect();
  }

  /** Connect again at once: what `initialize` offers changed (`terminal.enabled` applies now). */
  renew(): void {
    // The app's engine takes one page once, and a page loaded again stops what runs: the person does it, and is asked.
    if (inApp) return toast("Terminals in the page change when you choose View › Reload.");
    this.renewing = !!this.client;
    this.client?.close();
  }

  stop(): void {
    this.stopped = true;
    if (this.timer) clearTimeout(this.timer as ReturnType<typeof setTimeout>);
    for (const { client } of [...this.pool.values()]) client.close();
  }

  /** A wire request to the place on screen (pages: `trust/list`), or to the home engine for what only it answers;
   * throws `RpcError` or `ClosedError`. An answer that comes once another place is on screen is of no use to it. */
  async request<T>(method: string, params: unknown): Promise<T> {
    const lobby = this.many && (/^(places|folders)\//.test(method) || method === "session/move");
    const client = lobby ? this.pool.get(HOME)?.client : this.client;
    if (!client) throw new ClosedError();
    const answer = await client.request<T>(method, params);
    if (this.many && !lobby && this.client !== client) throw new Error("You went to another project before the answer came.");
    return answer;
  }

  /** Send `op` to this tab's slot and let the caller word a refusal (cards and pages); throws `RpcError`. */
  async send(op: Op): Promise<void> {
    const s = slot.getState();
    if (!this.client || !s.slot) throw new ClosedError();
    await this.client.request("session/op", { slot: s.slot, op });
  }

  /** A new text for a waiting prompt, or null to withdraw it; throws `RpcError`. The answer says only that it was asked:
   * the row changes on `session/queue_changed`. */
  async changeQueued(seq: number, text: string | null): Promise<void> {
    const s = slot.getState();
    if (!this.client || !s.slot) throw new ClosedError();
    await queueEdit(this.client, { slot: s.slot, seq, ...(text !== null && { text }) });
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
      if (this.many && op.type === "load_session" && refusal(error) === "not_here") {
        // of another place than this page thought (it moved, or another window's list is newer)
        await this.refreshPlaces().catch(() => {});
        const place = placeOfChat(places.getState(), op.id);
        if (place && place !== this.shown) return this.leaveFor({ resume: op.id }, place).then(() => true, (e) => (toast(errorText(e), "error"), false));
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
  async newChat(place?: PlaceId): Promise<void> {
    await this.leaveFor({}, place).catch((e) => toast(errorText(e), "error"));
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
  private leaveFor(params: SessionOpenParams, place?: PlaceId): Promise<void> {
    const done: Promise<void> = (this.leaving ?? Promise.resolve())
      .catch(() => {})
      .then(async () => {
        if (place && place !== this.shown) return this.change(place, params);
        const client = this.client;
        if (!client) return;
        const s = slot.getState();
        if (s.slot && inApp && (works(s) || s.pending.length)) this.others.set(s.slot, s);
        else if (s.slot) await client.request("session/detach", { slot: s.slot }).catch(() => {});
        await this.open(client, params);
      })
      .finally(() => {
        if (this.leaving === done) this.leaving = null;
      });
    this.leaving = done;
    return done;
  }

  /** Another place comes on screen. The chat that is left is left only once the other one is here; its turn goes on, and
   * its engine's list says so. */
  private async change(id: PlaceId, params: SessionOpenParams): Promise<void> {
    const leave = () => {
      const [client, slots] = [this.client, [slot.getState().slot, ...this.others.keys()]];
      return () => slots.forEach((s) => s && void client?.request("session/detach", { slot: s }).catch(() => {}));
    };
    let engine: Awake;
    try {
      engine = await this.wake(id);
    } catch (error) {
      const { end } = error as ClosedError;
      if (end?.end !== "stopped") throw new Error(this.why(id, error));
      // It died: it is shown so, and Start again opens what was asked for.
      const left = leave();
      dropWaiters();
      this.show(id, null);
      slot.setState(emptySlot);
      left();
      this.want = params;
      const p = projectOf(places.getState(), id);
      return connection.setState({ status: "stopped", end, project: p && { root: p.path, name: p.name }, message: undefined, retry: undefined });
    }
    let left = () => {};
    await this.open(engine.client, params, () => {
      left = leave();
      this.show(id, engine);
    });
    left();
    void this.arrived(engine).catch((e) => e instanceof ClosedError || toast(errorText(e), "error"));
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
    if (tooBig(line)) {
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
        if (action.op.type === "command" && action.op.name === "btw" && action.op.args.trim()) {
          const question = action.op.args.trim();
          slot.setState((s) => askedAside(s, question));
          void this.op(action.op).then((ok) => ok || slot.setState((s) => unaskedAside(s, question)));
          return true;
        }
        if (action.echo && !busy) {
          const starts = action.op.type !== "command";
          slot.setState((s) => userInput(s, line.trim(), !starts));
        }
        if (action.op.type === "run_command" && attachments.length) void this.op({ ...action.op, ...carried }).then((ok) => ok || refused?.());
        else void this.op(action.op);
        return true;
      case "web":
        return actions.run(action.name, action.args, this);
    }
  }
}

/** Over the host's limit for one message. */
export const tooBig = (line: string): boolean =>
  line.length > (MAX_MESSAGE_BYTES - 1024) / 6 && new TextEncoder().encode(JSON.stringify(line)).length > MAX_MESSAGE_BYTES - 1024;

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

/** Whether a reply can be the answer to what was asked; without it any reply of the name is. */
export type Mine = (e: CommandReplyEvent) => boolean;
type Waiter = { resolve: (e: CommandReplyEvent) => void; reject: (error: unknown) => void; mine?: Mine };
const waiters = new Map<string, Waiter[]>();

/** The slot is replaced: a reply asked of the old one never comes, and its waiter would take the next one of its name
 * (T115-005: Settings stayed on "Reading the settings…"). */
function dropWaiters(): void {
  const pending = [...waiters.values()].flat();
  waiters.clear();
  for (const w of pending) w.reject(new ClosedError());
}

function takeWaiter(e: CommandReplyEvent): Waiter | undefined {
  const list = waiters.get(e.name);
  const at = list?.findIndex((w) => !w.mine || w.mine(e)) ?? -1;
  if (!list || at < 0) return undefined;
  const [first] = list.splice(at, 1);
  if (!list.length) waiters.delete(e.name);
  return first;
}

/** Run the engine command `/name args` for a page: its reply comes back here and stays out of the transcript. */
export async function commandFor(controller: Controller, name: string, args = "", mine?: Mine): Promise<CommandReplyEvent> {
  return new Promise((resolve, reject) => {
    const waiter: Waiter = { resolve, reject, mine };
    const list = waiters.get(name) ?? [];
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
export function commandInTurn(controller: Controller, name: string, args = "", mine?: Mine): Promise<CommandReplyEvent> {
  const next = (lines.get(name) ?? Promise.resolve()).then(() => commandFor(controller, name, args, mine));
  lines.set(name, next.catch(() => {}));
  return next;
}

/** What the web front end does for its own commands (the views supply panels and focus). */
export interface WebActions {
  run(name: string, args: string, controller: Controller): boolean;
}

export function errorText(error: unknown): string {
  if (error instanceof RpcError) return error.message;
  if (error instanceof ClosedError) return inApp ? "The engine stopped." : "The connection to hae serve closed.";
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
