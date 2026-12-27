// One slot's view state, a pure function of (snapshot + events) (UI.md §6.5): `reduce` ignores an event whose `seq` is
// not newer than the state's and any unknown event type, so a replay or a resync is idempotent.
import type {
  AgentEvent,
  JsonValue,
  McpStatus,
  Message,
  PermissionMode,
  PermissionReply,
  PermissionRequest,
  PromptEcho,
  ReminderKind,
  ReplyFormat,
  SeqEvent,
  Settings,
  Snapshot,
  Todo,
  TrustEntry,
  UsageSnapshot,
  Verdict,
} from "../gen";

export type Tone = "quiet" | "info" | "warn" | "error";

export interface ToolBlock {
  kind: "tool";
  id: string;
  name: string;
  /** Raw JSON arguments as the model sent them. */
  args: string;
  title?: string;
  output?: string;
  isError?: boolean;
  metadata?: JsonValue;
  status: "running" | "done" | "error";
  /** An ask for this call is open. */
  waiting: boolean;
  /** How the ask was answered. */
  decision?: string;
  /** Events of a subagent started by this call (`task`). */
  subagent?: { agent: string; sessionId: string; blocks: Block[]; running: boolean };
}

export type Block =
  | { kind: "user"; id: string; text: string }
  | { kind: "assistant"; id: string; text: string; reasoning: string; streaming: boolean }
  | ToolBlock
  | { kind: "notice"; id: string; tone: Tone; text: string; startup?: boolean }
  | { kind: "divider"; id: string; text: string }
  | { kind: "command"; id: string; name: string; format: ReplyFormat; text: string; isError: boolean }
  | { kind: "verdict"; id: string; verdict: Verdict };

type DistOmit<T, K extends PropertyKey> = T extends unknown ? Omit<T, K> : never;
/** A block before it gets its id. */
type NewBlock = DistOmit<Block, "id">;

export interface SlotState {
  seq: number;
  slot: string;
  sessionId: string;
  title?: string | null;
  settings?: Settings;
  mode?: PermissionMode;
  busy: boolean;
  blocks: Block[];
  /** Next block number (ids stay stable while a block grows). */
  next: number;
  pending: PermissionRequest[];
  todos: Todo[];
  usage?: UsageSnapshot | null;
  verdict?: Verdict | null;
  retry?: { attempt: number; delayMs: number; message: string };
  compacting: boolean;
  mcp: Record<string, McpStatus>;
  trust: TrustEntry[];
  /** Trust items announced pending since the last `TrustState`. */
  trustPending: string[];
  /** Prompts accepted by the host (`session/prompt`, from any tab) whose turn has not started: the oldest becomes
   * a user row at the next `TurnStarted` (UI3). */
  waiting: PromptEcho[];
  /** TKL: the proposer's open card question for this chat (KNOWLEDGE-CORE-2 §6.3), until answered or the next turn. */
  card?: CardProposed | null;
}

export type CardProposed = Extract<AgentEvent, { type: "card_proposed" }>;

export const emptySlot: SlotState = {
  seq: 0,
  slot: "",
  sessionId: "",
  busy: false,
  blocks: [],
  next: 0,
  pending: [],
  todos: [],
  compacting: false,
  mcp: {},
  trust: [],
  trustPending: [],
  waiting: [],
};

/** The engine sends each startup line (config warnings, the web engine's first-use notice) as an `Error` event that
 * starts with `config: ` (`hae-core` `run.rs`). They are not errors of a turn: a warning, or a notice. */
export const STARTUP_PREFIX = "config: ";
/** The first line of the web engine's first-use notice (`hae-core/src/web.rs` `FIRST_USE`, §1.5). */
const WEB_NOTICE = "Web tools are on.";

export function startupLine(message: string): { tone: "info" | "warn"; text: string } | null {
  if (!message.startsWith(STARTUP_PREFIX)) return null;
  const text = message.slice(STARTUP_PREFIX.length);
  return { tone: text.startsWith(WEB_NOTICE) ? "info" : "warn", text };
}

/** Nothing has happened in this chat yet: no blocks, or only startup lines (the empty chat still shows). */
export function emptyChat(blocks: Block[]): boolean {
  return blocks.every((b) => b.kind === "notice" && b.startup);
}

/** Plain words for a reminder kind (as the TUI). */
export const REMINDER_WORDS: Record<ReminderKind, string> = {
  empty_answer: "reminded the model: the answer was empty",
  markup: "reminded the model: tool markup in the text",
  announced_intent: "reminded the model: it announced a step without doing it",
  failed_command: "reminded the model: a command failed",
  degenerate: "reminded the model: the answer repeated itself",
  verify_edits: "reminded the model: check the edits",
  repeated_error: "reminded the model: the same error again",
  cut_off: "reminded the model: the answer was cut off",
  hook: "reminded the model: a hook asked to continue",
  verdict: "reminded the model: the turn's evidence",
  knowledge_hint: "reminded the model: the knowledge map has that name",
};

export function replyWords(reply: PermissionReply): string {
  switch (reply.type) {
    case "once":
      return "allowed once";
    case "always":
      return "allowed for this session";
    case "reject":
      return reply.feedback ? `rejected: ${reply.feedback}` : "rejected";
  }
}

type Builder = { blocks: Block[]; next: number };

function add(b: Builder, block: NewBlock & { id?: string }): void {
  b.blocks.push({ ...block, id: block.id ?? `b${b.next++}` } as Block);
}

/** A stored user message without the `<project_knowledge>` block the engine attached (RETR; as
 * `hae_protocol::text::without_knowledge`). */
export function withoutKnowledge(content: string): string {
  const i = content.lastIndexOf("\n\n<project_knowledge>\n");
  return i < 0 ? content : content.slice(0, i);
}

/** History messages (a session file) as blocks: tool results join their call. */
export function fromHistory(messages: Message[], b: Builder = { blocks: [], next: 0 }): Builder {
  for (const m of messages) {
    if (m.role === "user") add(b, { kind: "user", text: withoutKnowledge(m.content) });
    else if (m.role === "assistant") {
      if (m.content || m.reasoning) {
        add(b, { kind: "assistant", text: m.content ?? "", reasoning: m.reasoning ?? "", streaming: false });
      }
      for (const call of m.tool_calls ?? []) {
        add(b, { kind: "tool", id: call.id, name: call.name, args: call.arguments, status: "done", waiting: false });
      }
    } else if (m.role === "tool") {
      const i = b.blocks.findIndex((x) => x.kind === "tool" && x.id === m.tool_call_id);
      if (i >= 0) {
        // UI9: the display data the call finished with (absent in older session files).
        const meta = m.metadata as { title?: unknown } | null | undefined;
        b.blocks[i] = {
          ...(b.blocks[i] as ToolBlock),
          output: m.content,
          metadata: m.metadata,
          title: typeof meta?.title === "string" ? meta.title : undefined,
          isError: m.is_error ?? false,
          status: m.is_error ? "error" : "done",
        };
      }
    }
  }
  return b;
}

/** The state a snapshot describes: its history, then its turn events folded. */
export function fromSnapshot(s: Snapshot): SlotState {
  const b = fromHistory(s.history);
  let state: SlotState = {
    ...emptySlot,
    seq: 0,
    slot: s.slot,
    sessionId: s.session_id,
    title: s.title,
    settings: s.settings,
    mode: s.mode,
    busy: s.busy,
    blocks: b.blocks,
    next: b.next,
    todos: s.todos,
    usage: s.usage,
    verdict: s.verdict,
    mcp: s.mcp,
    trust: s.trust,
  };
  // The running turn's events and the prompts since the idle point, in `seq` order (UI3).
  const steps: ({ prompt: PromptEcho } | { event: SeqEvent })[] = [
    ...(s.prompts ?? []).map((prompt) => ({ prompt })),
    ...s.turn.map((event) => ({ event })),
  ].sort((a, b) => ("prompt" in a ? a.prompt.seq : a.event.seq) - ("prompt" in b ? b.prompt.seq : b.event.seq));
  for (const step of steps) state = "prompt" in step ? prompt(state, step.prompt) : reduce(state, step.event);
  // The snapshot's own lists are the truth at its `seq` (its turn events may be merged).
  return { ...state, seq: s.seq, busy: s.busy, pending: s.pending, todos: s.todos, mcp: s.mcp, trust: s.trust };
}

/** Apply one event to a list of blocks (the slot's, or a subagent's under its call). */
function applyBlocks(blocks: Block[], next: number, e: AgentEvent): Builder {
  const b: Builder = { blocks, next };
  const last = blocks[blocks.length - 1];
  const replace = (i: number, block: Block) => {
    b.blocks = blocks.slice();
    b.blocks[i] = block;
  };
  const toolIndex = (id: string | null | undefined) =>
    id == null ? -1 : blocks.findIndex((x) => x.kind === "tool" && x.id === id);
  const push = (block: NewBlock) => {
    b.blocks = endStreaming(blocks).concat({ ...block, id: `b${b.next++}` } as Block);
  };
  switch (e.type) {
    case "text_delta":
    case "reasoning_delta": {
      const key = e.type === "text_delta" ? "text" : "reasoning";
      if (last?.kind === "assistant" && last.streaming) {
        replace(blocks.length - 1, { ...last, [key]: last[key] + e.text });
      } else {
        push({ kind: "assistant", text: "", reasoning: "", streaming: true, [key]: e.text } as NewBlock);
      }
      break;
    }
    case "tool_call_started": {
      const ended = endStreaming(blocks);
      b.blocks = ended.concat({
        kind: "tool",
        id: e.call.id,
        name: e.call.name,
        args: e.call.arguments,
        status: "running",
        waiting: false,
      });
      break;
    }
    case "tool_call_finished": {
      const i = toolIndex(e.call_id);
      if (i >= 0) {
        const t = blocks[i] as ToolBlock;
        replace(i, {
          ...t,
          title: e.title,
          output: e.output,
          isError: e.is_error,
          metadata: e.metadata,
          status: e.is_error ? "error" : "done",
          waiting: false,
          subagent: t.subagent && { ...t.subagent, running: false },
        });
      }
      break;
    }
    case "permission_requested": {
      const i = toolIndex(e.request.tool_call_id);
      if (i >= 0) replace(i, { ...(blocks[i] as ToolBlock), waiting: true });
      break;
    }
    case "permission_resolved": {
      const i = blocks.findIndex((x) => x.kind === "tool" && x.waiting);
      if (i >= 0) replace(i, { ...(blocks[i] as ToolBlock), waiting: false, decision: replyWords(e.reply) });
      break;
    }
    case "subagent": {
      const i = toolIndex(e.parent_call_id);
      if (i < 0) break;
      const t = blocks[i] as ToolBlock;
      const sub = t.subagent ?? { agent: e.agent, sessionId: e.session_id, blocks: [], running: true };
      const inner = applyBlocks(sub.blocks, b.next, e.event);
      b.next = inner.next;
      const running = e.event.type === "turn_finished" ? false : sub.running;
      replace(i, { ...t, subagent: { ...sub, blocks: inner.blocks, running } });
      break;
    }
    case "error": {
      const line = startupLine(e.message);
      if (line) {
        // Once: the same line again (a replay, a second engine start) is not drawn twice.
        if (!blocks.some((x) => x.kind === "notice" && x.startup && x.text === line.text)) push({ kind: "notice", startup: true, ...line });
        break;
      }
      b.blocks = endStreaming(blocks);
      push({ kind: "notice", tone: "error", text: e.message });
      break;
    }
    case "reminder":
      push({ kind: "notice", tone: "quiet", text: REMINDER_WORDS[e.kind] ?? `reminded the model (${e.kind})` });
      break;
    case "knowledge_attached":
      push({ kind: "notice", tone: "quiet", text: `knowledge map: ${e.hits} hit${e.hits === 1 ? "" : "s"} attached` });
      break;
    case "hook_finished": {
      const bad = ["block", "failed", "timeout"].includes(e.outcome);
      push({
        kind: "notice",
        tone: bad ? "warn" : "quiet",
        text: `hook ${e.id} (${e.event}): ${e.outcome}, ${e.duration_ms} ms`,
      });
      break;
    }
    case "command_reply":
      push({ kind: "command", name: e.name, format: e.format, text: e.text, isError: e.is_error });
      break;
    case "compaction_finished":
      push({ kind: "divider", text: "history compacted" });
      break;
    case "turn_verdict":
      push({ kind: "verdict", verdict: e.verdict });
      break;
    case "turn_finished": {
      b.blocks = endStreaming(blocks);
      const r = e.reason;
      const words =
        r.type === "interrupted"
          ? "interrupted"
          : r.type === "permission_rejected"
            ? "stopped: a request was rejected"
            : r.type === "max_steps"
              ? "stopped: step limit reached"
              : null;
      const blocksNow = b.blocks;
      if (words) b.blocks = blocksNow.concat({ kind: "notice", tone: "quiet", text: words, id: `b${b.next++}` });
      if (r.type === "failed")
        b.blocks = blocksNow.concat({ kind: "notice", tone: "error", text: `failed: ${r.message}`, id: `b${b.next++}` });
      break;
    }
    default:
      break;
  }
  return b;
}

/** The streaming assistant block, wherever it is, marked finished. */
function endStreaming(blocks: Block[]): Block[] {
  const i = blocks.findLastIndex((b) => b.kind === "assistant" && b.streaming);
  if (i < 0) return blocks;
  const copy = blocks.slice();
  copy[i] = { ...(blocks[i] as Extract<Block, { kind: "assistant" }>), streaming: false };
  return copy;
}

/** A user row for a command line the composer sent (`/review …`): the host echoes only `UserInput` prompts. */
export function userInput(state: SlotState, text: string): SlotState {
  return { ...state, blocks: state.blocks.concat({ kind: "user", text, id: `b${state.next}` }), next: state.next + 1 };
}

/** Fold one `session/prompt`: it waits for its turn. */
export function prompt(state: SlotState, p: PromptEcho): SlotState {
  if (p.seq <= state.seq) return state;
  return { ...state, seq: p.seq, waiting: state.waiting.concat({ seq: p.seq, text: p.text }) };
}

/** Fold one event into the state. */
export function reduce(state: SlotState, { seq, event: e }: SeqEvent): SlotState {
  if (seq <= state.seq) return state;
  let s: SlotState = { ...state, seq };
  switch (e.type) {
    case "session_started":
      return { ...s, sessionId: e.session_id ?? s.sessionId, settings: pick(e) };
    case "settings_changed":
      return { ...s, settings: pick(e) };
    case "mode_changed":
      return { ...s, mode: e.mode };
    case "session_loaded": {
      const b = fromHistory(e.messages, { blocks: [], next: s.next });
      return { ...s, sessionId: e.session_id, title: e.title, blocks: b.blocks, next: b.next, pending: [], todos: [], waiting: [], card: null };
    }
    case "turn_started": {
      // The oldest waiting prompt is what this turn runs (a turn a command started takes it early: UI3 limit).
      const [first, ...rest] = s.waiting;
      const started = first ? userInput({ ...s, waiting: rest }, first.text) : s;
      return { ...started, busy: true, retry: undefined, card: null };
    }
    case "card_proposed":
      return { ...s, card: e };
    case "turn_finished":
      s = { ...s, busy: false, retry: undefined, compacting: false, pending: [] };
      break;
    case "permission_requested":
      s = { ...s, pending: s.pending.concat(e.request) };
      break;
    case "permission_resolved":
      s = { ...s, pending: s.pending.filter((r) => r.id !== e.request_id) };
      break;
    case "retrying":
      return { ...s, retry: { attempt: e.attempt, delayMs: e.delay_ms, message: e.message } };
    case "usage_updated":
      return { ...s, usage: { usage: e.usage, context_window: e.context_window } };
    case "todos_updated":
      return { ...s, todos: e.todos };
    case "compaction_started":
      return { ...s, compacting: true };
    // `/compact` outside a turn that failed says only its error (T103-011).
    case "error":
      if (!s.busy) s = { ...s, compacting: false };
      break;
    case "compaction_finished":
      s = { ...s, compacting: false };
      break;
    case "mcp_status_changed":
      return { ...s, mcp: { ...s.mcp, [e.server]: e.status } };
    case "trust_pending": {
      const key = `${e.item.kind}:${e.item.id}`;
      return s.trustPending.includes(key) ? s : { ...s, trustPending: s.trustPending.concat(key) };
    }
    case "trust_state":
      return { ...s, trust: e.items, trustPending: [] };
    case "turn_verdict":
      s = { ...s, verdict: e.verdict };
      break;
    case "text_delta":
    case "tool_call_started":
      s = { ...s, retry: undefined };
      break;
    default:
      break;
  }
  const { blocks, next } = applyBlocks(s.blocks, s.next, e);
  return blocks === s.blocks && next === s.next ? s : { ...s, blocks, next };
}

function pick(e: { agent: string; model: string; thinking: boolean; reasoning_budget: number | null }): Settings {
  return { agent: e.agent, model: e.model, thinking: e.thinking, reasoning_budget: e.reasoning_budget };
}

/** Trust items waiting for the user: pending entries of the last `TrustState`, and those announced since. */
export function trustWaiting(s: SlotState): number {
  return s.trust.filter((t) => t.status === "pending").length + s.trustPending.length;
}
