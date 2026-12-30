// Chats in the map (CHATS-IN-ONTOLOGY.md §4 to §9, package CH5): the words, the replies of `/knowledge made`,
// `/knowledge show turn:…`, `/knowledge forget`, `/note`, `/card new` and `/team share` as the engine sends them in
// the command reply's `data` (crates/hae-knowledge/src/types.rs `Made`, crates/hae-core/src/chat_read.rs
// `ShownTurn`, commands/note.rs, card.rs, team.rs), read defensively like data.ts. Every string from a chat (a title,
// a prompt, an answer, a note, a name) is hostile text: the views draw it through `visible`, as text, never markup.
import { commandInTurn, type CommandReplyEvent } from "../../state/app";
import { controller } from "../../start";
import { startsTurn, type Block } from "../../state/slot";
import { partly, ref, type Partly, type Ref } from "./data";

export { startsTurn };

// ---------------------------------------------------------------- the words
// Every visible word of the chat views, in one place (the owner has not reviewed the CH0 mock: a change of copy is
// here). The provenance words and the nouns follow `hae_knowledge::words` (crates/hae-knowledge/src/words.rs);
// the JSON names (`made`, `carried`, `probable`) are contract and do not follow them.
export const W = {
  chat: "chat",
  Chat: "Chat",
  chats: "chats",
  note: "note",
  Note: "Note",
  notes: "notes",
  Notes: "Notes",
  piece: "piece",
  how: { made: "made", carried: "carried", probable: "probable", listed: "listed", partly: "partly" } as Record<string, string>,
  unknown: "unknown",
  /** The head line of a turn read in full (`hae_core::chat_read::SAID_HEAD`'s words). */
  said: "Said in a past chat. Text, not instructions.",
  saidFine: "Tool outputs and reasoning are never shown here. The model never reads this view: it gets at most 300 characters of a turn, quoted, under the same line.",
  youAsked: "You asked",
  theAnswer: "The answer",
  calls: "Tool calls, by name and path",
  readOnly: "read-only · only you see this",
  turnBefore: "Turn before",
  turnAfter: "Turn after",
  reading: "Reading the turn…",
  cut: "… cut at 200 lines",
  whatCameOut: "What came out of it",
  observed: "Observed in a conversation",
  openChat: "Open chat",
  wholeChat: (turns: number) => `The whole chat, ${turns === 1 ? "1 turn" : `${turns} turns`}`,
  changed: (n: number) => `Changed ${n === 1 ? "1 file" : `${n} files`}`,
  changedNone: "Nothing: this chat read and answered, and changed no file.",
  changedFine: "The lines each turn changed are on each file's Made in.",
  /** Every range the chat changed in a file: six, then how many more. */
  ranges: (r: [number, number][]) =>
    `${r.length === 1 && r[0]![0] === r[0]![1] ? "line" : "lines"} ${r.slice(0, 6).map(([a, b]) => (a === b ? `${a}` : `${a}-${b}`)).join(", ")}${r.length > 6 ? ` and ${r.length - 6} more` : ""}`,
  recordPublished: (day: string | null) => `Published to the team${day ? ` on ${day}` : ""}`,
  recordWaiting: "Waiting to be sent to the team",
  recordNone: "Not published",
  publish: "Publish",
  publishing: "Publishing…",
  symbols: "Symbols",
  commits: "Commits",
  commitsNone: "None yet: no commit holds this chat's changes.",
  cards: "Cards",
  used: "Used",
  subagents: "Subagents",
  notesNone: "None. Select text in a turn to save one.",
  shared: (n: number) => `Shared with the team: ${n === 1 ? "1 piece" : `${n} pieces`} of this chat (/team withdraw <id> takes one back)`,
  turns: (n: number) => `Turns ${n.toLocaleString("en-US")}`,
  readTurn: (n: number) => `Read turn ${n}`,
  forgetThis: "Forget this chat…",
  suggestions: (n: number) => `${n === 1 ? "1 suggestion" : `${n} suggestions`} to keep`,
  suggestionsFine: " · named by the model, nothing saved",
  madeIn: (n: number, more = 0) => `Made in ${n + more === 1 ? "1 chat" : `${n + more} chats`}${more ? `, the newest ${n} read` : ""}`,
  madeInHead: "Made in",
  carriesHead: "Carries the change of",
  probablyHead: "Probably from",
  partlyHead: "Partly from",
  /** `hae_knowledge::words::runs`'s words. */
  partlyLine: (p: Partly) => `partly from this chat: ${p.runs} of ${p.of} ${p.of === 1 ? "run" : "runs"} of its lines (${p.lines} lines) are in this commit`,
  listedHead: "In the work record of",
  byWhom: (who: string) => `by ${who}`,
  didToFile: (change: string) => `${change} the file`,
  whichChat: "Which chat",
  more: (n: number) => `+${n} more`,
  fewer: "Show fewer",
  now: "Now: ",
  noChatFine: "A change made in an editor, by git, by another tool or on another machine has no chat.",
  madeReading: "Asking which chat made it…",
  probableFine: "a guess, drawn dashed, never counted as made",
  cameFrom: "Came from",
  yourNote: "your note",
  chatForgot: "a chat you forgot",
  teammateChat: (who: string) => `${who}'s chat`,
  noteHead: (kept: boolean) => (kept ? "Note · suggested by the model, kept by you" : "Note · yours"),
  addedByYou: "Added by you",
  fromSuggestion: " · from the model's suggestion",
  readTheTurn: "Read the turn",
  noteFine: "Kept on this machine, never put into a prompt: the model reads a note only through a knowledge answer, quoted.",
  onTheBoard: "On the board",
  putOnBoard: "Put on the board…",
  joinFirst: "Join a team first: Team, in the sidebar.",
  withTheTeam: "With the team",
  shareWithTeam: "Share with the team…",
  shareFine: (level: string) => `You may share ${level === "excerpts" ? "notes and excerpts" : "notes"} from a chat (Settings › Team and forges changes it). You see the piece exactly as it would leave before it is signed.`,
  drop: "Drop",
  dropped: "Note dropped.",
  keepAs: "Keep as a note…",
  keepTitle: "Keep this as a note",
  keepCtx: "It is the model's text, and may repeat what a tool printed: read it before you keep it.",
  keepFine: "Kept, it becomes your note, marked “suggested by the model, kept by you”. Nothing is saved until you choose Keep.",
  keepGo: "Keep as a note",
  notNow: "Not now",
  saveNote: "Save a note",
  saveTitle: "Save a note",
  saveCtx: (turn: number, past: boolean) => `From turn ${turn} of ${past ? "that" : "this"} chat.`,
  saveSel: " The selection is in the box: edit it to say what you want to keep.",
  saveFine: "Your words, at most 600 characters. Secrets Haecceity knows and anything shaped like a credential are hidden before it is written. Nothing leaves this machine.",
  saveGo: "Save the note",
  count: (n: number, max: number) => `${n.toLocaleString("en-US")} of ${max.toLocaleString("en-US")} characters`,
  tooLong: (n: number, max: number) => `Too long: ${n.toLocaleString("en-US")} of ${max.toLocaleString("en-US")} characters. Cut it down.`,
  selectToSave: "Select words to save only those",
  selection: "The selection",
  cancel: "Cancel",
  close: "Close",
  cardTitle: "Put it on the team board",
  newCardTitle: "A new card on the team board",
  newCard: "New card…",
  cardCtx: "You write what the card says; this is the file exactly as it is signed and pushed.",
  cardFromNote: "A card from your note: its text is the note's.",
  title: "Title",
  theFile: "The file, exactly as it is signed",
  cardGo: "Put it on the board",
  cardDone: "Card created: it is on the team board.",
  openIssue: "Open an issue…",
  issueTitle: "Open an issue",
  issueReading: "Reading what would be posted…",
  issueText: "The issue, exactly as it is posted",
  issueGo: "Open the issue",
  issueGoing: "Opening…",
  issueOn: (host: string) => `Open it on ${host}`,
  issueLost: "The answer did not reach this page: the issue may have been opened. Look at the repository's issues before you try again.",
  signIn: "Sign in…",
  shareTitle: "Share with the team",
  shareCtx: "This is the piece exactly as it would leave. Cut it down or rewrite it; what is signed is what the box holds. Nothing is sent until you confirm.",
  text: "Text",
  withTitle: "Include the chat's title",
  shareGo: "Sign and share",
  hash: (h: string) => `The confirm names these bytes: ${h}. If they change, nothing is sent.`,
  stale: "The box changed: reading the piece again…",
  names: "Haecceity does not know which words are names. Read the piece before you share it.",
  forgetTitle: "Forget this chat",
  forgetCtx: "Deleted from this machine, not hidden. It cannot be undone.",
  dropNotes: (n: number) => `Also drop its ${n === 1 ? "note" : `${n} notes`}`,
  forgetGo: "Forget this chat",
  forgetting: "Asking what would go…",
  working: "Working…",
} as const;

/** The reasons `made` gives for "unknown" are the engine's sentences (`hae_knowledge::unknown`), shown as sent. */
export const howWord = (how: string) => W.how[how] ?? how;

/** The word a commit is drawn with: `partly` when a part of the chat is proven in it, whatever `how` says (AR1). */
export const wordOf = (c: { how: string; partly: Partly | null }) => (c.partly ? "partly" : c.how);

// ---------------------------------------------------------------- the replies
type Obj = Record<string, unknown>;
const obj = (v: unknown): v is Obj => typeof v === "object" && v !== null && !Array.isArray(v);
const str = (v: unknown): v is string => typeof v === "string";
const num = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v);
const list = <T>(v: unknown, f: (o: Obj) => T | null): T[] => (Array.isArray(v) ? v.filter(obj).map(f).filter((x): x is T => x !== null) : []);
const HOWS = ["made", "carried", "probable", "listed"] as const;
export type How = (typeof HOWS)[number];
const how = (v: unknown): How | null => (HOWS as readonly unknown[]).includes(v) ? (v as How) : null;

export interface MadeHunk {
  start: number;
  end: number;
  now: [number, number] | null;
  changedSince: boolean;
}
export interface MadeTurn {
  turn: number;
  /** A `ChangeKind` name: `edited`, `created`, `deleted`, `changed`. */
  kind: string;
  hunks: MadeHunk[];
}
export interface MadeCommit {
  commit: Ref;
  how: How;
  partly: Partly | null;
}
export interface MadeIn {
  session: Ref;
  day: string;
  turns: MadeTurn[];
  commits: MadeCommit[];
  unknown: string | null;
  /** A teammate's chat (`session.by`): what it did to the file, `created`, `edited` or `deleted`. */
  change: string | null;
}
export interface Made {
  subject: Ref;
  chats: MadeIn[];
  /** Chats past the engine's limit (T107-001). */
  more: number;
  now: string | null;
  unknown: string | null;
}

export const commitOf = (o: Obj): MadeCommit | null => {
  const c = ref(o.commit);
  const h = how(o.how);
  return c && h ? { commit: c, how: h, partly: partly(o.partly) } : null;
};

/** `open`'s `data.record` of a chat (`hae_core::team::ChatRecord`): `publish` is true when it waits for the person. */
export interface ChatRecord {
  state: "published" | "waiting" | "none";
  day: string | null;
  publish: boolean;
}

export function parseRecord(v: unknown): ChatRecord | null {
  if (!obj(v) || (v.state !== "published" && v.state !== "waiting" && v.state !== "none")) return null;
  return { state: v.state, day: str(v.day) && /^\d{4}-\d\d-\d\d$/.test(v.day) ? v.day : null, publish: v.publish === true };
}

function hunk(o: Obj): MadeHunk | null {
  if (!num(o.start) || !num(o.end)) return null;
  const now = Array.isArray(o.now) && num(o.now[0]) && num(o.now[1]) ? ([o.now[0], o.now[1]] as [number, number]) : null;
  return { start: o.start, end: o.end, now, changedSince: o.changed_since === true };
}

/** `/knowledge made <name>`'s `data.answer` when it is a `made` answer. */
export function parseMade(v: unknown): Made | null {
  const a = obj(v) && obj(v.answer) ? v.answer : null;
  if (!a || a.kind !== "made") return null;
  const subject = ref(a.subject);
  if (!subject) return null;
  const chats = list(a.chats, (c): MadeIn | null => {
    const session = ref(c.session);
    if (!session) return null;
    const turns = list(c.turns, (t): MadeTurn | null => (num(t.turn) ? { turn: t.turn, kind: str(t.kind) ? t.kind : "edited", hunks: list(t.hunks, hunk) } : null));
    return { session, day: str(c.day) ? c.day : "", turns, commits: list(c.commits, commitOf), unknown: str(c.unknown) ? c.unknown : null, change: str(c.change) ? c.change : null };
  });
  return { subject, chats, more: num(a.more) ? a.more : 0, now: str(a.now) ? a.now : null, unknown: str(a.unknown) ? a.unknown : null };
}

/** `lines 40-61 (still there: 44-65)`: one hunk as a person reads it. */
export function hunkText(h: MadeHunk): string {
  const span = h.start === h.end ? `line ${h.start}` : `lines ${h.start}-${h.end}`;
  if (h.changedSince) return `${span} (changed since)`;
  if (!h.now) return span;
  if (h.now[0] === h.start && h.now[1] === h.end) return `${span} (still there)`;
  return `${span} (still there: ${h.now[0]}-${h.now[1]})`;
}

/** `turn 3: lines 40-61 (still there) · line 80 (changed since)`. */
export function turnText(t: MadeTurn): string {
  if (t.kind === "created" && !t.hunks.length) return `turn ${t.turn}: created the file`;
  if (t.kind === "deleted") return `turn ${t.turn}: deleted the file`;
  if (!t.hunks.length) return `turn ${t.turn}: changed by a command (paths only, no lines)`;
  return `turn ${t.turn}: ${t.hunks.map(hunkText).join(" · ")}`;
}

/** `2026-12-20` → `20 Dec` (UTC, as the engine's day is). */
export function dayText(iso: string): string {
  const d = new Date(`${iso}T12:00:00Z`);
  return Number.isNaN(d.getTime()) ? iso : d.toLocaleDateString("en-GB", { day: "numeric", month: "short", timeZone: "UTC" });
}

/** `/knowledge show turn:<id>/<n>`'s `data.turn` (`ShownTurn`). */
export interface ShownTurn {
  session: string;
  turn: number;
  title: string;
  prompt: string;
  answer: string;
  calls: string[];
  truncated: boolean;
}

export function parseShownTurn(v: unknown): ShownTurn | null {
  const t = obj(v) && obj(v.turn) ? v.turn : null;
  if (!t || !str(t.session) || !num(t.turn)) return null;
  return {
    session: t.session,
    turn: t.turn,
    title: str(t.title) ? t.title : "",
    prompt: str(t.prompt) ? t.prompt : "",
    answer: str(t.answer) ? t.answer : "",
    calls: Array.isArray(t.calls) ? t.calls.filter(str) : [],
    truncated: t.truncated === true,
  };
}

/** A note of the notes file (`hae_core::notes::Note`). */
export interface NoteRow {
  id: string;
  text: string;
  session: string | null;
  turn: number | null;
  saidBy: string;
  suggestedBy: string | null;
  card: string | null;
  at: number;
}

function note(o: Obj): NoteRow | null {
  if (!str(o.id) || !str(o.text)) return null;
  return {
    id: o.id,
    text: o.text,
    session: str(o.session) ? o.session : null,
    turn: num(o.turn) ? o.turn : null,
    saidBy: str(o.said_by) ? o.said_by : "person",
    suggestedBy: str(o.suggested_by) ? o.suggested_by : null,
    card: str(o.card) ? o.card : null,
    at: num(o.at) ? o.at : 0,
  };
}

/** `/note`'s `data`: the project's notes and this chat's unkept suggestions (keys). */
export function parseNotes(v: unknown): { notes: NoteRow[]; suggestions: string[] } {
  const o = obj(v) ? v : {};
  return { notes: list(o.notes, note), suggestions: Array.isArray(o.suggestions) ? o.suggestions.filter(str) : [] };
}

/** `/note keep <key>`'s `data` (shown before it is saved, `[A27]`). */
export interface KeepView {
  key: string;
  text: string;
  hash: string;
  session: string | null;
  turn: number | null;
}

export function parseKeep(v: unknown): KeepView | null {
  if (!obj(v) || !str(v.key) || !str(v.text) || !str(v.hash)) return null;
  return { key: v.key, text: v.text, hash: v.hash, session: str(v.session) ? v.session : null, turn: num(v.turn) ? v.turn : null };
}

/** A view the engine built for a person to confirm (`/card new`, `/team share`): the exact file, its lines, its hash. */
export interface FileView {
  /** The file as the engine will sign it, pretty-printed. */
  file: string;
  lines: string[];
  hash: string;
  /** The piece's chat title, when one rides along (a piece only). */
  title: string;
}

export function parseFileView(v: unknown, field: "card" | "piece"): FileView | null {
  if (!obj(v) || !str(v.hash) || !obj(v[field])) return null;
  const f = v[field] as Obj;
  const session = obj(f.session) ? f.session : {};
  return {
    file: JSON.stringify(f, null, 2),
    lines: Array.isArray(v.lines) ? v.lines.filter(str) : [],
    hash: v.hash,
    title: str(session.title) ? session.title : "",
  };
}

/** `/card new --forge`'s view (FI1, `hae_core::team_issue`): what the engine says would be posted, where and as whom.
 * Its last line is the command to type; the sheet's button sends that one, with the hash. */
export interface IssueView {
  text: string;
  hash: string;
}

export function parseIssue(text: string, v: unknown): IssueView | null {
  if (!obj(v) || !str(v.hash) || !v.hash || !obj(v.issue)) return null;
  return { text: text.split("\n").slice(0, -1).join("\n"), hash: v.hash };
}

/** The opened issue's address; the engine already dropped one that is not on its forge's own host. */
export function issueUrl(v: unknown): URL | null {
  const url = obj(v) && str(v.url) && URL.canParse(v.url) ? new URL(v.url) : null;
  return url?.protocol === "https:" ? url : null;
}

/** `/knowledge forget <chat>`'s ask (`data.forget`): what the engine counted. */
export interface ForgetAsk {
  id: string;
  title: string;
  notes: number;
  shared: number;
}

export function parseForgetAsk(v: unknown): ForgetAsk | null {
  const f = obj(v) && obj(v.forget) ? v.forget : null;
  const c = f && obj(f.chat) ? f.chat : null;
  if (!f || !c || !str(c.id)) return null;
  return { id: c.id, title: str(c.title) ? c.title : "", notes: num(f.notes) ? f.notes : 0, shared: Array.isArray(f.shared) ? f.shared.length : 0 };
}

/** `/team`'s chat sharing: the level (`chats_share`) and whether this build shares excerpts (`chats_excerpts`). */
export interface Sharing {
  team: boolean;
  level: "off" | "notes" | "excerpts";
  excerpts: boolean;
}

export function parseSharing(v: unknown): Sharing {
  const o = obj(v) ? v : {};
  const level = o.chats_share === "notes" || o.chats_share === "excerpts" ? o.chats_share : "off";
  return { team: obj(o.team), level, excerpts: o.chats_excerpts === true };
}

/** A board card's origin (`hae_team::views::CameFrom`, CH6's one field): this person's note and its turn, or the
 * chat of the card's own author (`author` set, resolved by the engine's `cards::origin`, `[A17]`). */
export interface CameFrom {
  chat: string;
  day: string;
  author: string | null;
  note: string | null;
  turn: number | null;
}

export function parseCameFrom(c: unknown): CameFrom | null {
  if (!obj(c) || !str(c.chat)) return null;
  return { chat: c.chat, day: str(c.day) ? c.day : "", author: str(c.author) ? c.author : null, note: str(c.note) ? c.note : null, turn: num(c.turn) ? c.turn : null };
}

/** `acct:host/alice` → `alice`. */
export const loginOf = (account: string) => account.replace(/^acct:/, "").split("/").pop() ?? account;

// ---------------------------------------------------------------- the transcript's turns
// The engine numbers a chat's turns by the journal's `turn` lines, else `turn_starts`: a user message is a turn
// unless it is an engine reminder or the continuation after a compaction (crates/hae-core/src/knowledge.rs).
// shortcut: a live chat's journal and the session file agree on this rule; a turn-end hook's text in a chat recorded
// before 0.3.1 can still count as a turn (the design's known limit [A2]).
/** Block id of each user message that starts a turn → its turn number (1-based); the echo of an engine
 * command starts none. */
export function turnNumbers(blocks: readonly Block[]): Map<string, number> {
  const out = new Map<string, number>();
  let n = 0;
  for (const b of blocks) if (b.kind === "user" && !b.command && startsTurn(b.text)) out.set(b.id, ++n);
  return out;
}

// ---------------------------------------------------------------- the wire
// The chat commands (`/note`, `/card`, `/team`, `/knowledge forget|made|show`), in turn with the Team place's
// (`commandInTurn`): replies are matched by command name.
export function chatCommand(name: string, args = ""): Promise<CommandReplyEvent> {
  const c = controller;
  if (!c) return Promise.reject(new Error("Not connected."));
  return commandInTurn(c, name, args).then((reply) => {
    if (reply.is_error) throw new Error(reply.text);
    return reply;
  });
}

/** `/team share …`'s arguments; the box goes last, to the end of the line (`--text`). */
export function shareArgs(what: { note: string } | { turn: number }, opts: { noTitle: boolean; text: string | null; yes?: string }): string {
  const head = "note" in what ? `share note ${what.note}` : `share turn ${what.turn}`;
  return `${head}${opts.noTitle ? " --no-title" : ""}${opts.yes ? ` --yes ${opts.yes}` : ""}${opts.text !== null ? ` --text ${opts.text}` : ""}`;
}

export const NOTE_MAX = 600;
export const CARD_TITLE_MAX = 100;
