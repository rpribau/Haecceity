// Going back in a chat (docs/design/REWIND.md §7, §9; the approved mock ui-mock-3/rewind.html): every word a person reads
// about it on the page, and what the engine's fixed sentences mean here. Pure: `slot.ts` folds events with it, and what
// asks the engine is views/rewind.ts. The engine's words count turns and name commands; the page counts messages and
// has buttons. A name in a plan or a refusal is hostile text: drawn as text, through `visible`.
import type { LeftWhy, RewindPlan, WentBack } from "../gen";
import { visible } from "../text/visible";

/** The engine's commands that go back; the page runs them itself where the host has them. */
export const GOES_BACK: readonly string[] = ["rewind", "undo", "redo", "retry"];

export const grouped = (n: number) => n.toLocaleString("en-US");
/** `1 file`, `1,200 files`. */
export const many = (n: number, one: string) => `${grouped(n)} ${one}${n === 1 ? "" : "s"}`;
/** `this message and the 2 after it leave`. */
const theseLeave = (n: number) =>
  n === 1 ? "this message and its answer leave" : n === 2 ? "this message and the one after it leave" : `this message and the ${grouped(n - 1)} after it leave`;
const messages = (n: number) => (n === 1 ? "1 message and its answer" : `${grouped(n)} messages and their answers`);

const FIRST = "From then on, only Haecceity 0.3.2 or newer can open this chat.";

export const SAY = {
  // on a message
  edit: "Edit",
  editTip: "Change this message and send it again. Nothing happens until you send.",
  back: "Go back",
  backTip: "Go back to before this message. It shows what will change first.",
  again: "Try again",
  againTip: "Ask again. The new answer takes the place of this one.",
  branch: "Branch from here",
  branchTip: "A new chat that starts as a copy up to here. This chat and your files stay as they are.",
  // the sheet
  head: (prompt: string) => `Go back to before “${prompt}”`,
  leaves: (n: number) => `This${theseLeave(n).slice(4)} the chat${n > 1 ? ", with their answers" : ""}.`,
  choice: "What goes back",
  all: "The chat and the files",
  chat: "The chat only",
  files: "The files only",
  filesStay: "Your files stay as they are now, with what these messages did to them. The agent is told, so it checks before it relies on them.",
  chatStays: "The chat keeps every message. The agent is told that the files are older than the chat.",
  put: (n: number) => `Put back (${grouped(n)})`,
  nothing: "No file has to be put back: these messages changed none.",
  not: (n: number) => `Not put back (${grouped(n)})`,
  made: "deleted: the agent made it",
  changed: "You or a command changed these after the agent did, so they stay as they are:",
  these: "Put these back too",
  theseWhy: "What was changed in them since is lost once you send the next message.",
  theseNow: "What was changed in them since is lost.",
  left: "Haecceity cannot put these back:",
  never: "Going back does not undo",
  commands: "Commands",
  commandsRan: (n: number) => `${grouped(n)} ran. What they did stays.`,
  showCommands: (n: number) => `Show the ${grouped(n)} commands`,
  running: "One of these commands may still be running and may go on changing files.",
  unwatched: "Haecceity was not watching what they changed.",
  seen: "Files that changed while they ran",
  seenCut: "The list stops here: a command changed more files than Haecceity notes.",
  seenWhy:
    "They stay as they are: Haecceity keeps no copy of what a command changes. There may be more. It does not see a file a command deleted, a file your ignore rules leave out, or anything outside the project.",
  seenNone:
    "Haecceity saw no other file change while they ran. It does not see a file a command deleted, a file your ignore rules leave out, or anything outside the project.",
  commits: "Commits",
  commitsWhy: "They stay in git, so git will show the files put back as changed.",
  outside: "Other services",
  children: "Subagents",
  childrenRan: (n: number) => `${many(n, "subagent")} ran commands of ${n === 1 ? "its" : "their"} own.`,
  record: "Your team",
  waiting: "This chat’s work record is not published yet. It will be made from the chat as it is after going back.",
  published:
    "This chat’s work record is published and still tells of these messages. Publish it again (/team publish) to replace it, or take it back (/team withdraw).",
  fixed: "Going back changes this chat and the files the agent edited. It does not undo a command, a commit, or anything sent outside this computer.",
  redoUntil: "Redo brings all of it back until you send your next message. Then it is gone.",
  redoNever: "You are about to send, so there is no Redo after this. To keep these messages, cancel and use Branch from here on the last answer.",
  first: FIRST,
  firstRedo: "Redo does not change that.",
  goFiles: "Put the files back",
  goSend: "Go back and send",
  cancel: "Cancel",
  showAll: (n: number) => `Show all ${grouped(n)}`,
  more: (n: number) => `and ${grouped(n)} more, not listed`,
  newChat: "This chat got a new message while the sheet was open. Below is how it is now.",
  newFiles: "Your files changed while the sheet was open. Below is how it is now.",
  twenty: "You went back 20 times without sending a message, and that is as far as Redo can remember. Send a message or press Redo first.",
  // which message
  list: "Go back to before which message?",
  toList: "All messages",
  noSuch: "This chat has no such message.",
  // editing
  bandHead: "Editing an earlier message.",
  see: "See what changes",
  cut: "Leaves the chat when you send",
  goSendTip: "Go back and send (Enter)",
  notSent: "Not sent. This chat got a new message from another window. Look at what changes now, then send again.",
  editGone: "The message you were editing is no longer in this chat. Your words are still here.",
  // afterwards
  redo: "Redo",
  what: "What was not put back",
  useText: "Put its message in the editor",
  replaced: (files: number) => `Asked again. The first answer was replaced${files ? `; ${many(files, "file")} put back` : ""}.`,
  // try again
  askAgain: "Ask again, and maybe run these again?",
  askAgainWhy: "The agent may do it a second time:",
  askAgainGone: "The answer you have now is replaced at once, and there is no Redo. To keep it, cancel and use Branch from here.",
  noCommand: (name: string) => `This answer came from /${name}, and that command is no longer here. Go back to before it and ask in your own words.`,
  // refused, held, told
  runs: "Haecceity is still working. Press Stop first, then go back.",
  waits: "Your next message is waiting to start. Let it run, or withdraw it, then go back.",
  oldList: "The chat changed since this list was made. Look again.",
  noRedo: "Nothing to bring back.",
  redoOver: "Nothing to bring back: you sent a message after going back.",
  halfHead: "Going back did not finish",
  half: (done: number, files: number) =>
    `Haecceity stopped in the middle of it. ${files ? `${grouped(done)} of ${many(files, "file")} ${files === 1 ? "was" : "were"} put back, and the` : "The"} chat still has every message. Choose before you send: a new message would throw away the only copy of what those files held.`,
  halfGo: "Finish going back",
  halfRedo: "Undo what was started",
  halfHold: "Choose above first: finish going back, or undo what was started.",
  otherHead: "This window shows an older copy of the chat",
  other: "You went back in this chat from another window. What this window did since then is not saved.",
  otherGo: "Open the chat as it is now",
  otherHold: "This is an older copy of the chat. Open it as it is now, then send.",
  finished: "Going back had not finished when Haecceity last stopped. It is finished now.",
  full: "There is no room to keep more earlier versions of files for this chat (256 MB). Going back still works, but it will not put back what the agent changes from now on.",
  copyFailed: (why: string) => `No earlier version of a file was kept (${why}). Going back will not put it back.`,
  // a branch
  branched: (title: string) => `Copied from “${title}”, up to here. Your files are as they are now, not as they were then.`,
  openThat: "Open that chat",
} as const;

/** Why a file is not put back (§9.3). */
export const WHY: Record<LeftWhy, string> = {
  env: "a .env file holds secrets, so no copy of it is kept",
  protected: "one of Haecceity’s own files",
  runs_later: "it decides what runs later (a git hook, a config): put it back yourself",
  bound: "a hook or server you approved runs it: put it back yourself",
  outside: "outside this project",
  rule: "your own rules hold the agent back from this file",
  git: "inside .git, which Haecceity never changes",
  linked: "it has a second name elsewhere, or is no ordinary file, so writing it could change something else",
  large: "over 4 MB: too large to keep a copy",
  full: "there was no room left to keep a copy",
  error: "its copy could not be saved",
  aged: "its copy was deleted after 30 days",
  gone: "its copy is missing or damaged",
  before: "changed before Haecceity kept copies (0.3.2)",
  changed: "changed since by you or a command",
};

/** How many files a plan puts back, leaves as changed since, and cannot put back, those past its lists too. */
export const totals = (p: RewindPlan) => ({ back: p.back.length + p.more[0], changed: p.changed.length + p.more[1], left: p.left.length + p.more[2] });

/** Nothing is lost by it but the messages themselves: Edit's Send goes straight through (§7). */
export const clean = (p: RewindPlan): boolean =>
  !(p.changed.length || p.left.length || p.commands_count || p.by_commands.count || p.outside.length || p.children || p.commits.length || p.running);

/** The line over the editor (§7). */
export function bandWords(p: RewindPlan, first: boolean): string {
  const { back, changed, left } = totals(p);
  const stay = changed + left;
  const stays = stay ? ` (${grouped(stay)} ${stay === 1 ? "stays as it is" : "stay as they are"})` : "";
  const files = back ? `, and ${many(back, "file")} ${back === 1 ? "goes" : "go"} back${stays}` : "";
  return `When you send, ${theseLeave(p.turns)} the chat${files}. There is no Redo after that.${first ? ` ${FIRST}` : ""}`;
}

/** The line after a going-back, or after Redo. */
export function wentWords(w: WentBack): string {
  const files = many(w.back, "file");
  const as = w.back === 1 ? "is as it was" : "are as they were";
  if (w.redone) return w.turns ? `Brought back ${messages(w.turns)}${w.back ? ` and ${files}` : ""}.` : `${files} ${as} a moment ago.`;
  if (w.what === "files") return `${w.back ? `${files} ${as} before that message.` : "No file had to be put back."} The chat keeps every message.`;
  const stay = (w.left?.length ?? 0) + (w.more ?? 0);
  const said = w.what === "chat" ? "Your files stay as they are now." : w.back || stay ? `${files} put back${stay ? `, ${grouped(stay)} not` : ""}.` : "No file had to be put back.";
  return `${messages(w.turns)} ${w.turns === 1 ? "is" : "are"} out of the chat. ${said}`;
}

/** The chat takes no message until the person chooses (§5.5, D22). */
export type Hold = { kind: "half"; turn: number; done: number; files: number } | { kind: "other" };

// ── The engine's sentences (crates/hae-core/src/commands/rewind.rs, checkpoints.rs) ──
const HELD = /Going back stopped half-way last time\. Choose \/redo or \/rewind (\d+) before you send a message\.(?:\n(\d+) of (\d+) files? (?:was|were) put back\.)?/;
const ELSEWHERE = "This chat was taken back in another window.";
const FULL = "This chat's checkpoints are full (256 MiB).";
const FINISHED = /^Going back to before turn \d+ had not finished last time\. It is finished now\.$/;
const LATER = /^(Asking again had not started last time|Bringing back turn \d+ had not finished last time)/;
const COPY = /^A file's earlier content could not be kept \((.*)\)\. Going back will not put it back\.$/s;
const NO_COMMAND = /^\/retry: the command \/(.*) that started this turn is no longer there\./;
export const OLD_LIST = "The chat changed since this list was made. Look again.";
export const OLD_PLAN = "The files changed since they were shown. Look again.";
const WORDS: Record<string, string> = {
  "A turn is running. Stop it first (Esc), then go back.": SAY.runs,
  "A message is waiting to start. Let it run or stop it, then go back.": SAY.waits,
  "You went back 20 times without sending a message. Send one, or /redo.": SAY.twenty,
  "Nothing to bring back: you sent a message after going back.": SAY.redoOver,
};

/** What the chat waits for, when the engine's refusal says so. */
export function holdOf(refused: string): Hold | null {
  if (refused.startsWith(ELSEWHERE)) return { kind: "other" };
  const m = HELD.exec(refused);
  return m && { kind: "half", turn: Number(m[1]), done: Number(m[2] ?? 0), files: Number(m[3] ?? 0) };
}

/** What an `Error` line of the engine about going back means: none is an error of a turn. Only at the line's start: the
 * rest of an error may be a server's or a provider's text. */
export function saidOf(message: string): { hold: Hold } | { notice: string } | null {
  const hold = /^(Going back stopped|This chat was taken back)/.test(message) ? holdOf(message) : null;
  if (hold) return { hold };
  if (FINISHED.test(message)) return { notice: SAY.finished };
  if (LATER.test(message)) return { notice: message };
  if (message.startsWith(FULL)) return { notice: SAY.full };
  const copy = COPY.exec(message);
  return copy && { notice: SAY.copyFailed(copy[1]!) };
}

/** A refusal in the page's words; one the page has no words for is the engine's. */
export function refusalWords(refused: string): string {
  const hold = holdOf(refused);
  if (hold) return hold.kind === "half" ? SAY.halfHold : SAY.otherHold;
  const command = NO_COMMAND.exec(refused);
  return command ? SAY.noCommand(visible(command[1]!)) : (WORDS[refused] ?? visible(refused));
}

/** The reply says that this was the chat's first going-back: older versions cannot open it now. */
export const saysFirst = (text: string): boolean => text.includes("After this, Haecceity 0.3.1 and older cannot open this chat.");
