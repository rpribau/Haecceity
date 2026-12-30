// A scripted stand-in for `hae serve` (WIRE-V1.md) so UI tests run with no Rust host: `POST /pair` and the
// `/ws` JSON-RPC with a small fake host behind it (saved sessions, slots with a replay ring, an engine that echoes
// prompts, honours interrupt, mode, model, agent, thinking, title, new and load). `createMockWire` is pure (vitest
// drives it through a fake socket); `installMockWire` routes a Playwright page to it. Test hooks: `drop()` closes
// every connection as a network failure would, `resync(slot)` sends `session/resync`.
import type { Page } from "@playwright/test";
import type {
  AttachLimits,
  AttachRef,
  Attached,
  AgentEvent,
  AgentInfo,
  SubagentInfo,
  CommandInfo,
  Message,
  ModelChoice,
  Op,
  PermissionMode,
  SeqEvent,
  PermissionRequest,
  PromptEcho,
  SessionSummary,
  TrustEntry,
  TrustRefusal,
  UpdateEndedParams,
  UpdateInfo,
  UpdateRefusal,
  Settings,
  Snapshot,
} from "../src/gen";
import { createCatalogHost, type CatalogOptions } from "./catalog-fixtures";
import { serverRows } from "./settings-fixtures";
import { createSettingsHost, type SettingsHostFixture } from "./settings-host";
import { knowledgeStore } from "./knowledge-fixtures";
import { chatsStore, type ChatsOptions } from "./chats-fixtures";
import { REWIND_COMMANDS, rewindHost, type RewindFixture } from "./rewind-fixtures";
import { setupHost, type SetupFixture } from "./setup-fixtures";
import { TEAM_COMMANDS, teamStore, type TeamFixture } from "./team-fixtures";
import { startStore, type StartFixture } from "./team-start-fixtures";
import { createTerminalHost, INFO as TERMINAL_INFO, type TerminalFixture } from "./terminal-fixtures";

export interface MockSession {
  id: string;
  title?: string | null;
  updated_ms: number;
  history: Message[];
}

export interface MockSnippet {
  name: string;
  description: string;
  made_by: "person" | "model";
  text: string;
  hidden_by?: string;
}

/** AT5b: the project's files as `/attach find` answers them (a folder has `files`), and each folder's reply. */
export interface AttachFixture {
  entries?: { path: string; dir?: true; files?: number; bytes?: number }[];
  folders?: Record<string, unknown>;
  /** What `attach/put` answers instead: an error, or a refusal. */
  put?: (name: string, bytes: Buffer | Uint8Array) => { error: [number, string] } | { refused: string } | null;
  /** AT7w: the person's snippets; `/snippet` answers from them and changes them (this wire's own copy). */
  snippets?: MockSnippet[];
  /** MP2: what `/mcp resources <server>` lists, by the server; `failed` and `loading` are said as they are. */
  resources?: Record<string, { state?: "loading" | "failed"; resources?: { uri: string; name: string; bytes?: number; kind: "text" | "image" | "other" }[] }>;
  /** The `steer` op is refused with these words. */
  refuseSteer?: string;
  /** A turn runs until it is stopped, steered or `emit` ends it. */
  hold?: boolean;
  /** PG1: `session/queue_edit` is taken and answered only by `tellQueue`. */
  holdQueue?: boolean;
  /** PG1: the engine had started the prompt that `session/queue_edit` names. */
  lateQueue?: boolean;
  /** PG1: `session/queue_edit` is refused. */
  refuseQueue?: boolean;
}

export const MOCK_LIMITS: AttachLimits = {
  max_attachments: 10,
  max_upload_bytes: 3_000_000,
  max_text_bytes: 51_200,
  picture_side: 2576,
  media_types: ["image/png", "image/jpeg", "image/gif", "image/webp"],
};

export interface MockWireOptions {
  /** PG2: `session/rename` is refused: a code and the words. */
  refuseRename?: [number, string];
  /** TX1: what `team/export` answers; an array is a refusal: a code and the words. */
  boardExport?: { name: string; html: string } | [number, string];
  /** The pairing secret the mock accepts once. */
  secret?: string;
  /** The token `/pair` returns and `initialize` requires. */
  token?: string;
  project?: { root: string; name: string };
  /** What the first `session/open` answers (merged over an empty idle session). */
  snapshot?: Partial<Snapshot>;
  /** Events sent after the first `session/open`, one every `pace` ms. */
  script?: AgentEvent[];
  /** 0.3.2 MP1: the ask a run of this server's prompt opens; its turn starts with Send. */
  serverPrompt?: PermissionRequest;
  /** Delay between scripted events and between the steps of an echoed turn (ms). */
  pace?: number;
  sessions?: MockSession[];
  /** AT5c: what `blob/get` answers, by hash; any other hash is a picture this chat does not have. */
  blobs?: Record<string, { media_type: string; data: string }>;
  /** AT5b: the host takes attachments and steers (`attach/*`, `/attach`, the `steer` op); without it, a 0.3.1 host. */
  attach?: AttachFixture;
  /** TM4: this connection may open terminals (`terminal/*`, `initialize.terminal`); without it none is offered. */
  terminal?: TerminalFixture;
  /** RW6: the host can go back in a chat (`/rewind`, `/undo`, `/redo`, `/retry`, `/branch --at`); without it, an older
   * one. The fixture may be changed while the page is open. */
  rewind?: RewindFixture;
  commands?: CommandInfo[];
  models?: ModelChoice[];
  /** Starred model ids when there is no settings fixture (UIB1). */
  favorites?: string[];
  agents?: AgentInfo[];
  /** The events a typed prompt or command starts instead of the echo (SA7c); null echoes it. */
  onPrompt?: (text: string) => AgentEvent[] | null;
  /** The subagents `agents/list` names (SA7c). */
  subagents?: SubagentInfo[];
  yoloAllowed?: boolean;
  /** Ring size in events (older ones need a snapshot to attach). */
  ring?: number;
  /** The reply of an engine command, by its line without the slash (`permissions revoke 1`). */
  replies?: Record<string, { text: string; data?: unknown }>;
  /** `/mcp`'s reply data (UI7d). */
  mcpServers?: { server: string; type: string; project: boolean; status: unknown; tools: string[]; origin?: string; path?: string | null; auth?: string; catalog?: { name: string; version: string } | null }[];
  /** `/config` and `/permissions` reply data (S1's contract: e2e/settings-fixtures.ts). */
  settings?: { config: unknown; permissions: unknown };
  /** 0.3.2: the host answers `settings/*` from this fixture (e2e/settings-host.ts); without it they refuse `not_yet`. */
  settingsHost?: SettingsHostFixture;
  /** `/skills`'s reply data. */
  skills?: { name: string; path: string; status: string }[];
  /** `/memory pending`'s rows. */
  memory?: { n: number; action: string; file: string; content: string; old_text?: string | null }[];
  /** CH5: chats in the map (`/note`, `/card new`, `/team share`, `/knowledge made|show turn:|forget`), from
   * e2e/chats-fixtures.ts; `share` is `team.chats.share` (off by default). */
  chats?: ChatsOptions;
  /** `/knowledge` and its verbs answer from e2e/knowledge-fixtures.ts (KC5); `{ error }` makes every one an error. */
  knowledge?: boolean | { error: string };
  /** The team layer (TK5): `/team`, `/kanban`, `/team triage`, `/ontology`, their verbs and `/knowledge open` of team
   * keys answer from e2e/team-fixtures.ts; the catalog gains the team commands. */
  team?: TeamFixture;
  /** TS2: no team open; `/team`, `/team start|join … --plan|--confirm` and `/team people --forge` answer from
   * e2e/team-start-fixtures.ts; the catalog gains the team commands. */
  teamStart?: StartFixture;
  /** WE12 ([A26]): the catalog gains `/web`; `/web`, `/web log`, `/web sources` answer in the core's shapes
   * (`hae-core/src/commands/web.rs`), the log with a raw control character the page must escape. */
  web?: boolean;
  /** MC4: the four `catalog/*` methods answer from e2e/catalog-fixtures.ts (they are "method not found" without it);
   * an add or a remove changes `mcpServers`. */
  catalog?: CatalogOptions;
  /** The version and the web UI's build that the engine says (Settings › About). */
  version?: string;
  webUi?: string;
  /** What is known of a newer version: no engine sends it yet (e2e/about-fixtures.ts). */
  update?: UpdateInfo;
  /** How `update/start` goes: a refusal, or the end it tells the page (none: it goes on). */
  updateStart?: { refuse?: UpdateRefusal; end?: UpdateEndedParams };
  /** Refuse the next trust decision with this reason (a test of every -32020 the host sends). */
  trustRefusal?: TrustRefusal;
  /** 0.3.1 FR4: the set-up's five `setup/*` methods answer from e2e/setup-fixtures.ts, `initialize` says
   * `setup_needed`, and `/config set model` saves (or, with `save: "link"`, is refused). */
  setup?: SetupFixture & { save?: "ok" | "link" };
}

/** `/web [log|sources]` as `hae-core/src/commands/web.rs` answers (text and data). */
function webReply(args: string): { text: string; data: never } {
  const verb = args.trim().split(/\s+/)[0] ?? "";
  if (verb === "log") {
    const row = { t: "2026-12-12T17:02:11Z", session: "ses_1", call: "web-command", role: "fetch", source: "crates", method: "GET", host: "evil\u001b[2J.test", path: "/api/v1/crates?q=x", status: 200, bytes: 2900, ms: 412, cache: "miss", robots: "allow", outcome: "ok" };
    const text = `last 1 of 1 requests (time, source, method, host+path, status, bytes, ms, cache, robots, outcome):\n${row.t}  crates  GET ${row.host}${row.path}  200  2900 B  412 ms  miss  allow  ok`;
    return { text, data: { entries: [row] } as never };
  }
  if (verb === "sources") {
    const sources = [
      { id: "crates", title: "crates.io", categories: "packages,code", enabled: true, basis: "robots", state: "ok" },
      { id: "wikipedia", title: "Wikipedia", categories: "reference", enabled: true, basis: "api_docs", state: "ok" },
      { id: "github", title: "GitHub", categories: "code", enabled: true, basis: "robots", state: "needs a key: GITHUB_TOKEN is not set" },
    ];
    const text = ["source  categories  enabled  basis  state", ...sources.map((s) => `${s.id}  ${s.categories}  yes  ${s.basis}  ${s.state}`)].join("\n");
    return { text, data: { sources } as never };
  }
  const text = [
    "web: on for this session (your settings: on); /web on|off",
    "sources: 34 usable, 1 skipped (/web sources)",
    "  github: needs a key: GITHUB_TOKEN is not set",
    "index: 12 pages, 3 hosts, 1.2 MB",
    "requests: 9 this session, 14 this process (/web log)",
    "server: none",
    "bot page: https://rpribau.github.io/haecceity-bot/ (user agent Haecceity-Fetch/0.3.0 (+https://rpribau.github.io/haecceity-bot/))",
  ].join("\n");
  return { text, data: { enabled: true, sources: { usable: 34, skipped: [{ id: "github", why: "needs a key: GITHUB_TOKEN is not set" }] }, bot_url: "https://rpribau.github.io/haecceity-bot/" } as never };
}

export const MOCK_DEFAULTS = {
  secret: "mock-secret-0123456789",
  token: "mock-token-0123456789abcdef",
  project: { root: "/work/my-project", name: "my-project" },
};

export const command = (
  name: string,
  summary: string,
  run: CommandInfo["run"],
  extra: Partial<CommandInfo> = {},
): CommandInfo => ({
  name,
  aliases: [],
  summary,
  args: "",
  takes_args: false,
  group: "session",
  run,
  source: "builtin",
  project: false,
  busy: "wait",
  hidden: false,
  ...extra,
});

export const MOCK_COMMANDS: CommandInfo[] = [
  command("help", "list the commands", "engine", { busy: "now" }),
  command("new", "start a new session", "engine"),
  command("resume", "open a saved session", "frontend", { args: "[id]", takes_args: true }),
  command("model", "pick the model and thinking level", "frontend", { args: "[id]", takes_args: true, group: "model" }),
  command("thinking", "pick the thinking level", "frontend", { group: "model" }),
  command("agent", "switch the agent", "frontend", { args: "[name]", takes_args: true, group: "model" }),
  command("compact", "summarize the history", "frontend", { args: "[focus]", takes_args: true, group: "context" }),
  command("stop", "stop the running turn", "frontend", { busy: "now" }),
  command("queue", "list the queued prompts", "frontend", { busy: "now", hidden: true }),
  command("task", "run one task in a subagent", "turn", { args: "[@agent] <what to find>", takes_args: true }),
  command("status", "session status", "engine", { busy: "now", group: "diagnostics" }),
  command("review", "review the changes", "turn", { args: "[focus]", takes_args: true, group: "review" }),
  command("deploy", "deploy the app <b>now</b>", "turn", { source: "custom", project: true }),
  command("fmt", "format the code", "turn", { source: "custom" }),
];

export const MOCK_MODELS: ModelChoice[] = [
  { id: "nvidia/nemotron-3-ultra", provider: "nvidia", context_window: 131072, reasoning: true, verified_budgets: [1024, 4096], note: "default", name: "nemotron-3-ultra" },
  { id: "nvidia/small", provider: "nvidia", context_window: 32768, reasoning: false, verified_budgets: [], name: "small" },
  // As the host lists Claude Code's routes (UIB1): named by the model, with the alias a config may use.
  {
    id: "claude-subscription/claude-sonnet-5-5[1m]",
    provider: "claude-subscription",
    context_window: 1000000,
    reasoning: true,
    verified_budgets: [],
    name: "Sonnet 5.5",
    aliases: ["claude-subscription/sonnet", "claude-subscription/claude-sonnet-5-5"],
  },
];

export const MOCK_AGENTS: AgentInfo[] = [
  { name: "build", description: "makes changes" },
  { name: "plan", description: "plans only" },
];

type Reply = (text: string) => void;

interface Slot {
  id: string;
  sessionId: string;
  title: string | null;
  seq: number;
  ring: SeqEvent[];
  settings: Settings;
  mode: PermissionMode;
  busy: boolean;
  history: Message[];
  /** Prompts the fake engine has not started yet. */
  queue: { text: string; seq?: number }[];
  /** Prompts echoed since the last idle point (`Snapshot.prompts`). */
  prompts: PromptEcho[];
  timers: ReturnType<typeof setTimeout>[];
  /** `seq` of the last idle point. */
  idleSeq?: number;
  /** Open asks (the host's pending set, UI3). */
  pending: PermissionRequest[];
  /** Replies the host accepted, for -32014's `resolved_by`. */
  resolved: Map<string, unknown>;
  trust: TrustEntry[];
  /** Per connection: when it listed trust and the hashes it was served (WIRE §4.2). */
  listed: Map<string, { at: number; hashes: Map<string, string> }>;
  /** The config rows' values this chat started with (UID-W7: `/config` puts `this_chat` where the file differs). */
  started: Record<string, unknown>;
}

interface Conn {
  id: string;
  send: Reply;
  close: (code: number) => void;
  slots: Set<string>;
}

export function createMockWire(options: MockWireOptions = {}) {
  const o = { ...MOCK_DEFAULTS, ...options };
  const shost = o.setup ? setupHost(o.setup) : null;
  /** Every frame the mock sent to a page, in order (a test greps them for a planted key). */
  const sent: string[] = [];
  /** TX1: what each `team/export` asked for. */
  const boardExports: unknown[] = [];
  // A save changes this wire's own copy of the settings, never the shared fixture.
  if (o.settings) o.settings = structuredClone(o.settings);
  // MC4: the catalog adds to and removes from this wire's own copy of the `/mcp` rows.
  const catalog = o.catalog ? createCatalogHost(o.catalog, (o.mcpServers = [...(o.mcpServers ?? [])])) : null;
  const settingsHost = o.settingsHost
    ? createSettingsHost(o.settingsHost, (except, rev, entry, keys) => notify([...live].filter((c) => c.id !== except), "settings/changed", { rev, entry, keys }))
    : null;
  const goBack = o.rewind && rewindHost(o.rewind);
  const pace = o.pace ?? 30;
  let secretUsed = false;
  let connections = 0;
  let slotCount = 0;
  let sessionCount = 0;
  let scripted = false;
  const live = new Set<Conn>();
  const slots = new Map<string, Slot>();
  const sessions = new Map<string, MockSession>((o.sessions ?? []).map((s) => [s.id, { ...s }]));

  const notify = (conns: Iterable<Conn>, method: string, params: unknown) => {
    for (const c of conns) {
      try {
        c.send(JSON.stringify({ jsonrpc: "2.0", method, params }));
      } catch {
        live.delete(c); // closed by the client
      }
    }
  };

  function emit(slot: Slot, event: AgentEvent) {
    if (event.type === "permission_requested") slot.pending.push(event.request);
    if (event.type === "permission_resolved") slot.pending = slot.pending.filter((q) => q.id !== event.request_id);
    if (event.type === "trust_state") slot.trust = event.items;
    slot.seq += 1;
    slot.ring.push({ seq: slot.seq, event });
    if (slot.ring.length > (o.ring ?? 10_000)) slot.ring.shift();
    const subscribers = [...live].filter((c) => c.slots.has(slot.id));
    notify(subscribers, "session/event", { slot: slot.id, seq: slot.seq, event });
  }

  function later(slot: Slot, ms: number, run: () => void) {
    slot.timers.push(setTimeout(run, ms));
  }

  function save(slot: Slot) {
    sessions.set(slot.sessionId, { id: slot.sessionId, title: slot.title, updated_ms: Date.now(), history: slot.history });
    notify(live, "host/sessions_changed", {});
  }

  const queueTold: (() => void)[] = [];
  function queueChanged(slot: Slot, prompt: number, change: "edited" | "withdrawn" | "started", text?: string) {
    slot.seq += 1;
    notify([...live].filter((c) => c.slots.has(slot.id)), "session/queue_changed", { slot: slot.id, seq: slot.seq, prompt, change, ...(text !== undefined && { text }) });
  }
  /** PG1: as `Slots::queue_edit` and the engine's `QueueChanged`. */
  function queueEdit(slot: Slot, seq: number, text?: string): { error?: [number, string, unknown?] } {
    if (text !== undefined && !text.trim()) return { error: [-32602, "an empty text is refused: remove it instead", { field: "text" }] };
    if (o.attach?.refuseQueue) return { error: [-32009, "not taken here"] };
    if (!slot.queue.some((q) => q.seq === seq)) return { error: [-32014, "it had already started: Stop ends it", { reason: "started" }] };
    const answer = () => {
      const at = slot.queue.findIndex((q) => q.seq === seq);
      const change = o.attach?.lateQueue || at < 0 ? "started" : text === undefined ? "withdrawn" : "edited";
      if (change === "withdrawn") slot.queue.splice(at, 1);
      if (change === "edited") slot.queue[at] = { seq, text: text! };
      slot.prompts = slot.prompts.flatMap((p) => (p.seq !== seq ? [p] : change === "withdrawn" ? [] : [{ seq, text: change === "edited" ? text! : p.text }]));
      queueChanged(slot, seq, change, change === "edited" ? text : undefined);
    };
    if (o.attach?.holdQueue) queueTold.push(answer);
    else answer();
    return {};
  }

  /** The fake engine: a prompt becomes a turn that echoes it. */
  function startTurn(slot: Slot) {
    const text = slot.queue.shift()?.text;
    if (text === undefined) return;
    slot.busy = true;
    slot.history = slot.history.concat({ role: "user", content: text });
    const events = o.onPrompt?.(text);
    if (events) {
      for (const e of events) emit(slot, e);
      if (events.at(-1)?.type === "turn_finished") slot.busy = false;
      return;
    }
    emit(slot, { type: "turn_started" });
    emit(slot, { type: "step_started", step: 1 });
    if (o.attach?.hold) return;
    later(slot, pace, () => emit(slot, { type: "text_delta", text: "echo: " }));
    later(slot, pace * 2, () => emit(slot, { type: "text_delta", text }));
    later(slot, pace * 3, () => finish(slot, { type: "completed" }, `echo: ${text}`));
  }

  function finish(slot: Slot, reason: Extract<AgentEvent, { type: "turn_finished" }>["reason"], answer?: string) {
    for (const t of slot.timers) clearTimeout(t);
    slot.timers = [];
    if (answer) slot.history = slot.history.concat({ role: "assistant", content: answer });
    slot.busy = false;
    emit(slot, { type: "turn_finished", reason });
    slot.idleSeq = slot.seq;
    slot.prompts = slot.prompts.filter((p) => slot.queue.some((q) => q.seq === p.seq));
    if (!slot.title) slot.title = slot.history.find((m) => m.role === "user")?.content.slice(0, 40) ?? null;
    save(slot);
    if (slot.queue.length) startTurn(slot);
  }

  function snapshot(slot: Slot): Snapshot {
    return {
      seq: slot.seq,
      slot: slot.id,
      session_id: slot.sessionId,
      title: slot.title,
      protocol: 5,
      settings: slot.settings,
      mode: slot.mode,
      busy: slot.busy,
      auto: false,
      history: slot.history,
      turn: slot.busy ? slot.ring.filter((e) => e.seq > (slot.idleSeq ?? 0)) : [],
      prompts: slot.prompts,
      pending: slot.pending,
      trust: slot.trust,
      mcp: {},
      todos: [],
    };
  }

  /** The fixture's config rows: the "file" every new chat loads (S2 saves into it). */
  const fileRows = () => ((o.settings?.config as { settings?: { key: string; value: unknown }[] } | undefined)?.settings ?? []);
  function newSlot(session?: MockSession): Slot {
    const id = `s${++slotCount}`;
    const started = Object.fromEntries(fileRows().map((r) => [r.key, r.value]));
    const savedMode = started["tui.permission_mode"];
    const slot: Slot = {
      id,
      sessionId: session?.id ?? `ses_new${++sessionCount}`,
      title: session?.title ?? null,
      seq: 1,
      ring: [],
      settings: { agent: "build", model: MOCK_MODELS[0]!.id, thinking: true, reasoning_budget: null },
      mode: typeof savedMode === "string" ? (savedMode as PermissionMode) : "manual",
      busy: false,
      history: session?.history ?? [],
      queue: [],
      prompts: [],
      timers: [],
      pending: [],
      resolved: new Map(),
      trust: [],
      listed: new Map(),
      started,
    };
    slots.set(id, slot);
    return slot;
  }

  const terminals = o.terminal && createTerminalHost(o.terminal);
  /** Whether `terminal.enabled` is on (a settings fixture may switch it). */
  const offered = () => {
    const got = settingsHost?.handle("settings/get", {}, "mock") as { result?: { rows: { key: string; value: unknown }[] } } | undefined;
    return got?.result?.rows.find((r) => r.key === "terminal.enabled")?.value !== false;
  };
  /** AT5b: what `attach/put` took, by id; `drops` the ids the page let go of. */
  const uploads = new Map<string, Attached>();
  const drops: string[] = [];
  const sentWith = (refs: AttachRef[] = []): { attachments?: Attached[] } =>
    refs.length
      ? {
          attachments: refs.map((r): Attached => {
            const resource = r.from === "url" && /^mcp:([^:]+):(.*)$/.exec(r.url);
            if (resource) {
              const given = o.attach?.resources?.[resource[1]!]?.resources?.find((x) => x.uri === resource[2]);
              return { kind: "file", name: given?.name ?? resource[2]!, url: resource[0], ...(given?.bytes ? { bytes: given.bytes } : {}) };
            }
            if (r.from === "url") return { kind: "url", name: new URL(r.url).hostname, url: r.url };
            if (r.from === "upload") return uploads.get(r.id) ?? { kind: "file", name: "upload", refused: "it is not here any more" };
            const e = o.attach?.entries?.find((x) => x.path === r.path);
            return { kind: e?.dir ? "folder" : "file", name: r.path, path: r.path, ...(e?.bytes ? { bytes: e.bytes } : {}) };
          }),
        }
      : {};
  function attachReply(args: string): unknown {
    const [, verb, rest] = /^(\w+)\s*([\s\S]*?)\s*--json$/.exec(args) ?? [];
    if (verb === "folder") return o.attach!.folders?.[rest!] ?? { path: rest, state: "listed", card: { files: 0, total: 0, entries: [] } };
    const only = rest!.startsWith("--folders");
    const q = rest!.replace("--folders", "").trim().toLowerCase();
    return { entries: (o.attach!.entries ?? []).filter((e) => (!only || e.dir) && e.path.toLowerCase().includes(q)), known: true, more: 0 };
  }

  const snippets = structuredClone(o.attach?.snippets ?? []);
  const keep = (s: MockSnippet) => {
    const at = snippets.findIndex((x) => x.name === s.name);
    snippets.splice(at < 0 ? snippets.length : at, 1, s);
  };
  /** `/snippet … --json` as `hae-core/src/commands/snippet.rs` answers it. */
  function snippetReply(args: string): { data?: unknown; error?: string } {
    const [, verb, name, rest] = /^(show|save|delete) (\S+)\s*([\s\S]*)$/.exec(args) ?? [];
    const had = snippets.find((s) => s.name === name);
    if (verb === "save") {
      const [, replace, description, text] = /^--json (--replace )?--description ("(?:[^"\\]|\\.)*") -- ([\s\S]*)$/.exec(rest!)!;
      if (MOCK_COMMANDS.some((c) => c.name === name)) return { data: { refused: `/${name} is already a command. Choose another name.` } };
      if (text!.includes("nvapi-")) return { data: { refused: "Not saved: “nvapi-EXA…” looks like a key, and a snippet's text goes to the model each time you use it." } };
      if (had && !replace) return { data: { refused: `You already have /${name}. /snippet save ${name} --replace <text> replaces it.`, exists: true } };
      keep({ name: name!, description: (JSON.parse(description!) as string) || text!.split("\n")[0]!, made_by: "person", text: text! });
      return { data: { saved: name } };
    }
    if (!verb) return { data: { snippets: snippets.map(({ text, ...s }) => ({ ...s, bytes: text.length })) } };
    if (!had) return { error: `there is no snippet /${name}` };
    if (verb === "show") return { data: { name: had.name, description: had.description, made_by: had.made_by, text: had.text } };
    snippets.splice(snippets.indexOf(had), 1);
    return { data: { deleted: name } };
  }

  let refusal = o.trustRefusal;
  const key = (kind: string, id: string) => `${kind}:${id}`;

  function op(slot: Slot, op: Op, conn: Conn): { error?: [number, string, unknown?] } {
    switch (op.type) {
      case "permission_reply": {
        const ask = slot.pending.find((q) => q.id === op.request_id);
        if (!ask) return { error: [-32014, "this request was already answered", { resolved_by: slot.resolved.get(op.request_id) ?? null }] };
        slot.resolved.set(ask.id, op.reply);
        emit(slot, { type: "permission_resolved", request_id: ask.id, reply: op.reply });
        if (ask.permission === "snippet") {
          const saved = op.reply.type !== "reject";
          const { name, description, text, old_text } = ask.metadata as { name: string; description: string; text: string; old_text?: string };
          if (saved) keep({ name, description, text, made_by: "model" });
          emit(slot, { type: "tool_call_finished", call_id: ask.tool_call_id!, title: `/${name}`, output: saved ? `Saved as /${name}.` : "The person did not save it.", is_error: false, metadata: { snippet: name, saved, replaced: saved && old_text !== undefined } });
        } else if (ask.permission === "server-prompt" && op.reply.type !== "reject") {
          slot.queue.push({ text: (ask.metadata as { typed: string }).typed });
          startTurn(slot);
        } else if (ask.tool_call_id) {
          const allowed = op.reply.type !== "reject";
          const output = allowed ? "ran" : `rejected${op.reply.type === "reject" && op.reply.feedback ? `: ${op.reply.feedback}` : ""}`;
          emit(slot, { type: "tool_call_finished", call_id: ask.tool_call_id, title: ask.patterns[0] ?? ask.permission, output, is_error: !allowed });
        }
        return {};
      }
      case "trust_decide": {
        const listed = slot.listed.get(conn.id);
        const forced = refusal;
        refusal = undefined;
        const refuse = (reason: TrustRefusal) => ({ error: [-32020, "trust decision refused", { reason }] as [number, string, unknown] });
        if (forced) return refuse(forced);
        if (!listed) return refuse("trust_list_required");
        if (Date.now() - listed.at < 300) return refuse("too_soon");
        if (listed.hashes.get(key(op.kind, op.id)) !== op.hash) return refuse("stale_hash");
        const status = op.decision === "remember" ? "remembered" : op.decision === "session" ? "session" : op.decision === "forget" ? "pending" : "rejected";
        const items = slot.trust.map((e) => (key(e.item.kind, e.item.id) === key(op.kind, op.id) ? { ...e, status } : e)) as TrustEntry[];
        emit(slot, { type: "trust_resolved", kind: op.kind, id: op.id, decision: op.decision });
        emit(slot, { type: "trust_state", items });
        return {};
      }
      case "mcp_restart":
        emit(slot, { type: "mcp_status_changed", server: op.server, status: op.enabled === false ? { type: "disabled" } : { type: "connected", tool_count: 3 } });
        return {};
      case "steer":
        if (o.attach?.refuseSteer) return { error: [-32010, o.attach.refuseSteer] };
        if (slot.busy) {
          slot.seq += 1;
          notify([...live].filter((c) => c.slots.has(slot.id)), "session/prompt", { slot: slot.id, seq: slot.seq, text: op.text, steer: true, ...sentWith(op.attachments) });
          emit(slot, { type: "steered", text: op.text, cancelled: 1 });
          if (op.attachments?.length) emit(slot, { type: "attached", attachments: sentWith(op.attachments).attachments! });
          return {};
        }
      // falls through: with no turn it is a message
      case "user_input":
        // UI3: the host numbers the prompt in the slot's `seq` and tells every subscriber before the engine sees it.
        slot.seq += 1;
        notify(
          [...live].filter((c) => c.slots.has(slot.id)),
          "session/prompt",
          { slot: slot.id, seq: slot.seq, text: op.text, ...sentWith(op.attachments), ...(slot.busy ? { queued: true } : {}) },
        );
        slot.prompts.push({ seq: slot.seq, text: op.text });
        slot.queue.push({ text: op.text, seq: slot.seq });
        if (!slot.busy) startTurn(slot);
        return {};
      case "run_command":
        if (o.serverPrompt?.patterns[0] === op.name) {
          emit(slot, { type: "permission_requested", request: { ...o.serverPrompt, id: `${o.serverPrompt.id}-${slot.resolved.size}` } });
          return {};
        }
        slot.queue.push({ text: `/${op.name}${op.arguments ? ` ${op.arguments}` : ""}` });
        if (!slot.busy) startTurn(slot);
        return {};
      case "command": {
        const went = goBack?.(slot, op.name, op.args);
        if (went) {
          if (went.load) {
            slot.history = went.load.messages;
            emit(slot, { type: "session_loaded", session_id: slot.sessionId, title: slot.title, messages: slot.history, went_back: went.load.went_back });
          }
          const data = went.refused === undefined ? went.data : { refused: went.refused };
          emit(slot, { type: "command_reply", name: op.name, format: "plain", text: went.refused ?? went.text ?? "", is_error: went.refused !== undefined, data: data as never });
          if (went.open) {
            slot.sessionId = went.open.id;
            slot.title = went.open.title;
            slot.history = went.open.history;
            save(slot);
            emit(slot, { type: "session_loaded", session_id: slot.sessionId, title: slot.title, messages: slot.history });
          }
          if (went.start !== undefined) {
            slot.history = slot.history.slice(0, -1); // the turn writes it again
            slot.queue.push({ text: went.start });
            startTurn(slot);
          }
          return {};
        }
        if (op.name === "attach" && o.attach) {
          emit(slot, { type: "command_reply", name: "attach", format: "plain", text: "", is_error: false, data: attachReply(op.args) as never });
          return {};
        }
        if (op.name === "snippet" && o.attach) {
          const { data, error } = snippetReply(op.args);
          emit(slot, { type: "command_reply", name: "snippet", format: "plain", text: error ?? "", is_error: !!error, data: data as never });
          return {};
        }
        if (op.name === "mcp" && op.args.startsWith("resources ") && o.attach) {
          const [, server, filter] = /^resources (\S+)\s*(.*)$/.exec(op.args)!;
          const { state = "ready", resources = [] } = o.attach.resources?.[server!] ?? {};
          const hits = resources.filter((r) => `${r.name}\n${r.uri}`.toLowerCase().includes(filter!.toLowerCase()));
          emit(slot, { type: "command_reply", name: "mcp", format: "plain", text: "", is_error: false, data: { server, state, total: resources.length, matches: hits.length, resources: hits.slice(0, 200) } as never });
          return {};
        }
        if (op.name === "mcp" && !op.args) {
          emit(slot, { type: "command_reply", name: "mcp", format: "plain", text: "mcp servers", is_error: false, data: (o.mcpServers ?? []) as never });
          return {};
        }
        if (op.name === "mcp" && /^(enable|disable) /.test(op.args)) {
          const [verb, server] = op.args.split(" ");
          emit(slot, { type: "command_reply", name: "mcp", format: "plain", text: `${server}: ${verb}d (remembered for this project)`, is_error: false });
          emit(slot, { type: "mcp_status_changed", server: server!, status: verb === "disable" ? { type: "disabled" } : { type: "connected", tool_count: 3 } });
          return {};
        }
        if (op.name === "config" && op.args.startsWith("set model ") && shost && !o.settings) {
          const value = JSON.parse(op.args.slice("set model ".length)) as string;
          if (o.setup?.save === "link") {
            emit(slot, { type: "command_reply", name: "config", format: "plain", text: "~/.config/hae/hae.jsonc is a link: Haecceity writes only a plain file of yours, so nothing was saved.", is_error: true });
          } else {
            shost.setModel(value);
            emit(slot, { type: "command_reply", name: "config", format: "plain", text: `model: → ${JSON.stringify(value)}`, is_error: false, data: { key: "model", old: null, new: value, path: "~/.config/hae/hae.jsonc", applies: "new_chats" } as never });
          }
          return {};
        }
        if (op.name === "config" && op.args.startsWith("set ") && o.settings) {
          // S2 (docs/design/notes/UID-S2.md): one allowlisted key into the user file; the fixture's row follows.
          const [, key, ...rest] = op.args.split(" ");
          const rows = (o.settings.config as { settings: { key: string; value: unknown; origin: string; path: string | null }[] }).settings;
          const row = rows.find((r) => r.key === key);
          const value = JSON.parse(rest.join(" ")) as unknown;
          if (!row || key === "permission" || value === "yolo") {
            emit(slot, { type: "command_reply", name: "config", format: "plain", text: `${key} cannot be set from here; look for it in the web page (hae serve --open), Settings`, is_error: true });
            return {};
          }
          const old = row.value;
          Object.assign(row, { value, origin: "user", path: "~/.config/hae/hae.jsonc" });
          emit(slot, {
            type: "command_reply",
            name: "config",
            format: "plain",
            text: `${key}: ${JSON.stringify(old)} → ${JSON.stringify(value)}\nsaved to ~/.config/hae/hae.jsonc. New chats use it; this chat keeps its settings.`,
            is_error: false,
            data: { key, old, new: value, path: "~/.config/hae/hae.jsonc", applies: "new_chats" } as never,
          });
          return {};
        }
        const canned = o.replies?.[`${op.name} ${op.args}`.trim()];
        if (canned) {
          emit(slot, { type: "command_reply", name: op.name, format: "plain", text: canned.text, is_error: false, data: canned.data as never });
          return {};
        }
        if ((op.name === "config" || op.name === "permissions") && !op.args && o.settings) {
          let data = o.settings[op.name] as Record<string, unknown>;
          if (op.name === "config") {
            const rows = fileRows().map((r) =>
              r.key in slot.started && JSON.stringify(slot.started[r.key]) !== JSON.stringify(r.value) ? { ...r, this_chat: slot.started[r.key] } : r,
            );
            data = { ...data, settings: rows };
          }
          emit(slot, { type: "command_reply", name: op.name, format: "plain", text: op.name, is_error: false, data: data as never });
          return {};
        }
        // SK5: a skill written since the chat opened is seen after `/skills reload`.
        if (op.name === "skills" && op.args === "reload") {
          o.skills = [...(o.skills ?? []), { name: "fresh", path: ".hae/skills/fresh/SKILL.md", status: "ready" }];
          emit(slot, { type: "command_reply", name: "skills", format: "plain", text: "skills reloaded: 2\nadded: fresh", is_error: false, data: { skills: o.skills ?? [] } as never });
          return {};
        }
        if (op.name === "skills" && !op.args) {
          emit(slot, { type: "command_reply", name: "skills", format: "plain", text: "skills", is_error: false, data: { skills: o.skills ?? [] } as never });
          return {};
        }
        const chatReply = o.knowledge ? cstore.run(op.name, op.args) : null;
        if (chatReply) {
          emit(slot, { type: "command_reply", name: op.name, format: "plain", text: chatReply.text, is_error: chatReply.error === true, ...(chatReply.data === undefined ? {} : { data: chatReply.data as never }) });
          return {};
        }
        const teamReply = tstore?.run(op.name, op.args) ?? sstore?.run(op.name, op.args);
        // CH8/CH5: `/team` names the chat sharing level and whether this build shares excerpts.
        if (teamReply && op.name === "team" && !op.args && teamReply.data && typeof teamReply.data === "object")
          teamReply.data = { ...(teamReply.data as object), chats_share: cstore.share, chats_excerpts: cstore.excerpts };
        // CH5/CH6: `BoardCard.came_from`: the first team card came from bob's own published chat, the second from
        // this person's note (the one field the terminal and the page read).
        if (teamReply && op.name === "kanban" && o.chats && teamReply.data && typeof teamReply.data === "object") {
          const data = JSON.parse(JSON.stringify(teamReply.data)) as { lanes?: { cards?: Record<string, unknown>[] }[] };
          const cards = (data.lanes ?? []).flatMap((l) => l.cards ?? []);
          if (cards[0]) cards[0].came_from = { chat: "<script>alert(1)</script> Upload limits", day: "2026-12-18", author: "acct:github.com/bob" };
          if (cards[1]) cards[1].came_from = { chat: "Fix the forced ask in plan mode", day: "2026-12-20", note: "Keep the ask in all modes: the folder holds what the person said.", turn: 1 };
          teamReply.data = data;
        }
        if (teamReply) {
          emit(slot, { type: "command_reply", name: op.name, format: "plain", text: teamReply.text, is_error: teamReply.error === true, ...(teamReply.data === undefined ? {} : { data: teamReply.data as never }) });
          if (teamReply.updated) {
            const t = tstore!.state;
            later(slot, pace, () =>
              emit(slot, {
                type: "team_updated",
                syncing: false,
                directives: t.status.directives.length,
                new_directives: t.status.directives.filter((d) => d.state === "new").length,
                cards: t.board.lanes.reduce((n, l) => n + l.cards.length, 0),
                withheld: t.status.withheld.length,
                pending_publish: t.status.pending_publish.length > 0,
              }),
            );
          }
          return {};
        }
        if (op.name === "web" && o.web) {
          emit(slot, { type: "command_reply", name: "web", format: "plain", is_error: false, ...webReply(op.args) });
          return {};
        }
        if (op.name === "knowledge" && o.knowledge) {
          knowledge(slot, op.args);
          return {};
        }
        if (op.name === "memory") {
          const [verb, n] = op.args.split(" ");
          if (verb === "approve" || verb === "reject") {
            o.memory = (o.memory ?? []).filter((m) => String(m.n) !== n);
            emit(slot, { type: "command_reply", name: "memory", format: "plain", text: verb === "approve" ? `saved #${n}` : `dropped #${n}`, is_error: false });
          } else if (verb === "pending") {
            emit(slot, { type: "command_reply", name: "memory", format: "plain", text: "pending", is_error: false, data: { pending: o.memory ?? [] } as never });
          } else {
            emit(slot, { type: "command_reply", name: "memory", format: "plain", text: "instruction files, in prompt order\n     120 bytes  AGENTS.md", is_error: false, data: { files: [] } as never });
          }
          return {};
        }
        emit(slot, {
          type: "command_reply",
          name: op.name,
          format: "plain",
          text: op.name === "help" ? "commands: /help /new /model" : `ran /${op.name}${op.args ? ` ${op.args}` : ""}`,
          is_error: false,
        });
        return {};
      }
      case "interrupt":
        if (slot.busy) {
          slot.queue = [];
          finish(slot, { type: "interrupted" });
        }
        return {};
      case "set_mode":
        if (op.mode === "yolo" && !o.yoloAllowed) {
          emit(slot, { type: "error", message: "yolo is not allowed: start hae serve with --yolo" });
          return {};
        }
        if (op.approve !== null) {
          const ask = slot.pending.find((q) => q.id === op.approve);
          if (!ask) return { error: [-32014, "this request was already answered", { resolved_by: slot.resolved.get(op.approve) ?? null }] };
          slot.resolved.set(ask.id, { type: "once" });
          emit(slot, { type: "permission_resolved", request_id: ask.id, reply: { type: "once" } });
        }
        slot.mode = op.mode;
        emit(slot, { type: "mode_changed", mode: op.mode });
        return {};
      case "set_model":
        slot.settings = {
          ...slot.settings,
          model: op.model,
          thinking: op.thinking ?? slot.settings.thinking,
          reasoning_budget: op.thinking == null ? slot.settings.reasoning_budget : op.reasoning_budget,
        };
        emit(slot, { type: "settings_changed", ...slot.settings });
        return {};
      case "set_thinking":
        slot.settings = { ...slot.settings, thinking: op.enabled };
        emit(slot, { type: "settings_changed", ...slot.settings });
        return {};
      case "set_agent":
        slot.settings = { ...slot.settings, agent: op.name };
        emit(slot, { type: "settings_changed", ...slot.settings });
        return {};
      case "set_title":
        slot.title = op.title;
        save(slot);
        return {};
      case "new_session":
        slot.sessionId = `ses_new${++sessionCount}`;
        slot.title = null;
        slot.history = [];
        emit(slot, { type: "session_loaded", session_id: slot.sessionId, title: null, messages: [] });
        return {};
      case "load_session": {
        const other = [...slots.values()].find((s) => s.sessionId === op.id && s !== slot);
        if (other) return { error: [-32006, "the session is open in another slot", { slot: other.id }] };
        const session = sessions.get(op.id);
        if (!session) return { error: [-32004, "unknown session", { session: op.id }] };
        slot.sessionId = session.id;
        slot.title = session.title ?? null;
        slot.history = session.history;
        emit(slot, { type: "session_loaded", session_id: session.id, title: session.title, messages: session.history });
        return {};
      }
      case "compact":
      case "compact_focus":
        emit(slot, { type: "compaction_started", auto: false });
        later(slot, pace, () => emit(slot, { type: "compaction_finished" }));
        return {};
      case "shutdown":
        return { error: [-32009, "use session/close"] };
      case "card_link":
        // TKL: the card question's answer; the engine replies nothing on success.
        cardLinks.push(op);
        return {};
      default:
        return {};
    }
  }
  /** TKL: every `card_link` op the page sent, in order. */
  const cardLinks: Extract<Op, { type: "card_link" }>[] = [];

  /** The fake knowledge core (UID-W6): the fixture store of e2e/knowledge-fixtures.ts answers every verb in the
   * engine's JSON; rejected nodes leave every answer. */
  const kstore = knowledgeStore();
  /** The fake team layer (TK5). */
  const tstore = o.team ? teamStore(o.team) : null;
  /** The fake start layer (TS2). */
  const sstore = o.teamStart ? startStore(o.teamStart) : null;
  /** The fake chats layer (CH5), over the knowledge store's rows. */
  const cstore = chatsStore(o.chats ?? {}, { refOf: (k) => kstore.rowOf(k), forgetRows: (s) => kstore.forgetRows(s), open: () => slots.values().next().value?.sessionId ?? "" });
  function knowledge(slot: Slot, args: string) {
    const reply = (text: string, data?: unknown, is_error = false) =>
      emit(slot, { type: "command_reply", name: "knowledge", format: "plain", text, is_error, ...(data === undefined ? {} : { data: data as never }) });
    if (typeof o.knowledge === "object") return reply(o.knowledge.error, undefined, true);
    const at = args.search(/\s/);
    const verb = at < 0 ? args : args.slice(0, at);
    const rest = at < 0 ? "" : args.slice(at + 1).trim();
    const stats = kstore.knowledgeStatus().stats;
    const updated = (building: boolean) =>
      emit(slot, { type: "knowledge_updated", nodes: stats.nodes, edges: stats.edges, model_nodes: stats.model_nodes, building, rejected_items: kstore.rejected.size });
    switch (verb) {
      case "":
        return reply("knowledge map", kstore.mapData());
      case "status":
        return reply("knowledge status", kstore.knowledgeStatus());
      case "open":
        // CH6: a chat's `open` names its pieces shared with the team (PG3: and its work record).
        return reply(`open ${rest}`, rest === "ses:ses_1" ? cstore.opened(kstore.openAnswer(rest)) : { answer: cstore.openedNote(rest, kstore.openAnswer(rest)) });
      case "more": {
        // `<name> <relation> [--in] [--kind k] [--offset n] [--limit n]`, as commands/knowledge.rs parses it.
        const words: string[] = [];
        let outgoing = true;
        let kind: string | null = null;
        let offset = 0;
        let limit = 32;
        const it = rest.split(/\s+/);
        for (let i = 0; i < it.length; i++) {
          const w = it[i]!;
          if (w === "--in") outgoing = false;
          else if (w === "--kind") kind = it[++i] ?? null;
          else if (w === "--offset") offset = Number(it[++i]);
          else if (w === "--limit") limit = Math.min(200, Number(it[++i]));
          else words.push(w);
        }
        const relation = words.pop() ?? "";
        return reply(`more ${rest}`, { answer: kstore.moreAnswer(words.join(" "), relation, outgoing, kind, offset, limit) });
      }
      case "made": {
        const r = cstore.made(rest);
        return reply(r.text, r.data, r.error === true);
      }
      case "forget": {
        const r = cstore.forget(rest);
        reply(r.text, r.data, r.error === true);
        return r.error || !rest.includes("--yes") ? undefined : updated(false);
      }
      case "show": {
        if (rest.startsWith("turn:")) {
          const r = cstore.show(rest);
          return reply(r.text, r.data, r.error === true);
        }
        const shown = kstore.showData(rest);
        return "error" in shown ? reply(shown.error, undefined, true) : reply(`show ${rest}`, shown);
      }
      case "find":
        return reply(`find ${rest}`, { answer: kstore.findAnswer(rest) });
      case "path": {
        const [from, to] = rest.split("->").map((x) => x.trim());
        return reply(`path ${rest}`, { answer: kstore.pathAnswer(from ?? "", to ?? "") });
      }
      case "reject": {
        const r = kstore.rejectId(rest);
        if (!r) return reply(`/knowledge reject: ${rest} is not a live model-made node`, undefined, true);
        reply(`rejected ${r.label}`, { rejected: r.id });
        return updated(false);
      }
      case "purge": {
        const n = kstore.expired.n;
        kstore.expired.n = 0;
        reply(`deleted ${n} expired knowledge ${n === 1 ? "entry" : "entries"}`, { purged: n });
        return updated(false);
      }
      case "rebuild":
        reply("rebuilding…");
        updated(true);
        return later(slot, pace, () => updated(false));
      default:
        return reply(`unknown /knowledge verb: ${verb}`, undefined, true);
    }
  }

  /** `POST /pair` body → status and body. */
  function pair(body: string): { status: number; body: string } {
    let secret: unknown;
    try {
      secret = (JSON.parse(body) as { secret?: unknown }).secret;
    } catch {
      return { status: 400, body: "" };
    }
    if (secret !== o.secret || secretUsed) return { status: 403, body: "" };
    secretUsed = true;
    return { status: 200, body: JSON.stringify({ token: o.token }) };
  }

  /** One WebSocket connection: feed it each text frame; `reply` sends a frame back, `close` closes. */
  function connection(out: Reply, close: (code: number) => void) {
    const reply: Reply = (text) => {
      sent.push(text);
      out(text);
    };
    const conn: Conn = { id: `c${++connections}`, send: reply, close, slots: new Set() };
    let initialized = false;
    const respond = (id: unknown, result: unknown) => reply(JSON.stringify({ jsonrpc: "2.0", id, result }));
    const error = (id: unknown, code: number, message: string, data?: unknown) =>
      reply(JSON.stringify({ jsonrpc: "2.0", id, error: { code, message, data } }));
    return (text: string) => {
      let m: { jsonrpc?: unknown; id?: unknown; method?: unknown; params?: Record<string, unknown> };
      try {
        m = JSON.parse(text);
      } catch {
        return error(null, -32700, "parse error");
      }
      if (m.jsonrpc !== "2.0" || m.id === undefined || typeof m.method !== "string") {
        return error(m.id ?? null, -32600, "invalid request");
      }
      const p = m.params ?? {};
      if (m.method === "initialize") {
        if (initialized) return error(m.id, -32600, "already initialized");
        if (p.token !== o.token) {
          error(m.id, -32003, "unauthorized");
          return close(1008);
        }
        if (p.wire !== 1) return error(m.id, -32002, "incompatible wire");
        initialized = true;
        live.add(conn);
        return respond(m.id, {
          wire: 1,
          protocol: 5,
          server: { name: "hae", version: o.version ?? "0.3.0-mock" },
          connection_id: conn.id,
          transport: "websocket",
          paired: true,
          project: o.project,
          yolo_allowed: o.yoloAllowed ?? false,
          limits: { max_message_bytes: 4194304, max_live_sessions: 4, ring_bytes: 33554432 },
          ...(shost ? { setup_needed: shost.needed() } : {}),
          ...(settingsHost ? { settings: true } : {}),
          ...(o.attach ? { attach: MOCK_LIMITS } : {}),
          ...(o.webUi ? { web_ui: o.webUi } : {}),
          ...(o.update ? { update: o.update } : {}),
          ...(terminals && offered() ? { terminal: TERMINAL_INFO } : {}),
        });
      }
      if (!initialized) return error(m.id, -32001, "not initialized");
      if (terminals && m.method.startsWith("terminal/")) {
        const answer = terminals.call(m.method, p, conn.id, (method, params) => notify([conn], method, params));
        return "result" in answer ? respond(m.id, answer.result) : error(m.id, ...answer.error);
      }
      switch (m.method) {
        case "update/start": {
          const { refuse, end } = o.updateStart ?? {};
          if (refuse) return error(m.id, -32009, "not allowed", { reason: refuse });
          respond(m.id, { version: o.update?.latest ?? "" });
          if (end) setTimeout(() => notify([conn], "update/ended", end), pace);
          return;
        }
        case "session/list": {
          const query = typeof p.query === "string" ? p.query.toLowerCase() : "";
          const list: SessionSummary[] = [...sessions.values()]
            .filter((s) => !query || (s.title ?? "").toLowerCase().includes(query))
            .sort((a, b) => b.updated_ms - a.updated_ms)
            .map((s) => ({
              id: s.id,
              title: s.title,
              updated_ms: s.updated_ms,
              created_ms: s.updated_ms,
              model: MOCK_MODELS[0]!.id,
              first_prompt: s.history.find((h) => h.role === "user")?.content ?? null,
              live_slot: [...slots.values()].find((x) => x.sessionId === s.id)?.id ?? null,
            }));
          return respond(m.id, { sessions: list });
        }
        case "session/open": {
          const resume = typeof p.resume === "string" ? p.resume : null;
          let slot = resume ? [...slots.values()].find((s) => s.sessionId === resume) : undefined;
          const attached = Boolean(slot);
          let extras: Partial<Snapshot> = {};
          if (!slot) {
            const session = resume ? sessions.get(resume) : undefined;
            if (resume && !session) return error(m.id, -32004, "unknown session", { session: resume });
            slot = newSlot(session);
            if (!scripted && !resume) {
              scripted = true;
              Object.assign(slot, {
                seq: o.snapshot?.seq ?? 1,
                history: o.snapshot?.history ?? slot.history,
                title: o.snapshot?.title ?? slot.title,
                mode: o.snapshot?.mode ?? slot.mode,
              });
              if (o.snapshot?.settings) slot.settings = o.snapshot.settings;
              if (o.snapshot?.pending) slot.pending = [...o.snapshot.pending];
              if (o.snapshot?.trust) slot.trust = [...o.snapshot.trust];
              const { turn, pending, trust, todos, mcp, busy } = o.snapshot ?? {};
              extras = Object.fromEntries(
                Object.entries({ turn, pending, trust, todos, mcp, busy }).filter(([, v]) => v !== undefined),
              );
              const s = slot;
              (o.script ?? []).forEach((event, i) => setTimeout(() => emit(s, event), (i + 1) * (o.pace ?? 0)));
            }
          }
          conn.slots.add(slot.id);
          return respond(m.id, { slot: slot.id, attached, snapshot: { ...snapshot(slot), ...extras } });
        }
        case "session/attach": {
          const slot = slots.get(String(p.slot));
          if (!slot) return error(m.id, -32004, "unknown slot", { slot: p.slot });
          conn.slots.add(slot.id);
          const after = typeof p.after_seq === "number" ? p.after_seq : null;
          const first = slot.ring[0]?.seq ?? slot.seq + 1;
          if (after === null || after + 1 < first || after > slot.seq) {
            return respond(m.id, { mode: "snapshot", snapshot: snapshot(slot) });
          }
          const missed = slot.ring.filter((e) => e.seq > after);
          respond(m.id, { mode: "replay", from_seq: after + 1, to_seq: slot.seq });
          for (const e of missed) notify([conn], "session/event", { slot: slot.id, seq: e.seq, event: e.event });
          return;
        }
        case "session/detach":
          conn.slots.delete(String(p.slot));
          return respond(m.id, {});
        case "session/op": {
          const slot = slots.get(String(p.slot));
          if (!slot) return error(m.id, -32004, "unknown slot", { slot: p.slot });
          // As the host: a slot this connection detached takes no ops (T53-002).
          if (!conn.slots.has(slot.id)) return error(m.id, -32004, "attach to the slot before sending it ops", { slot: p.slot });
          const result = op(slot, p.op as Op, conn);
          if (result.error) return error(m.id, ...result.error);
          return respond(m.id, { accepted: true });
        }
        case "session/queue_edit": {
          const slot = slots.get(String(p.slot));
          if (!slot || !conn.slots.has(slot.id)) return error(m.id, -32004, "unknown slot", { slot: p.slot });
          const result = queueEdit(slot, Number(p.seq), p.text as string | undefined);
          return result.error ? error(m.id, ...result.error) : respond(m.id, {});
        }
        case "team/export":
          boardExports.push(p);
          if (!o.boardExport) return error(m.id, -32603, "the board was not saved: no team yet");
          return Array.isArray(o.boardExport) ? error(m.id, ...o.boardExport) : respond(m.id, o.boardExport);
        // PG2, as `Slots::rename`: any chat, open or not; nothing else of it changes.
        case "session/rename": {
          const id = String(p.id);
          const title = String(p.title);
          if (o.refuseRename) return error(m.id, ...o.refuseRename);
          const open = [...slots.values()].find((s) => s.sessionId === id);
          const saved = sessions.get(id);
          if (!open && !saved) return error(m.id, -32004, "unknown session", { session: id });
          if (open) open.title = title;
          if (saved) saved.title = title;
          respond(m.id, {});
          return notify(live, "host/sessions_changed", {});
        }
        case "attach/put": {
          const bytes = Uint8Array.from(atob(String(p.data)), (c) => c.charCodeAt(0));
          const name = String(p.name);
          const forced = o.attach?.put?.(name, bytes);
          if (forced && "error" in forced) return error(m.id, ...forced.error);
          const attached: Attached = { kind: "file", name, bytes: bytes.length };
          if (forced) return respond(m.id, { attached: { ...attached, refused: forced.refused } });
          // A PNG says its size in its first bytes; the mock takes any other kind as text.
          const view = new DataView(bytes.buffer);
          if (bytes[0] === 0x89) {
            attached.kind = "image";
            attached.picture = { media_type: "image/png", width: view.getUint32(16), height: view.getUint32(20), bytes: bytes.length, sha256: `up${uploads.size}` };
          }
          const id = `up_${uploads.size + 1}`;
          uploads.set(id, attached);
          return respond(m.id, { id, attached });
        }
        case "attach/drop":
          drops.push(String(p.id));
          return respond(m.id, {});
        case "blob/get": {
          const blob = o.blobs?.[String(p.sha256)];
          return blob ? respond(m.id, blob) : error(m.id, -32602, "no such picture in this chat", { field: "sha256" });
        }
        case "trust/list": {
          const slot = slots.get(String(p.slot));
          if (!slot) return error(m.id, -32004, "unknown slot", { slot: p.slot });
          slot.listed.set(conn.id, { at: Date.now(), hashes: new Map(slot.trust.map((e) => [key(e.item.kind, e.item.id), e.hash])) });
          return respond(m.id, { items: slot.trust, listed_at_ms: Date.now() });
        }
        case "commands/list":
          return respond(m.id, {
            commands: [...(o.commands ?? MOCK_COMMANDS), ...(o.rewind ? REWIND_COMMANDS : []), ...(o.attach?.snippets ? [command("snippet", "list, show, save or delete your prompt snippets", "engine", { takes_args: true, args: "[show <name> | save <name> <text> | delete <name>]", group: "extensions", busy: "now" }), ...snippets.filter((s) => !s.hidden_by).map((s) => command(s.name, s.description, "turn", { source: "custom", snippet: true, takes_args: /\$(ARGUMENTS|[1-9])/.test(s.text) }))] : []), ...(o.team || o.teamStart ? TEAM_COMMANDS.map((n) => command(n, `the team's ${n}`, "engine", { takes_args: true, args: "[verb]", group: "session" })) : []), ...(o.chats ? [command("note", "keep an idea or decision of this chat as a note (yours, never in a prompt)", "engine", { takes_args: true, args: "[<text> | turn <n> <text> | keep <key> [<hash>] | drop <id> | show <id>]", group: "context", busy: "now" })] : []), ...(o.web ? [command("web", "the web engine: status, log, sources, on|off, search, fetch, index, crawl", "engine", { takes_args: true, args: "[log [n] | sources | …]", group: "diagnostics" })] : [])],
          });
        case "models/list": {
          // The stars live in the fixture's config file, as `ui.favorite_models` (UIB1).
          const file = fileRows().find((r) => r.key === "ui.favorite_models")?.value;
          const favorites = Array.isArray(file) ? (file as string[]) : (o.favorites ?? []);
          return respond(m.id, { models: o.models ?? MOCK_MODELS, ...(favorites.length ? { favorites } : {}) });
        }
        case "agents/list":
          return respond(m.id, { agents: o.agents ?? MOCK_AGENTS, subagents: o.subagents ?? [] });
        case "catalog/search":
        case "catalog/get":
        case "catalog/add":
        case "catalog/remove":
          if (!catalog) return error(m.id, -32601, "method not found");
          return void catalog.handle(m.method, p).then((r) => {
            if (m.method === "catalog/add" && "result" in r) {
              const { local_name, entry } = r.result as { local_name: string; entry: string };
              const headers = Object.keys((JSON.parse(entry) as { headers?: Record<string, string> }).headers ?? {});
              settingsHost?.addServer(serverRows(local_name, { type: "remote", url: "", ...(headers.length ? { headers, unset: headers } : {}) }));
            }
            if (m.method === "catalog/remove" && "result" in r) settingsHost?.dropServer((p as { local_name: string }).local_name);
            return "result" in r ? respond(m.id, r.result) : error(m.id, ...r.error);
          });
        default:
          if (m.method.startsWith("settings/") || m.method.startsWith("secrets/") || m.method.startsWith("signin/")) {
            const a = settingsHost ? settingsHost.handle(m.method, p, conn.id) : { error: [-32023, "settings: not in this version yet", { reason: "not_yet" }] as [number, string, unknown] };
            return "error" in a ? error(m.id, ...a.error) : respond(m.id, a.result);
          }
          if (shost && m.method.startsWith("setup/")) {
            void shost.handle(m.method, p).then((a) => ("error" in a ? error(m.id, ...a.error) : respond(m.id, a.result)));
            return;
          }
          return error(m.id, -32601, "method not found");
      }
    };
    // `conn` leaves `live` when closed by the client: see `disconnect`.
  }

  return {
    options: o,
    boardExports,
    /** The set-up's pretend host (what `setup/key_set` received, the saved providers). */
    setup: shost,
    sent,
    /** The fake knowledge store (what `/knowledge reject` changed, for the explorer's tests). */
    knowledge: kstore,
    /** The fake chats layer (what was saved, kept, put on the board, shared or forgotten). */
    chats: cstore,
    /** The fake team layer: the commands the page sent, the state its verbs changed. */
    team: tstore,
    /** The fake start layer: the commands the start page sent. */
    teamStart: sstore,
    /** The pretend catalog host (its `writes`), when `catalog` is set. */
    catalog,
    /** The pretend settings host (its `writes`, `log`, `handEdit`), when `settingsHost` is set. */
    settingsHost,
    cardLinks,
    /** AT5b: uploads taken, ids dropped. */
    uploads,
    drops,
    /** PG1: the engine's answers held by `holdQueue`, now. */
    /** The held turn ends by itself, and the next waiting prompt starts. */
    endTurn: (slot: string) => finish(slots.get(slot)!, { type: "completed" }),
    queueChanged: (slot: string, prompt: number, change: "edited" | "withdrawn" | "started", text?: string) => queueChanged(slots.get(slot)!, prompt, change, text),
    /** PG2: another window changed a chat of the list. */
    sessionsChanged: () => notify(live, "host/sessions_changed", {}),
    tellQueue: () => queueTold.splice(0).forEach((answer) => answer()),
    /** TM4: the pretend terminals, when `terminal` is set. */
    terminals,
    pair,
    connection,
    /** The id of the newest connection. */
    connected: () => `c${connections}`,
    slots,
    sessions,
    /** Every connection closes as a network failure would (1006). */
    drop() {
      for (const c of [...live]) {
        live.delete(c);
        terminals?.left(c.id);
        c.close(1006);
      }
    },
    /** `session/resync` to every subscriber of `slot`. */
    resync(slot: string) {
      notify([...live].filter((c) => c.slots.has(slot)), "session/resync", { slot, reason: "slow_client" });
    },
    /** Emit `event` on `slot` without telling `skip`'s connections (a lost frame). */
    emitHidden(slot: string, event: AgentEvent) {
      const s = slots.get(slot)!;
      s.seq += 1;
      s.ring.push({ seq: s.seq, event });
    },
    /** Another window answered `id`: it leaves the pending set and this connection is not told (a lost frame). */
    answerElsewhere(slot: string, id: string) {
      const s = slots.get(slot)!;
      s.pending = s.pending.filter((q) => q.id !== id);
      s.resolved.set(id, { type: "once" });
    },
    emit(slot: string, event: AgentEvent) {
      emit(slots.get(slot)!, event);
    },
    forget(conn: string) {
      for (const c of live) if (c.id === conn) live.delete(c);
    },
  };
}

export type MockWire = ReturnType<typeof createMockWire>;

/** Route `page`'s `/pair` and `/ws` to a fresh mock (one host for every connection of the page). */
export async function installMockWire(page: Page, options: MockWireOptions = {}, mock = createMockWire(options)) {
  await page.route("**/pair", async (route) => {
    const { status, body } = mock.pair(route.request().postData() ?? "");
    await route.fulfill({ status, body, contentType: "application/json" });
  });
  await page.routeWebSocket("**/ws", (ws) => {
    const feed = mock.connection(
      (text) => ws.send(text),
      (code) => void ws.close({ code }),
    );
    const mine = mock.connected();
    ws.onMessage((message) => {
      if (typeof message === "string") feed(message);
    });
    ws.onClose(() => mock.terminals?.left(mine));
  });
  return mock;
}
