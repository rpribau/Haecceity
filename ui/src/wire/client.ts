// The wire client (WIRE-V1.md): JSON-RPC 2.0 over one WebSocket, one message per text frame, client-chosen ids,
// `initialize` first with the paired token, and the per-slot `seq` bookkeeping a reconnect needs (§6). Reconnect with
// backoff arrives with UI7c.
import type {
  AttachDropParams,
  AttachPutParams,
  AttachPutResult,
  BlobGetParams,
  BlobGetResult,
  CatalogAddParams,
  CatalogAddResult,
  CatalogGetParams,
  CatalogGetResult,
  CatalogRemoveParams,
  CatalogRemoveResult,
  CatalogSearchParams,
  CatalogSearchResult,
  Empty,
  InitializeParams,
  InitializeResult,
  JsonValue,
  Notification,
  RpcError as RpcErrorBody,
  SessionEventParams,
  SessionQueueEditParams,
  SessionRenameParams,
  SetupLocalResult,
  SetupModelsParams,
  SetupKeyRemoveParams,
  SetupKeyRemoveResult,
  SetupKeySetParams,
  SetupKeySetResult,
  SetupModelsResult,
  SetupStatusResult,
  SecretRemoveParams,
  SecretSetParams,
  SecretSetResult,
  SettingsConfirmParams,
  SettingsFileParams,
  SettingsGetParams,
  SettingsGetResult,
  SettingsSeenParams,
  SettingsSetParams,
  SettingsSetResult,
  SettingsUndoParams,
  SignInStartParams,
  SignInStartResult,
  SignInStatusParams,
  SignInStatusResult,
  SkillInstallParams,
  SkillInstallResult,
  TeamExportParams,
  TeamExportResult,
  UpdateStartResult,
} from "../gen";
import { WIRE_VERSION } from "../gen/methods";
import { inApp } from "./app";
import { endOf, type PlaceEnd } from "./places";

/** The codes of WIRE-V1 §7 the client acts on (the generated types carry no constants). */
export const ErrorCode = {
  NotInitialized: -32001,
  IncompatibleWire: -32002,
  Unauthorized: -32003,
  MethodNotFound: -32601,
  /** `catalog/*` refused; `data.reason` is a `CatalogRefusal` (0.3.1 §2.1). */
  CatalogRefused: -32021,
  /** `setup/key_set` or `setup/key_remove` refused; `data.reason` is a `SetupRefusal` (0.3.1 §2.2). */
  SetupRefused: -32022,
  /** `settings/*`, `secrets/*`, `signin/*`, `skills/install` refused; `data.reason` is a `SettingsRefusal` (0.3.2 §8). */
  SettingsRefused: -32023,
} as const;

export type RpcNotification = Notification;

/** What the client needs of a WebSocket (the browser's, or a test double). */
export interface SocketLike {
  readonly readyState: number;
  send(data: string): void;
  close(code?: number, reason?: string): void;
  onopen: ((event: unknown) => void) | null;
  onmessage: ((event: { data: unknown }) => void) | null;
  /** `end`: in the app, why the engine's lines ended. */
  onclose: ((event: { code?: number; reason?: string; end?: PlaceEnd }) => void) | null;
  onerror: ((event: unknown) => void) | null;
}

export type SocketFactory = (url: string) => SocketLike;

/** A JSON-RPC error answer. */
export class RpcError extends Error {
  constructor(
    readonly code: number,
    message: string,
    readonly data?: unknown,
  ) {
    super(message);
    this.name = "RpcError";
  }
}

/** The connection closed (or never opened); pending requests fail with this. */
export class ClosedError extends Error {
  constructor(
    readonly code?: number,
    readonly end?: PlaceEnd,
  ) {
    super(inApp ? "the engine stopped" : "the connection to hae serve closed");
    this.name = "ClosedError";
  }
}

const MAX_IN_FLIGHT = 64; // WIRE §2
/** The host's limit on one message (`hae-serve` `MAX_MESSAGE_BYTES`); a larger one closes the socket (1009). */
export const MAX_MESSAGE_BYTES = 4 * 1024 * 1024;
/** The words for a message over the limit (UI.md §11 row 57): refused in the page, the connection kept. */
export const TOO_BIG = `That message is over the 4 MiB limit${inApp ? "" : " of hae serve"}, so it was not sent. Shorten it, or save the text to a file in the project and name the file.`;

/** The slot fields of an answer; every other field stays as it came. */
type Slots = { slot?: unknown; snapshot?: { slot?: unknown }; sessions?: { live_slot?: unknown }[] };

type Pending = { resolve: (value: unknown) => void; reject: (error: Error) => void };

export class WireClient {
  private nextId = 1;
  private readonly pending = new Map<number, Pending>();
  private readonly lastSeq = new Map<string, number>();
  private readonly listeners = new Set<(n: RpcNotification) => void>();
  private readonly closeListeners = new Set<(error: ClosedError) => void>();
  private closed: ClosedError | null = null;
  private readonly prefix: string;

  /** `place`: a project beside others. Each engine names its slots from `s1`, so the page has them with the place's id in
   * front: what was meant for a chat of one place can never reach a chat of another. */
  constructor(
    private readonly socket: SocketLike,
    place = "",
  ) {
    this.prefix = place && `${place}:`;
    socket.onmessage = (event) => {
      if (typeof event.data === "string") this.receive(event.data);
    };
    socket.onclose = (event) => this.fail(new ClosedError(event.code, event.end ?? endOf(event.reason)));
    socket.onerror = () => {};
  }

  /** Open `url`; resolves once the socket is open. */
  static open(url: string, factory: SocketFactory = (u) => new WebSocket(u) as unknown as SocketLike, place = ""): Promise<WireClient> {
    return new Promise((resolve, reject) => {
      const socket = factory(url);
      socket.onopen = () => resolve(new WireClient(socket, place));
      socket.onclose = (event) => reject(new ClosedError(event.code, event.end ?? endOf(event.reason)));
      socket.onerror = () => {};
    });
  }

  request<T>(method: string, params?: unknown): Promise<T> {
    if (this.closed) return Promise.reject(this.closed);
    if (this.pending.size >= MAX_IN_FLIGHT) return Promise.reject(new Error("too many requests in flight"));
    const slot = (params as { slot?: unknown } | undefined)?.slot;
    if (this.prefix && typeof slot === "string") {
      if (!slot.startsWith(this.prefix)) return Promise.reject(new RpcError(-32004, "That chat is of another project."));
      params = { ...(params as object), slot: slot.slice(this.prefix.length) };
    }
    const id = this.nextId++;
    const frame = JSON.stringify({ jsonrpc: "2.0", id, method, params });
    // The host would close the socket on it; refuse it here and keep the connection.
    if (frame.length > MAX_MESSAGE_BYTES / 4 && new TextEncoder().encode(frame).length > MAX_MESSAGE_BYTES) return Promise.reject(new Error(TOO_BIG));
    return new Promise<T>((resolve, reject) => {
      this.pending.set(id, { resolve: resolve as (value: unknown) => void, reject });
      this.socket.send(frame);
    });
  }

  private named<T>(v: T): T {
    const named = (slot: unknown) => (typeof slot === "string" ? this.prefix + slot : slot);
    if (!this.prefix || typeof v !== "object" || v === null) return v;
    const m = { ...v } as Slots;
    if (m.slot !== undefined) m.slot = named(m.slot);
    if (m.snapshot) m.snapshot = { ...m.snapshot, slot: named(m.snapshot.slot) };
    if (Array.isArray(m.sessions)) m.sessions = m.sessions.map((s) => ({ ...s, live_slot: named(s.live_slot) }));
    return m as T;
  }

  /** Every server notification; a `session/event` arrives only once per (slot, seq). */
  onNotification(listener: (n: RpcNotification) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  onClose(listener: (error: ClosedError) => void): () => void {
    this.closeListeners.add(listener);
    return () => this.closeListeners.delete(listener);
  }

  /** The last `seq` seen for `slot` (what `session/attach { after_seq }` sends after a reconnect). */
  seq(slot: string): number | undefined {
    return this.lastSeq.get(slot);
  }

  close(): void {
    this.socket.close(1000);
    this.fail(new ClosedError(1000));
  }

  private receive(text: string): void {
    let message: unknown;
    try {
      message = JSON.parse(text);
    } catch {
      return; // not JSON: ignored, the server never sends it
    }
    if (typeof message !== "object" || message === null || Array.isArray(message)) return;
    const m = message as { id?: unknown; method?: unknown; result?: unknown; error?: RpcErrorBody; params?: unknown };
    if (typeof m.id === "number") {
      const waiting = this.pending.get(m.id);
      if (!waiting) return;
      this.pending.delete(m.id);
      if (m.error) waiting.reject(new RpcError(m.error.code, String(m.error.message), m.error.data));
      else waiting.resolve(this.named(m.result));
      return;
    }
    if (typeof m.method !== "string") return;
    const params = this.named(m.params);
    if (m.method === "session/event") {
      const p = params as SessionEventParams | undefined;
      if (!p || typeof p.slot !== "string" || typeof p.seq !== "number") return;
      if (p.seq <= (this.lastSeq.get(p.slot) ?? 0)) return; // replay overlap: already seen
      this.lastSeq.set(p.slot, p.seq);
    }
    const notification = { jsonrpc: "2.0", method: m.method, params: params as JsonValue } as const;
    for (const listener of [...this.listeners]) listener(notification);
  }

  private fail(error: ClosedError): void {
    if (this.closed) return;
    this.closed = error;
    for (const waiting of this.pending.values()) waiting.reject(error);
    this.pending.clear();
    for (const listener of [...this.closeListeners]) listener(error);
  }
}

export const CLIENT_INFO = { name: "hae-web", version: "0.3.2-dev" };

/** Open the socket and send `initialize` with the token (WIRE §3), which the app has not. A refused token is
 * `RpcError(-32003)`. */
export async function connect(
  url: string,
  token: string | undefined,
  factory?: SocketFactory,
  place?: string,
): Promise<{ client: WireClient; info: InitializeResult }> {
  const client = await WireClient.open(url, factory, place);
  const params: InitializeParams = {
    wire: WIRE_VERSION,
    token,
    client: CLIENT_INFO,
    capabilities: { interactive: true, trust_screen: true },
  };
  try {
    const info = await client.request<InitializeResult>("initialize", params);
    if (info.wire !== WIRE_VERSION) throw new RpcError(ErrorCode.IncompatibleWire, `server speaks wire ${info.wire}`);
    return { client, info };
  } catch (error) {
    client.close();
    throw error;
  }
}

/** Reconnect delay after `attempt` failures (WIRE §6 client duty): 0.5 s doubling to 8 s. */
export function backoff(attempt: number): number {
  return Math.min(500 * 2 ** attempt, 8000);
}

/** The WebSocket URL of the server that served this page (one canonical origin, UI.md §3.3). */
export function socketUrl(location: { host: string }): string {
  return `ws://${location.host}/ws`;
}

// 0.3.1 (B0, §2.2): the catalog and set-up verbs, typed once here so the pages (MC4, FR4) only call them.
/** Anything that sends a request: a `WireClient`, or a test double. */
export type Requester = Pick<WireClient, "request">;

export const catalogSearch = (c: Requester, params: CatalogSearchParams) =>
  c.request<CatalogSearchResult>("catalog/search", params);
export const catalogGet = (c: Requester, params: CatalogGetParams) => c.request<CatalogGetResult>("catalog/get", params);
export const catalogAdd = (c: Requester, params: CatalogAddParams) => c.request<CatalogAddResult>("catalog/add", params);
export const catalogRemove = (c: Requester, params: CatalogRemoveParams) =>
  c.request<CatalogRemoveResult>("catalog/remove", params);
export const setupStatus = (c: Requester) => c.request<SetupStatusResult>("setup/status", {});
export const setupLocal = (c: Requester) => c.request<SetupLocalResult>("setup/local", {});
export const setupModels = (c: Requester, params: SetupModelsParams) =>
  c.request<SetupModelsResult>("setup/models", params);
/** The one call that sends a key (R11): the page clears its field once this settles. */
export const setupKeySet = (c: Requester, params: SetupKeySetParams) =>
  c.request<SetupKeySetResult>("setup/key_set", params);
export const setupKeyRemove = (c: Requester, params: SetupKeyRemoveParams) =>
  c.request<SetupKeyRemoveResult>("setup/key_remove", params);

// 0.3.2 ST0 (SETTINGS-UI.md §8, [A7]): every settings call, typed once here so no later package adds one. Until the
// host answers `InitializeResult.settings: true` they are stubs that refuse with `not_yet`; the page keeps `/config set`.
export const settingsGet = (c: Requester, params: SettingsGetParams = {}) =>
  c.request<SettingsGetResult>("settings/get", params);
export const settingsSet = (c: Requester, params: SettingsSetParams) =>
  c.request<SettingsSetResult>("settings/set", params);
export const settingsConfirm = (c: Requester, params: SettingsConfirmParams) =>
  c.request<SettingsSetResult>("settings/confirm", params);
export const settingsUndo = (c: Requester, params: SettingsUndoParams) =>
  c.request<SettingsSetResult>("settings/undo", params);
export const settingsSeen = (c: Requester, params: SettingsSeenParams) => c.request<Empty>("settings/seen", params);
export const settingsFile = (c: Requester, params: SettingsFileParams) =>
  c.request<SettingsSetResult>("settings/file", params);
/** The one call that sends a server's secret (R5): the page clears its field once this settles. */
export const secretSet = (c: Requester, params: SecretSetParams) => c.request<SecretSetResult>("secrets/set", params);
export const secretRemove = (c: Requester, params: SecretRemoveParams) =>
  c.request<SecretSetResult>("secrets/remove", params);
export const signInStart = (c: Requester, params: SignInStartParams) =>
  c.request<SignInStartResult>("signin/start", params);
export const signInStatus = (c: Requester, params: SignInStatusParams) =>
  c.request<SignInStatusResult>("signin/status", params);
export const signInCancel = (c: Requester, params: SignInStatusParams) =>
  c.request<Empty>("signin/cancel", params);
export const signInOut = (c: Requester, params: SignInStartParams) => c.request<Empty>("signin/out", params);
export const skillInstall = (c: Requester, params: SkillInstallParams) =>
  c.request<SkillInstallResult>("skills/install", params);

// 0.3.2 AT1 (ATTACH-STEER-IMAGES.md §12.3): attachments and pictures. Refused until the host sends
// `InitializeResult.attach`. Bytes only: the page never sends the path of a file on the person's computer (R15).
export const attachPut = (c: Requester, params: AttachPutParams) => c.request<AttachPutResult>("attach/put", params);
export const attachDrop = (c: Requester, params: AttachDropParams) => c.request<Empty>("attach/drop", params);
export const blobGet = (c: Requester, params: BlobGetParams) => c.request<BlobGetResult>("blob/get", params);

// 0.3.2 B0 (V0.3.2-PART-B.md §2.3, §4): a host that has not built one answers `MethodNotFound`. A waiting prompt
// changes on the `session/queue_changed` notice, never on this answer.
export const sessionRename = (c: Requester, params: SessionRenameParams) => c.request<Empty>("session/rename", params);
export const queueEdit = (c: Requester, params: SessionQueueEditParams) =>
  c.request<Empty>("session/queue_edit", params);
export const teamExport = (c: Requester, params: TeamExportParams = {}) =>
  c.request<TeamExportResult>("team/export", params);

// 0.3.2 UP2 (UPDATE.md §7.1): the desktop app only; the engine refuses every browser. It says `update/ended` later.
export const updateStart = (c: Requester) => c.request<UpdateStartResult>("update/start", {});
