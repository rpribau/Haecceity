// The ask in place (UI-DESIGN-2 §6.3, §4.6): a permission, plan or question ask drawn in the work log at the call
// that waits (W2 renders `AskSlot` there), raised, with an amber edge. The first open ask is the full ask with
// "1 of N waiting"; the others are one line each under it. The trust rules of the 0.2 cards are kept exactly:
// never a modal, never focused by itself (Tab from the composer reaches it: Composer.tsx), no global key answers it,
// and nothing but a person's trusted click or key on one of its controls answers it (gesture.ts `trustedOk`).
// Every model or project string goes through `visible`; a plan the step list cannot hold whole is drawn as its text.
import { useEffect, useRef, useState, type ReactNode } from "react";
import type { PermissionMode, PermissionReply, PermissionRequest } from "../gen";
import { Diff } from "../render/Diff";
import { Icon } from "../icons/Icon";
import { app, cardWords, MODE_WORDS, toast } from "../state/app";
import { askKind, askRuns, markMine, metaText, pages, questionOptions, refusalText } from "../state/dialogs";
import { fillEditor } from "../state/attach";
import { commandPlace, folderWords, home, HOME_WORDS, notKept } from "../state/home";
import { places } from "../state/places";
import { SERVER_PROMPT, type CardProposed } from "../state/slot";
import { slot, useStore } from "../state/store";
import { controller } from "../start";
import { visible, visibleLines } from "../text/visible";
import type { AskSlotProps } from "../views/places";
import { MODE_NAMES, modesHere } from "../views/Composer";
import { trustedOk } from "./gesture";
import { More, useBox, useWhole } from "./whole";

/** Why the answers are disabled while the connection is down (Design §6.7). */
export const OFFLINE_WORDS = "Answers wait until the connection is back";

/** `done`: once the engine took it. */
type Send = (choice: { reply: PermissionReply } | { mode: PermissionMode }, done?: () => void) => void;

/** Sends the person's choice for `request` once; a refusal stays on the ask in words. */
function useAnswer(request: PermissionRequest): { send: Send; busy: boolean; error: string | null } {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const send: Send = (choice, done) => {
    if (busy || !controller) return;
    setBusy(true);
    setError(null);
    markMine(request.id);
    const op =
      "reply" in choice
        ? ({ type: "permission_reply", request_id: request.id, reply: choice.reply } as const)
        : ({ type: "set_mode", mode: choice.mode, approve: request.id } as const);
    controller.send(op).then(
      () => {
        setBusy(false);
        done?.();
      },
      (e) => {
        setBusy(false);
        const text = refusalText(e);
        if (text === "Answered in another window.") toast(text);
        else setError(text);
      },
    );
  };
  return { send, busy, error };
}

/** A button that acts only on a person's trusted click or key (never `element.click()` from a script). Offline it
 * waits, with the reason in its title. */
function Act({ className, onAct, disabled, offline, children, ...rest }: { className: string; onAct: () => void; disabled?: boolean; offline: boolean; children: ReactNode } & Omit<React.ButtonHTMLAttributes<HTMLButtonElement>, "onClick">) {
  return (
    <button
      type="button"
      className={className}
      disabled={disabled || offline}
      title={offline ? OFFLINE_WORDS : rest.title}
      onClick={(e) => trustedOk(e.nativeEvent) && onAct()}
      {...rest}
    >
      {children}
    </button>
  );
}

/** The agent's own reason: the last sentence it wrote before the call, as plain text (shown through `visible`). */
export function lastSentence(before: string): string {
  const paragraph = before.trim().split(/\n\s*\n/).pop() ?? "";
  const flat = paragraph.replace(/\*\*|`/g, "").replace(/\s+/g, " ").trim();
  const sentence = flat.split(/(?<=[.!?:])\s+(?=\S)/).pop() ?? "";
  return sentence.length > 280 ? `${sentence.slice(0, 279)}…` : sentence;
}

export interface PlanStep {
  text: string;
  /** Backticked paths named in the lines under the step (the step's own text shows its inline ones). */
  files: string[];
}

const STEP = /^( {0,1})(?:\d+[.)]|[-*])\s+(.+)$/;
const isPath = (p: string) => /[/.]/.test(p) && !/^\.+$/.test(p);
const paths = (line: string) => [...line.matchAll(/`([^`\s]+)`/g)].map((m) => m[1]!).filter(isPath);

/** The plan's top-level list items as steps, each with the files it names; [] for a plan written as prose. */
export function planSteps(plan: string): PlanStep[] {
  const steps: PlanStep[] = [];
  for (const line of plan.split("\n")) {
    const item = STEP.exec(line);
    if (item) steps.push({ text: item[2]!.trim(), files: [] });
    else if (steps.length && /^\s+\S/.test(line)) steps[steps.length - 1]!.files.push(...paths(line));
  }
  for (const s of steps) s.files = [...new Set(s.files)];
  return steps;
}

/** True when the steps view draws every word of the plan (T44-002): each non-blank line is a top-level item, or an
 * indented line naming only paths (drawn as its step's files). Otherwise the card draws the whole plan. */
export function planIsSteps(plan: string): boolean {
  let inStep = false;
  return plan.split("\n").every((line) => {
    if (!line.trim()) return true;
    if (STEP.test(line)) return (inStep = true);
    const rest = line.replace(/`([^`\s]+)`/g, (m, p: string) => (isPath(p) ? "" : m)).replace(/^\s*(?:\d+[.)]|[-*])?/, "");
    return inStep && /^\s/.test(line) && /^[\s,;]*$/.test(rest);
  });
}

/** Text with its `code` spans in mono; every part through `visible`. */
function Inline({ text }: { text: string }) {
  return (
    <>
      {text.split(/`([^`]+)`/).map((part, i) => (i % 2 ? <code key={i}>{visible(part)}</code> : <span key={i}>{visible(part.replace(/\*\*/g, ""))}</span>))}
    </>
  );
}

const LABEL = { permission: "Haecceity waits for you", plan: "Plan waiting for approval", question: "Question from Haecceity" } as const;

/** The raised ask itself. `tabIndex=-1`: it never takes the focus, but Tab from the composer and F6 can move a
 * person there. */
function Frame({ request, onKeyDown, children }: { request: PermissionRequest; onKeyDown?: React.KeyboardEventHandler; children: ReactNode }) {
  const kind = askKind(request);
  return (
    <section className={`ask ask-${kind}`} aria-label={LABEL[kind]} tabIndex={-1} data-ask={request.id} onKeyDown={onKeyDown}>
      <Announce request={request} />
      {children}
    </section>
  );
}

function Head({ id, title, note }: { id: string; title: ReactNode; note: string }) {
  return (
    <div className="ask-head">
      <h2 className="ask-q" id={id}>
        {title}
      </h2>
      <span className="ask-n">{note}</span>
    </div>
  );
}

/** The one-line field under the actions ("Don't run…", "Keep planning…"); Enter or its button sends it, Esc closes. */
function Reason({ label, placeholder, name, busy, offline, send, close }: { label: string; placeholder: string; name: string; busy: boolean; offline: boolean; send: (text: string) => void; close: () => void }) {
  const [text, setText] = useState("");
  const field = useRef<HTMLInputElement>(null);
  const opener = useRef<Element | null>(null);
  // Opened by a person's click on "Don't run…" or "Keep planning…": the field is where they type next; Esc goes back.
  useEffect(() => {
    opener.current = document.activeElement;
    field.current?.focus();
  }, []);
  return (
    <form
      className="ask-reason"
      onSubmit={(e) => {
        e.preventDefault();
        if ((e.nativeEvent as SubmitEvent).isTrusted && !offline) send(text.trim());
      }}
    >
      <input
        ref={field}
        className="ask-field"
        aria-label={name}
        placeholder={placeholder}
        value={text}
        maxLength={2000}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.stopPropagation();
            close();
            (opener.current as HTMLElement | null)?.focus?.();
          }
        }}
      />
      <button type="submit" className="btn ask-btn secondary" disabled={busy || offline} title={offline ? OFFLINE_WORDS : undefined}>
        {label}
      </button>
    </form>
  );
}

const TITLE: Record<string, string> = {
  bash: "Run this command?",
  edit: "Edit this file?",
  write: "Write this file?",
  apply_patch: "Apply this patch?",
  webfetch: "Fetch this page?",
  web_fetch: "Fetch this page?",
  websearch: "Search the web?",
  web_search: "Search the web?",
  project_code: "Run project code?",
  mcp_project_server: "Start this project MCP server?",
  external_directory: "Work outside the project?",
  snippet: "Save this as a prompt snippet?",
};

/** The consequence of the primary action, in the person's words (Design §10). */
const ONCE: Record<string, [string, string]> = {
  bash: ["Run once", "Don't run"],
  project_code: ["Run once", "Don't run"],
  mcp_project_server: ["Start once", "Don't start"],
  edit: ["Edit once", "Don't edit"],
  write: ["Write once", "Don't write"],
  apply_patch: ["Apply once", "Don't apply"],
  webfetch: ["Fetch once", "Don't fetch"],
  web_fetch: ["Fetch once", "Don't fetch"],
  websearch: ["Search once", "Don't search"],
  web_search: ["Search once", "Don't search"],
};

const waitingNote = (index: number, total: number) => `${index + 1} of ${total} waiting`;

const QUOTE_LIKE =
  /[\p{Pi}\p{Pf}"\u00a8\u02ba\u02dd\u02ee\u02f5\u02f6\u030b\u030e\u05f2-\u05f4\u1cd3\u201a\u201e\u2032-\u2037\u2057\u275b-\u2760\u2e42\u3003\u301d-\u301f\uff02\uff07\u{1f676}-\u{1f678}]/gu;

/** The TUI's `single_quote_like`: the apostrophe, grave and acute accents, modifier letters prime, apostrophe and acute, saltillo. */
const SINGLE_QUOTE_RUN = /['`\u00b4\u02b9\u02bc\u02ca\ua78c]{2,}/gu;

/** A subagent's label as the ask shows it: model text, quoted, one line, cut at 60 (SUBAGENTS.md §7.2). */
export function childLabel(label: string): string {
  // T82-007, T87-010: a label cannot close its own quotes, with `"` or anything drawn as one (the TUI's
  // `quote_like`: quotation marks, primes, ditto marks, gershayim, the double yod (T89-009), the Vedic nihshvasa, the double acute, ornament and CJK quotes).
  // T90-007: two or more look-alikes of `'` in a row read as `"`: each run becomes one `'`.
  const v = visible(label).replace(QUOTE_LIKE, "'").replace(SINGLE_QUOTE_RUN, "'");
  return `“${v.length > 60 ? `${v.slice(0, 59)}…` : v}”`;
}

/** The ask names the child that asks (SUBAGENTS.md §7.2, S9): from the typed field the harness sets, never from tool
 * metadata. The agent's name is in the chip, the label beside it in quotes. */
function FromChild({ request }: { request: PermissionRequest }) {
  if (!request.child) return null;
  return (
    <p className="ask-from">
      <span className="chip">
        <Icon name="git-fork" />
        From subagent {visible(request.child.agent)}
      </span>
      <span className="ask-from-label">{childLabel(request.child.label)}</span>
    </p>
  );
}

/** T70-003: what the child is told, not only the label the model wrote for it (the TUI's `brief` quote). The engine
 * sends the first 200 characters and the count of the rest; the cut here holds whatever a request carries. */
const BRIEF_CHARS = 200;

function Brief({ request }: { request: PermissionRequest }) {
  const brief = request.permission === "task" ? metaText(request, "brief") : null;
  if (brief === null) return null;
  const chars = [...brief];
  const sent = (request.metadata as { brief_more?: unknown }).brief_more;
  const more = (typeof sent === "number" && Number.isSafeInteger(sent) && sent > 0 ? sent : 0) + Math.max(0, chars.length - BRIEF_CHARS);
  return (
    <>
      <p className="ask-meta">brief</p>
      <blockquote className="ask-ctx ask-quote ask-brief">{visible(chars.slice(0, BRIEF_CHARS).join(""))}</blockquote>
      {more > 0 && <p className="ask-meta ask-cut">cut here: {more} more characters not shown</p>}
    </>
  );
}

function PermissionAsk({ request, total, reason, offline }: { request: PermissionRequest; total: number; reason: string; offline: boolean }) {
  const { send, busy, error } = useAnswer(request);
  const mode = useStore(slot, (s) => s.mode);
  const [denying, setDenying] = useState(false);
  const diff = metaText(request, "diff");
  const permission = visible(request.permission);
  useStore(places, (s) => s.noFolder);
  useStore(home, (s) => s.path);
  const asked = folderWords(request);
  const patterns = asked?.folder ? [visible(asked.folder)] : request.patterns.map((p) => visible(p));
  // T44-001: everything that runs is on the card, whole. A bash command its patterns do not cover (a heredoc, code
  // fed to an interpreter) replaces them in the box; any other ask draws the command or arguments under its own.
  const runs = askRuns(request);
  const bashRuns = request.permission === "bash" && runs !== null;
  const shown = bashRuns ? [visibleLines(runs)] : patterns;
  const [once, deny] = ONCE[request.permission] ?? ["Allow once", "Don't allow"];
  const cwd = metaText(request, "cwd");
  // T54-016: a command that runs a file this session wrote with no ask says so, in the engine's words.
  const written = metaText(request, "written");
  // T54-022: an ask says why it is asked, in the engine's words.
  const because = metaText(request, "because");
  // WE12 (WEB-ENGINE.md §1.5): the hosts a web search plan contacts, as the TUI's `contacts:` line.
  const listed = request.metadata && typeof request.metadata === "object" && !Array.isArray(request.metadata) ? request.metadata.hosts : null;
  const hosts = request.permission === "web_search" && Array.isArray(listed) ? listed.filter((h): h is string => typeof h === "string") : [];
  const place = commandPlace(request);
  const facts = [
    asked?.file && `For ${visible(asked.file)}`,
    cwd && `In ${visible(cwd)}`,
    hosts.length > 0 && `contacts: ${hosts.map(visible).join(", ")}`,
    ...(["url", "server", "source"] as const).map((k) => metaText(request, k)).filter((v): v is string => !!v).map(visible),
    mode && `${MODE_NAMES[mode]} mode: ${MODE_WORDS[mode].line}`,
  ].filter(Boolean);
  const id = `ask-${request.id}`;
  // T44-012: Allow stays closed until every line of what runs (each box) was on screen.
  const cmdText = shown.join("\n");
  const extra = runs !== null && !bashRuns;
  const whole = useWhole([shown.length > 0 && "cmd", extra && "runs", diff && "diff"].filter((k): k is string => !!k));
  const cmdBox = useBox("cmd", whole.mark, "What runs", cmdText);
  const runsBox = useBox("runs", whole.mark, "What runs", extra ? runs : "");
  const diffBox = useBox("diff", whole.mark, "The change", diff ?? "");
  const then = once.toLowerCase();
  const more = (key: string, box: ReturnType<typeof useBox>) =>
    box.over && !whole.seen(key) ? <More id={`${id}-more-${key}`} lines={box.lines} wide={box.wide} then={then} /> : null;
  const held = whole.whole ? {} : { "aria-describedby": [cmdBox, runsBox, diffBox].some((b) => b.over) ? `${id}-held` : undefined };
  return (
    <Frame request={request}>
      <FromChild request={request} />
      <Head id={id} title={asked?.title ?? TITLE[request.permission] ?? `Allow ${permission}?`} note={waitingNote(0, total)} />
      {/* T45-023: the agent's words are quoted (a ruled blockquote), so they cannot pass for the card's own lines. */}
      {reason && <blockquote className="ask-ctx ask-quote">{visible(reason)}</blockquote>}
      {shown.length > 0 && (
        <pre className="ask-cmd" {...cmdBox.props}>
          {request.permission === "bash" && (
            <span className="prompt" aria-hidden="true">
              ${" "}
            </span>
          )}
          <span>{cmdText}</span>
          {cmdBox.endMark}
        </pre>
      )}
      {more("cmd", cmdBox)}
      <Brief request={request} />
      {extra && (
        <pre className="ask-cmd ask-runs" {...runsBox.props}>
          <span>{visibleLines(runs)}</span>
          {runsBox.endMark}
        </pre>
      )}
      {more("runs", runsBox)}
      {diff && <Diff diff={diff} path={patterns[0]} full box={diffBox} />}
      {more("diff", diffBox)}
      {notKept(request) && <p className="ask-meta">{HOME_WORDS.edit}</p>}
      {place && <p className="ask-meta">{visible(place)}</p>}
      {asked?.once && <p className="ask-meta">{asked.once}</p>}
      {because && <p className="ask-meta ask-because">{visibleLines(because)}</p>}
      {written && <p className="ask-meta ask-written">{visibleLines(written)}</p>}
      {facts.length > 0 && <p className="ask-meta">{facts.join(" · ")}</p>}
      {error && (
        <p className="ask-error" role="alert">
          {error}
        </p>
      )}
      <div className="ask-actions">
        <Act className="btn ask-btn quiet" disabled={busy} offline={offline} aria-expanded={denying} onAct={() => setDenying(true)}>
          {deny}…
        </Act>
        <span className="grow" />
        {!whole.whole && held["aria-describedby"] && (
          <span className="visually-hidden" id={`${id}-held`}>
            {once} opens once you have scrolled to the end of what runs.
          </span>
        )}
        {/* T146-003: where no copy is kept, every edit is asked, so no answer stands for the next. */}
        {request.always.length > 0 && !notKept(request) && (
          <Act className="btn ask-btn secondary" disabled={busy || !whole.whole} offline={offline} {...held} onAct={() => send({ reply: { type: "always" } })}>
            Allow <code>{asked?.folder ? visible(asked.folder) : request.always.map((a) => visible(a)).join(", ")}</code> {request.child ? "for this subagent" : "for this chat"}
          </Act>
        )}
        <Act className="btn ask-btn primary" disabled={busy || !whole.whole} offline={offline} aria-busy={busy} {...held} onAct={() => send({ reply: { type: "once" } })}>
          {once}
        </Act>
      </div>
      {denying && (
        <Reason
          label={deny}
          name={`Why not? What should it do instead (optional; the ${request.child ? "subagent" : "model"} reads it)`}
          placeholder={`What should it do instead? (optional; the ${request.child ? "subagent" : "model"} reads this)`}
          busy={busy}
          offline={offline}
          close={() => setDenying(false)}
          send={(text) => send({ reply: { type: "reject", feedback: text || null } })}
        />
      )}
    </Frame>
  );
}

/** AT7w (ATTACH-STEER-IMAGES.md §8.3, R7): the snippet the agent proposes, whole and as text, beside the one it would
 * replace. Two answers: it is never "always", and no reason is asked for. Save opens once every line was on screen. */
function SnippetAsk({ request, text, total, offline }: { request: PermissionRequest; text: string; total: number; offline: boolean }) {
  const { send, busy, error } = useAnswer(request);
  const name = visible(metaText(request, "name") ?? request.patterns[0] ?? "");
  const old = metaText(request, "old_text");
  const oldDescription = metaText(request, "old_description");
  const because = metaText(request, "because");
  const id = `ask-${request.id}`;
  const whole = useWhole(old === null ? ["new"] : ["old", "new"]);
  const oldBox = useBox("old", whole.mark, "The text it has now", old ?? "");
  const newBox = useBox("new", whole.mark, "The snippet’s text", text);
  const [yes, then] = old === null ? ["Save snippet", "save it"] : ["Replace it", "replace it"];
  const box = (key: string, b: ReturnType<typeof useBox>, value: string) => (
    <>
      <pre className="ask-cmd att-prose" {...b.props}>
        <span>{visibleLines(value)}</span>
        {b.endMark}
      </pre>
      {b.over && !whole.seen(key) && <More id={`${id}-more-${key}`} lines={b.lines} wide={b.wide} then={then} />}
    </>
  );
  const held = [["old", oldBox], ["new", newBox]] as const;
  return (
    <Frame request={request}>
      <Head id={id} title={old === null ? TITLE.snippet : `Replace the snippet /${name}?`} note={waitingNote(0, total)} />
      <p className="att-snip-name">/{name}</p>
      <p>{visible(metaText(request, "description") ?? "")}</p>
      {old !== null && (
        <>
          <p className="ask-meta">Now{oldDescription !== null && `: ${visible(oldDescription)}`}</p>
          {box("old", oldBox, old)}
          <p className="ask-meta">New</p>
        </>
      )}
      {box("new", newBox, text)}
      {because && <p className="ask-meta ask-because">{visibleLines(because)}</p>}
      {error && (
        <p className="ask-error" role="alert">
          {error}
        </p>
      )}
      <div className="ask-actions">
        <Act
          className="btn ask-btn primary"
          disabled={busy || !whole.whole}
          offline={offline}
          aria-busy={busy}
          aria-describedby={held.filter(([k, b]) => b.over && !whole.seen(k)).map(([k]) => `${id}-more-${k}`).join(" ") || undefined}
          onAct={() => send({ reply: { type: "once" } })}
        >
          {yes}
        </Act>
        <Act className="btn ask-btn secondary" disabled={busy} offline={offline} onAct={() => send({ reply: { type: "reject", feedback: null } })}>
          Don't save
        </Act>
      </div>
    </Frame>
  );
}

const serverTitle = (request: PermissionRequest) => `The server "${visible(metaText(request, "server") ?? "")}" wants to send this as your message`;

/** 0.3.2 MP1 (V0.3.2-PART-B.md §5.2): a server's prompt, whole and exactly as the agent would get it. Two answers, asked
 * each time: never "always". Send opens once every line was on screen; Cancel gives the typed line back. */
function ServerPromptAsk({ request, text, total, offline }: { request: PermissionRequest; text: string; total: number; offline: boolean }) {
  const { send, busy, error } = useAnswer(request);
  const id = `ask-${request.id}`;
  const whole = useWhole(["text"]);
  const box = useBox("text", whole.mark, "The server’s text", text);
  const held = box.over && !whole.seen("text");
  const cancelled = () => fillEditor({ text: metaText(request, "typed") ?? "", ifEmpty: true });
  return (
    <Frame request={request}>
      <Head id={id} title={serverTitle(request)} note={waitingNote(0, total)} />
      <pre className="ask-cmd att-prose" {...box.props}>
        <span>{visibleLines(text)}</span>
        {box.endMark}
      </pre>
      {held && <More id={`${id}-more`} lines={box.lines} wide={box.wide} then="send it" />}
      {error && (
        <p className="ask-error" role="alert">
          {error}
        </p>
      )}
      <div className="ask-actions">
        <Act className="btn ask-btn primary" disabled={busy || !whole.whole} offline={offline} aria-busy={busy} aria-describedby={held ? `${id}-more` : undefined} onAct={() => send({ reply: { type: "once" } })}>
          Send
        </Act>
        <Act className="btn ask-btn secondary" disabled={busy} offline={offline} onAct={() => send({ reply: { type: "reject", feedback: null } }, cancelled)}>
          Cancel
        </Act>
      </div>
    </Frame>
  );
}

/** The plan's "Then:" choices, in the person's words; YOLO only when the server allows it. */
const THEN: Partial<Record<PermissionMode, string>> = { manual: "Ask each time", "accept-edits": "Accept edits", auto: "Auto", yolo: "YOLO" };

function PlanAsk({ request, total, offline }: { request: PermissionRequest; total: number; offline: boolean }) {
  const { send, busy, error } = useAnswer(request);
  const yolo = useStore(app, (s) => s.yoloAllowed);
  const noFolder = useStore(places, (s) => s.noFolder);
  const [picked, setThen] = useState<PermissionMode>("accept-edits");
  const [feedback, setFeedback] = useState(false);
  const plan = metaText(request, "plan") ?? "";
  const steps = planSteps(plan);
  const modes = modesHere(yolo, noFolder).filter((m) => THEN[m]);
  const then = modes.includes(picked) ? picked : "manual";
  const id = `ask-${request.id}`;
  // T44-011: the step list only when it holds every word; otherwise the plan's own text, so nothing the model will
  // read is hidden (markdown renders comments, HTML and unused link definitions as nothing). T44-012: its box is read
  // to the end before Approve opens.
  const asSteps = steps.length > 0 && planIsSteps(plan);
  const whole = useWhole(!asSteps && plan ? ["plan"] : []);
  const planBox = useBox("plan", whole.mark, "The plan", asSteps ? "" : plan);
  const move = (e: React.KeyboardEvent, at: number) => {
    const step = e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : e.key === "ArrowLeft" || e.key === "ArrowUp" ? -1 : 0;
    if (!step) return;
    e.preventDefault();
    const next = modes[(at + step + modes.length) % modes.length]!;
    setThen(next);
    (e.currentTarget.parentElement?.querySelector(`[data-mode="${next}"]`) as HTMLElement | null)?.focus();
  };
  return (
    <Frame request={request}>
      <Head
        id={id}
        title={steps.length ? `Plan ready: ${steps.length} ${steps.length === 1 ? "step" : "steps"}` : "Plan ready"}
        note={total > 1 ? waitingNote(0, total) : "nothing has changed yet"}
      />
      {asSteps ? (
        <ol className="ask-plan">
          {steps.map((s, i) => (
            <li key={i}>
              <Inline text={s.text} />
              {s.files.length > 0 && <span className="ask-files">{s.files.map(visible).join(", ")}</span>}
            </li>
          ))}
        </ol>
      ) : plan ? (
        <>
          <pre className="ask-plan-prose" {...planBox.props}>
            <span>{visibleLines(plan)}</span>
            {planBox.endMark}
          </pre>
          {planBox.over && !whole.seen("plan") && <More id={`${id}-more-plan`} lines={planBox.lines} wide={planBox.wide} then="approve it" />}
        </>
      ) : (
        <p className="ask-ctx">The plan is in the chat above.</p>
      )}
      {error && (
        <p className="ask-error" role="alert">
          {error}
        </p>
      )}
      {modes.length > 1 && (
        <div className="ask-actions">
          <span className="ask-seg-label" id={`${id}-then`}>
            Then
          </span>
          <div className="ask-seg" role="radiogroup" aria-labelledby={`${id}-then`}>
            {modes.map((m, i) => (
              <button
                key={m}
                type="button"
                role="radio"
                data-mode={m}
                aria-checked={m === then}
                tabIndex={m === then ? 0 : -1}
                title={MODE_WORDS[m].line}
                onClick={() => setThen(m)}
                onKeyDown={(e) => move(e, i)}
              >
                {THEN[m]}
              </button>
            ))}
          </div>
        </div>
      )}
      <div className="ask-actions">
        <Act className="btn ask-btn quiet" disabled={busy} offline={offline} aria-expanded={feedback} onAct={() => setFeedback(true)}>
          Keep planning…
        </Act>
        <span className="grow" />
        <Act
          className="btn ask-btn primary"
          disabled={busy || !whole.whole}
          offline={offline}
          aria-busy={busy}
          aria-describedby={whole.whole ? undefined : `${id}-more-plan`}
          onAct={() => send({ mode: then })}
        >
          Approve and start
        </Act>
      </div>
      {feedback && (
        <Reason
          label="Send"
          name="What should change in the plan"
          placeholder="What should change in the plan?"
          busy={busy}
          offline={offline}
          close={() => setFeedback(false)}
          send={(text) => send({ reply: { type: "reject", feedback: text || "keep planning" } })}
        />
      )}
    </Frame>
  );
}

/** The question: options as numbered rows, a field for an own answer, Skip. 1-9 answer only while the ask itself
 * (or one of its buttons) has the focus, never from a field in it, and only on a trusted, non-repeated key. */
function Question({ request, total, offline }: { request: PermissionRequest; total: number; offline: boolean }) {
  const { send, busy, error } = useAnswer(request);
  const [text, setText] = useState("");
  const question = visible(metaText(request, "question") ?? "Haecceity has a question.");
  const options = questionOptions(request);
  const answer = (value: string | null) => send({ reply: { type: "reject", feedback: value } });
  const id = `ask-${request.id}`;
  return (
    <Frame
      request={request}
      onKeyDown={(e) => {
        const n = /^[1-9]$/.test(e.key) ? Number(e.key) - 1 : -1;
        const typing = (e.target as HTMLElement).closest("input, textarea");
        if (n < 0 || n >= options.length || typing || e.repeat || e.altKey || e.ctrlKey || e.metaKey) return;
        e.preventDefault();
        if (!busy && !offline && trustedOk(e.nativeEvent)) answer(options[n]!);
      }}
    >
      <Head id={id} title={question} note={total > 1 ? waitingNote(0, total) : "the turn waits for your answer"} />
      {options.length > 0 && (
        <div className="ask-choices" role="group" aria-labelledby={id}>
          {options.map((o, i) => (
            <Act key={i} className="ask-choice" disabled={busy} offline={offline} onAct={() => answer(o)}>
              <kbd className="key" aria-hidden="true">
                {i + 1}
              </kbd>
              <span>{visible(o)}</span>
            </Act>
          ))}
        </div>
      )}
      <form
        className="ask-reason"
        onSubmit={(e) => {
          e.preventDefault();
          if ((e.nativeEvent as SubmitEvent).isTrusted && text.trim() && !offline) answer(text.trim());
        }}
      >
        <input className="ask-field" placeholder="Or answer in your own words" aria-label="Your own answer" value={text} maxLength={2000} onChange={(e) => setText(e.target.value)} />
        <button type="submit" className="btn ask-btn secondary" disabled={busy || offline || !text.trim()} title={offline ? OFFLINE_WORDS : undefined}>
          Send
        </button>
      </form>
      {error && (
        <p className="ask-error" role="alert">
          {error}
        </p>
      )}
      <div className="ask-actions">
        <Act className="btn ask-btn quiet" disabled={busy} offline={offline} onAct={() => answer(null)}>
          Skip, end the turn
        </Act>
      </div>
    </Frame>
  );
}

/** What waits, in a few words, for the queued line, the announcement and a waiting child's line. */
export function askSummary(request: PermissionRequest): string {
  const kind = askKind(request);
  if (kind === "question") return visible(metaText(request, "question") ?? "a question");
  if (kind === "plan") return "a plan to review";
  if (request.permission === SERVER_PROMPT) return serverTitle(request).replace(/^T/, "t");
  const asked = folderWords(request);
  const what = asked?.folder ?? request.patterns[0] ?? request.permission;
  return `${(asked?.title ?? TITLE[request.permission] ?? `allow ${request.permission}`).replace(/\?$/, "").replace(/^\w/, (c) => c.toLowerCase())}: ${visible(what).slice(0, 120)}`;
}

// Asks already announced in this page: a remount (the transcript's window moving) does not say it again.
const announced = new Set<string>();

/** "Haecceity waits for you: …", said once per ask in a polite live region (filled after mount so it is heard). */
function Announce({ request }: { request: PermissionRequest }) {
  const [said, setSaid] = useState("");
  useEffect(() => {
    if (announced.has(request.id)) return;
    announced.add(request.id);
    setSaid(`Haecceity waits for you: ${askSummary(request)}`);
  }, [request]);
  return (
    <p className="visually-hidden" role="status">
      {said}
    </p>
  );
}

/** The ask in place (Design §6.3), filled into places.ts. The first open ask is drawn whole; the others wait as a
 * line each. */
export function AskSlot({ request, index, total, before, offline }: AskSlotProps) {
  if (index > 0) {
    return (
      <p className="ask-queued">
        <span className="verb">Waits</span>
        <span className="obj">
          {request.child && `from subagent ${visible(request.child.agent)} ${childLabel(request.child.label)}: `}
          {askSummary(request)}
        </span>
        <span className="res">{waitingNote(index, total)}</span>
      </p>
    );
  }
  const kind = askKind(request);
  if (kind === "plan") return <PlanAsk key={request.id} request={request} total={total} offline={offline} />;
  if (kind === "question") return <Question key={request.id} request={request} total={total} offline={offline} />;
  if (request.permission === SERVER_PROMPT) return <ServerPromptAsk key={request.id} request={request} text={metaText(request, "text") ?? ""} total={total} offline={offline} />;
  const text = request.permission === "snippet" ? metaText(request, "text") : null;
  if (text !== null) return <SnippetAsk key={request.id} request={request} text={text} total={total} offline={offline} />;
  return <PermissionAsk key={request.id} request={request} total={total} reason={lastSentence(before)} offline={offline} />;
}

/** The 0.2 card host, kept as App renders it: it draws nothing now (the ask is in place, `AskSlot`); it still says
 * "Answered in another window." when an open ask goes without this window answering it. */
export function CardHost({ pending, busy }: { pending: PermissionRequest[]; busy: boolean }) {
  const mine = useStore(pages, (s) => s.mine);
  const before = useRef<PermissionRequest[]>(pending);
  useEffect(() => {
    const gone = before.current.filter((r) => !pending.some((p) => p.id === r.id) && !mine.includes(r.id));
    if (gone.length && busy) toast("Answered in another window.");
    before.current = pending;
  }, [pending, busy, mine]);
  return null;
}

/** TKL, the proposer's question at the work line (KNOWLEDGE-CORE-2 §6.3): Yes links this chat to the card, No card
 * says none, Later leaves it a "maybe". The ask's rules hold: never focused by itself, no global key; inside it (Tab
 * reaches it) Enter on the card itself is Yes, `n` is No card, Esc is Later, each only on a person's trusted key. */
export function CardQuestion({ ask, offline }: { ask: CardProposed; offline: boolean }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const words = cardWords(ask.card, ask.title);
  const name = visible(words.name);
  const command = visible(words.command);
  const answer = (card: string | null, confirmed: boolean) => {
    if (busy || offline || !controller) return;
    setBusy(true);
    setError(null);
    controller.send({ type: "card_link", request_id: ask.request_id, card, confirmed }).then(
      () => {
        slot.setState((s) => (s.card?.request_id === ask.request_id ? { ...s, card: null } : s));
        toast(card ? `Linked this chat to card ${name}.` : confirmed ? `No card for this chat. ${command} links it after all.` : `Later: ${command} links this chat at any time.`);
      },
      (e) => {
        setBusy(false);
        setError(refusalText(e));
      },
    );
  };
  const id = `card-${ask.request_id}`;
  return (
    <section
      className="ask ask-card"
      aria-labelledby={id}
      tabIndex={-1}
      data-card-ask={ask.request_id}
      onKeyDown={(e) => {
        if (e.repeat || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey || !trustedOk(e.nativeEvent)) return;
        const self = e.target === e.currentTarget;
        const pick: [string | null, boolean] | null =
          e.key === "Enter" && self ? [ask.card, true] : e.key === "n" ? [null, true] : e.key === "Escape" ? [null, false] : null;
        if (!pick) return;
        e.preventDefault();
        e.stopPropagation();
        answer(...pick);
      }}
    >
      <div className="ask-head">
        <h2 className="ask-q" id={id}>
          On card {words.number ? `${name} ` : ""}“{visible(ask.title.replace(/\s+/g, " "))}”?
        </h2>
        <span className="ask-n">{Math.round(ask.share * 100)}% of the vote</span>
      </div>
      {ask.reasons.length > 0 && <p className="ask-ctx">{ask.reasons.slice(0, 4).map((r) => visible(r)).join(" · ")}</p>}
      {error && (
        <p className="ask-error" role="alert">
          {error}
        </p>
      )}
      <div className="ask-actions">
        <Act className="btn ask-btn quiet" disabled={busy} offline={offline} aria-keyshortcuts="Escape" onAct={() => answer(null, false)}>
          Later
        </Act>
        <span className="grow" />
        <Act className="btn ask-btn secondary" disabled={busy} offline={offline} aria-keyshortcuts="N" onAct={() => answer(null, true)}>
          No card
        </Act>
        <Act className="btn ask-btn primary" disabled={busy} offline={offline} aria-busy={busy} onAct={() => answer(ask.card, true)}>
          Yes, link this chat
        </Act>
      </div>
    </section>
  );
}
