// The writing gestures of chats in the map (CHATS-IN-ONTOLOGY.md §7, §8, §9.4; CH5, from the CH0 mock): Save a note,
// Keep as a note, Put on the board, Share with the team, Forget this chat. One sheet over the place at a time, the
// engine's exact text inside it, a person's own click or key (`trustedOk`: a script's click confirms nothing), Esc
// cancels. Each act is the engine's gated command (`/note`, `/card new`, `/team share`, `/knowledge forget`): the view
// first, then the confirm with the hash of what was shown where the engine asks for one. Nothing here decides what
// may leave: the engine refuses, and its refusal is shown as it said it.
import "../pages/chats.css";
import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { openPage, refusalText } from "../state/dialogs";
import { createStore, useStore } from "../state/store";
import { toast, type CommandReplyEvent } from "../state/app";
import { visible, visibleLines } from "../text/visible";
import { ClosedError } from "../wire/client";
import { CARD_TITLE_MAX, chatCommand, issueUrl, NOTE_MAX, parseFileView, parseForgetAsk, parseIssue, parseKeep, shareArgs, W, type FileView, type ForgetAsk, type IssueView, type KeepView } from "../pages/knowledge/chats";
import { SnippetList, SnippetSheet } from "../views/Snippets";
import { UpdateSheet } from "../views/Update";
import { trustedOk } from "./gesture";
import { AgainSheet, RewindListSheet, RewindSheet } from "./RewindSheet";
import type { RewindPlan, RewindTurn } from "../gen";

export type Sheet =
  | { kind: "note"; turn: number; chat?: string; prefill: string; done?: () => void }
  | { kind: "keep"; key: string; done?: () => void }
  | { kind: "card"; note: string | null; done?: () => void }
  // FI2: a note as an issue on the forge; `end`: what the engine said of the one attempt.
  | { kind: "issue"; note: string; done?: () => void; end?: { said: string; failed?: boolean; url?: URL | null } }
  | { kind: "share"; what: { note: string } | { turn: number }; prefill?: string }
  // AT7w: the person's prompt snippets, and one of them (`name`) or a new one.
  | { kind: "snippets" }
  | { kind: "snippet"; name?: string; text?: string; list?: boolean }
  // RW6: what going back will change (`list`: chosen from the list; `edit`: from Edit, whose Send it is, when there is
  // something to send), the list of messages, and Try again's question.
  | { kind: "rewind"; plan: RewindPlan; first: boolean; list?: boolean; edit?: { send?: (seen: { plan: RewindPlan; force: boolean }) => Promise<void> } }
  | { kind: "rewind-list"; turns: RewindTurn[]; first: boolean }
  | { kind: "again"; plan: RewindPlan; first: boolean }
  // UP2: the question before an update.
  | { kind: "update"; version: string }
  // `title`, `back`: from the menu of a chat (SIDEBAR.md §8.3), until the engine says it; it closed and nothing went.
  | { kind: "forget"; session: string; title?: string; back?: () => void; run: (args: string) => Promise<CommandReplyEvent>; done: (said: string) => void };

export const chatSheet = createStore<{ sheet: Sheet | null }>({ sheet: null });
export const openSheet = (sheet: Sheet) => chatSheet.setState({ sheet });
/** Closes the sheet; what the engine said it did is a toast (the shell's one status region). */
export const closeSheet = (said = "") => {
  const { sheet } = chatSheet.getState();
  chatSheet.setState({ sheet: null });
  if (said) toast(said);
  else if (sheet?.kind === "forget") sheet.back?.();
};

/** Mounted once by the App: the open sheet. */
export function ChatSheetHost() {
  const sheet = useStore(chatSheet, (s) => s.sheet);
  return (
    <>
      {sheet?.kind === "note" && <NoteSheet s={sheet} />}
      {sheet?.kind === "keep" && <KeepSheet s={sheet} />}
      {sheet?.kind === "card" && <CardSheet s={sheet} />}
      {sheet?.kind === "issue" && <IssueSheet s={sheet} />}
      {sheet?.kind === "share" && <ShareSheet s={sheet} />}
      {sheet?.kind === "snippets" && <SnippetList />}
      {sheet?.kind === "snippet" && <SnippetSheet s={sheet} />}
      {sheet?.kind === "rewind" && <RewindSheet key={sheet.plan.turn.is} s={sheet} />}
      {sheet?.kind === "rewind-list" && <RewindListSheet s={sheet} />}
      {sheet?.kind === "again" && <AgainSheet s={sheet} />}
      {sheet?.kind === "update" && <UpdateSheet version={sheet.version} />}
      {sheet?.kind === "forget" && <ForgetSheet s={sheet} />}
    </>
  );
}

/** `close`: of a sheet that is not one of `chatSheet`'s. */
export function Frame({ title, danger, className, close = closeSheet, children, actions }: { title: ReactNode; danger?: boolean; className?: string; close?: () => void; children: ReactNode; actions: ReactNode }) {
  const panel = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = panel.current;
    (el?.querySelector<HTMLElement>("textarea, input:not([type=checkbox])") ?? el?.querySelector<HTMLElement>("h2"))?.focus();
  }, []);
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      e.stopPropagation();
      close();
    } else if (e.key === "Tab" && !e.defaultPrevented) {
      // The focus stays in the sheet: from its last stop to its first, and back.
      const stops = [...panel.current!.querySelectorAll<HTMLElement>("a[href], button:not(:disabled), input:not(:disabled), textarea:not(:disabled), select:not(:disabled), summary, [tabindex='0']")];
      const at = stops.indexOf(document.activeElement as HTMLElement);
      if (!stops.length || (e.shiftKey ? at > 0 : at < stops.length - 1)) return;
      e.preventDefault();
      stops.at(e.shiftKey ? -1 : 0)!.focus();
    }
  };
  return (
    <div className="ch-sheet" onMouseDown={(e) => e.target === e.currentTarget && close()} onKeyDown={onKey}>
      <div ref={panel} className={`ch-dlg${danger ? " ch-dlg-danger" : ""}${className ? ` ${className}` : ""}`} role="dialog" aria-modal="true" aria-labelledby="ch-dlg-h">
        <h2 id="ch-dlg-h" className="ch-dlg-h" tabIndex={-1}>
          {title}
        </h2>
        <div className="ch-dlg-b">{children}</div>
        <div className="ch-dlg-a">{actions}</div>
      </div>
    </div>
  );
}

const Cancel = ({ label = W.cancel }: { label?: string }) => (
  <button type="button" className="btn btn-ghost" onClick={() => closeSheet()}>
    {label}
  </button>
);

export function Refusal({ text }: { text: string | null }) {
  return text ? (
    <p className="page-error ch-refuse" role="alert">
      {visible(text)}
    </p>
  ) : null;
}

/** The exact file the engine will sign, line by line through `visible` (the file holds hostile text). */
function FileBox({ file, label }: { file: string; label: string }) {
  return (
    <pre className="ch-json" aria-label={label} tabIndex={0}>
      {file.split("\n").map((l, i) => (
        <span key={i}>
          {visible(l)}
          {"\n"}
        </span>
      ))}
    </pre>
  );
}

/** Save a note (§7.2): the person's words against a turn of the open chat; `/note turn <n> <text>`. */
function NoteSheet({ s }: { s: Extract<Sheet, { kind: "note" }> }) {
  const [text, setText] = useState(s.prefill);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const v = text.trim();
  const long = [...v].length > NOTE_MAX;
  const save = (e: Event) => {
    if (!trustedOk(e) || !v || long || busy) return;
    setBusy(true);
    chatCommand("note", `turn ${s.chat ? `turn:${s.chat}/${s.turn}` : s.turn} ${v}`).then(
      (r) => (closeSheet(r.text), s.done?.()),
      (x) => (setError(refusalText(x)), setBusy(false)),
    );
  };
  return (
    <Frame
      title={W.saveTitle}
      actions={
        <>
          <Cancel />
          <span className="grow" />
          <button type="button" className="btn btn-primary" disabled={!v || long || busy} onClick={(e) => save(e.nativeEvent)}>
            {W.saveGo}
          </button>
        </>
      }
    >
      <p className="ask-ctx">
        {W.saveCtx(s.turn, !!s.chat)}
        {s.prefill ? W.saveSel : ""}
      </p>
      <label className="visually-hidden" htmlFor="ch-note-area">
        {W.Note}
      </label>
      <textarea id="ch-note-area" className="field ch-area" rows={5} value={text} onChange={(e) => setText(e.target.value)} aria-describedby="ch-note-count ch-note-why" />
      <p className="fine ch-count" id="ch-note-count">
        {W.count([...v].length, NOTE_MAX)}
      </p>
      <Refusal text={long ? W.tooLong([...v].length, NOTE_MAX) : error} />
      <p className="fine" id="ch-note-why">
        {W.saveFine}
      </p>
    </Frame>
  );
}

/** Keep as a note (§7.2, [A27]): the model's text and its turn shown first; saved only with the hash of what was shown. */
function KeepSheet({ s }: { s: Extract<Sheet, { kind: "keep" }> }) {
  const [view, setView] = useState<KeepView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    chatCommand("note", `keep ${s.key}`).then(
      (r) => (parseKeep(r.data) ? setView(parseKeep(r.data)) : setError(r.text)),
      (x) => setError(refusalText(x)),
    );
  }, [s.key]);
  const keep = (e: Event) => {
    if (!trustedOk(e) || !view || busy) return;
    setBusy(true);
    chatCommand("note", `keep ${view.key} ${view.hash}`).then(
      (r) => (closeSheet(r.text), s.done?.()),
      (x) => (setError(refusalText(x)), setBusy(false)),
    );
  };
  return (
    <Frame
      title={W.keepTitle}
      actions={
        <>
          <Cancel label={W.notNow} />
          <span className="grow" />
          <button type="button" className="btn btn-primary" disabled={!view || busy} onClick={(e) => keep(e.nativeEvent)}>
            {W.keepGo}
          </button>
        </>
      }
    >
      <p className="ask-ctx">
        {view?.turn != null ? `The model named this from turn ${view.turn}. ` : ""}
        {W.keepCtx}
      </p>
      {view && <blockquote className="ask-quote ch-keep-q ch-model">{visibleLines(view.text)}</blockquote>}
      <Refusal text={error} />
      <p className="fine">{W.keepFine}</p>
    </Frame>
  );
}

/** Debounced views: the engine builds the exact file again after the person stops typing. */
function useView<T>(build: () => Promise<T>, deps: unknown[]): { view: T | null; error: string | null; stale: boolean } {
  const [view, setView] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [stale, setStale] = useState(true);
  const seq = useRef(0);
  useEffect(() => {
    const mine = ++seq.current;
    setStale(true);
    const t = setTimeout(
      () =>
        build().then(
          (v) => mine === seq.current && (setView(v), setError(null), setStale(false)),
          (x) => mine === seq.current && (setView(null), setError(refusalText(x)), setStale(false)),
        ),
      view === null && error === null ? 0 : 300,
    );
    return () => clearTimeout(t);
  }, deps); // eslint-disable-line react-hooks/exhaustive-deps
  return { view, error, stale };
}

const FLAG = /(^|\s)--(from|yes)(\s|$)/;

/** Put on the board / New card (§7.3): `/card new [--from <note>] <title>`, the card file shown, `--yes <hash>`. */
function CardSheet({ s }: { s: Extract<Sheet, { kind: "card" }> }) {
  const [title, setTitle] = useState<string | null>(s.note ? null : "");
  const [busy, setBusy] = useState(false);
  const [sent, setSent] = useState<string | null>(null);
  const [made, setMade] = useState<string | null>(null);
  const t = (title ?? "").trim();
  const bad = title !== null && FLAG.test(t) ? "A title cannot hold the words --from or --yes." : [...t].length > CARD_TITLE_MAX ? `The title is ${[...t].length} of ${CARD_TITLE_MAX} characters.` : null;
  const args = (yes?: string) => `new${s.note ? ` --from ${s.note}` : ""}${t ? ` ${t}` : ""}${yes ? ` --yes ${yes}` : ""}`;
  const { view, error, stale } = useView<FileView | null>(
    () => (bad || (!s.note && !t) ? Promise.resolve(null) : chatCommand("card", args()).then((r) => parseFileView(r.data, "card"))),
    [t, bad],
  );
  // The note's own title, as the engine cut it, fills the box once.
  useEffect(() => {
    if (title === null && view) setTitle((JSON.parse(view.file) as { title?: string }).title ?? "");
  }, [view, title]);
  const ok = (e: Event) => {
    if (!trustedOk(e) || !view || stale || busy) return;
    setBusy(true);
    chatCommand("card", args(view.hash)).then(
      () => (setMade(W.cardDone), s.done?.()),
      (x) => (setSent(refusalText(x)), setBusy(false)),
    );
  };
  if (made)
    return (
      <Frame key="made" title={s.note ? W.cardTitle : W.newCardTitle} actions={<Cancel label={W.close} />}>
        <p role="status">{made}</p>
      </Frame>
    );
  return (
    <Frame
      title={s.note ? W.cardTitle : W.newCardTitle}
      actions={
        <>
          <Cancel />
          <span className="grow" />
          <button type="button" className="btn btn-primary" disabled={!view || stale || busy || !!bad} aria-busy={busy} onClick={(e) => ok(e.nativeEvent)}>
            {W.cardGo}
          </button>
        </>
      }
    >
      <p className="ask-ctx">
        {s.note ? `${W.cardFromNote} ` : ""}
        {W.cardCtx}
      </p>
      <label className="ch-label" htmlFor="ch-card-title">
        {W.title}
      </label>
      <input id="ch-card-title" className="field" autoComplete="off" value={title ?? ""} onChange={(e) => setTitle(e.target.value)} />
      <Refusal text={bad ?? sent ?? error} />
      {view && (
        <>
          {view.lines.length > 0 && (
            <ul className="ch-findings">
              {view.lines.map((l, i) => (
                <li key={i}>{visible(l)}</li>
              ))}
            </ul>
          )}
          <p className="ch-label">{W.theFile}</p>
          <FileBox file={view.file} label={W.theFile} />
          <p className="fine mono ch-hash">{W.hash(view.hash)}</p>
        </>
      )}
      {stale && view && <p className="fine">{W.stale}</p>}
      <p className="fine">Everyone who can read the team repository will read it; a withdrawn card stays in that repository's history.</p>
    </Frame>
  );
}

/** Open an issue (V0.3.2-PART-B.md §1.2): `/card new --forge --from <note>`, the engine's view drawn whole, one confirm
 * with its hash. The same confirm sent twice opens two issues: the button is off while it waits, and the answer comes
 * back to a sheet that was closed meanwhile, because it may say that the issue is there. */
function IssueSheet({ s }: { s: Extract<Sheet, { kind: "issue" }> }) {
  const [view, setView] = useState<IssueView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const opened = !!s.end && !s.end.failed;
  const args = `new --forge --from ${s.note}`;
  useEffect(() => {
    if (opened) return;
    chatCommand("card", args).then(
      (r) => (parseIssue(r.text, r.data) ? setView(parseIssue(r.text, r.data)) : setError(r.text)),
      (x) => setError(refusalText(x)),
    );
  }, [args]); // eslint-disable-line react-hooks/exhaustive-deps
  const end = (end: NonNullable<typeof s.end>) => {
    setBusy(false);
    const now = chatSheet.getState().sheet;
    if (!now || now.kind === "issue") openSheet({ ...s, end });
    else toast(end.said, end.failed ? "error" : "info");
  };
  const ok = (e: Event) => {
    if (!trustedOk(e) || !view || busy) return;
    setBusy(true);
    chatCommand("card", `${args} --yes ${view.hash}`).then(
      (r) => (end({ said: r.text, url: issueUrl(r.data) }), s.done?.()),
      (x) => end({ said: x instanceof ClosedError ? W.issueLost : refusalText(x), failed: true }),
    );
  };
  if (s.end && opened)
    return (
      <Frame key="opened" title={W.issueTitle} actions={<Cancel label={W.close} />}>
        <p role="status">{visible(s.end.said)}</p>
        {s.end.url && (
          <p>
            <a href={s.end.url.href} target="_blank" rel="noopener noreferrer">
              {visible(W.issueOn(s.end.url.host))}
            </a>
          </p>
        )}
      </Frame>
    );
  const refused = busy ? null : (s.end?.said ?? error);
  return (
    <Frame
      title={W.issueTitle}
      actions={
        <>
          <Cancel label={view || !error ? W.cancel : W.close} />
          <span className="grow" />
          {!view && error?.includes("needs sign-in") ? (
            <button type="button" className="btn btn-primary" onClick={() => (closeSheet(), openPage("settings", "team"))}>
              {W.signIn}
            </button>
          ) : (
            <button type="button" className="btn btn-primary" disabled={!view || busy} aria-busy={busy} onClick={(e) => ok(e.nativeEvent)}>
              {busy ? W.issueGoing : W.issueGo}
            </button>
          )}
        </>
      }
    >
      {view && (
        <pre className="ch-json" aria-label={W.issueText} tabIndex={0}>
          {visibleLines(view.text)}
        </pre>
      )}
      {!view && !error && (
        <p className="fine" role="status">
          {W.issueReading}
        </p>
      )}
      <Refusal text={refused} />
    </Frame>
  );
}

/** Share with the team (§8.2): the piece exactly as it would leave, the editable box, the hash its confirm names. */
function ShareSheet({ s }: { s: Extract<Sheet, { kind: "share" }> }) {
  const [text, setText] = useState<string | null>(s.prefill ? s.prefill : null);
  const [noTitle, setNoTitle] = useState(false);
  const [busy, setBusy] = useState(false);
  const [sent, setSent] = useState<string | null>(null);
  const [titled, setTitled] = useState(false);
  const what = "note" in s.what ? { note: s.what.note } : { turn: s.what.turn };
  const { view, error, stale } = useView<FileView | null>(() => chatCommand("team", shareArgs(what, { noTitle, text })).then((r) => parseFileView(r.data, "piece")), [text, noTitle]);
  useEffect(() => {
    if (!view) return;
    if (text === null) setText((JSON.parse(view.file) as { text?: string }).text ?? "");
    if (view.title) setTitled(true);
  }, [view, text]);
  const ok = (e: Event) => {
    if (!trustedOk(e) || !view || stale || busy) return;
    setBusy(true);
    chatCommand("team", shareArgs(what, { noTitle, text, yes: view.hash })).then(
      (r) => closeSheet(r.text),
      (x) => (setSent(refusalText(x)), setBusy(false)),
    );
  };
  return (
    <Frame
      title={W.shareTitle}
      actions={
        <>
          <Cancel />
          <span className="grow" />
          <button type="button" className="btn btn-primary" disabled={!view || stale || busy} onClick={(e) => ok(e.nativeEvent)}>
            {W.shareGo}
          </button>
        </>
      }
    >
      <p className="ask-ctx">{W.shareCtx}</p>
      <label className="ch-label" htmlFor="ch-share-text">
        {W.text}
      </label>
      <textarea id="ch-share-text" className="field ch-area" rows={6} value={text ?? ""} onChange={(e) => setText(e.target.value)} />
      <Refusal text={sent ?? error} />
      {titled && (
        <label className="field-check">
          <input type="checkbox" checked={!noTitle} onChange={(e) => setNoTitle(!e.target.checked)} /> {W.withTitle}
        </label>
      )}
      {view && (
        <>
          {view.lines.length > 0 && (
            <ul className="ch-findings">
              {view.lines.map((l, i) => (
                <li key={i}>{visible(l)}</li>
              ))}
            </ul>
          )}
          <p className="ch-label">{W.theFile}</p>
          <FileBox file={view.file} label={W.theFile} />
          <p className="fine mono ch-hash">{W.hash(view.hash)}</p>
        </>
      )}
      {stale && view && <p className="fine">{W.stale}</p>}
      <dl className="facts ch-facts">
        <dt>Who reads it</dt>
        <dd>everyone who can read the team repository</dd>
        <dt>Taken back</dt>
        <dd>a withdrawn piece stays in that repository's git history and in every clone already made</dd>
        <dt>Names</dt>
        <dd>{W.names}</dd>
      </dl>
    </Frame>
  );
}

/** Forget this chat (§9.4): the engine's own ask (what goes, the notes, the shared items, what it cannot reach), then
 * `/knowledge forget <id> [--notes] --yes`. The chat that is open is refused by the engine, with its reason. */
function ForgetSheet({ s }: { s: Extract<Sheet, { kind: "forget" }> }) {
  const [drop, setDrop] = useState(false);
  const [ask, setAsk] = useState<{ lines: string[]; data: ForgetAsk } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    setAsk(null);
    s.run(`forget ${s.session}${drop ? " --notes" : ""}`).then(
      (r) => {
        const data = parseForgetAsk(r.data);
        // The last line is the command to type in a terminal; the button is that here.
        data ? setAsk({ lines: r.text.split("\n").filter((l) => !l.startsWith("To forget it:")), data }) : setError(r.text);
      },
      (x) => setError(refusalText(x)),
    );
  }, [s, drop]);
  const go = (e: Event) => {
    if (!trustedOk(e) || !ask || busy) return;
    setBusy(true);
    s.run(`forget ${ask.data.id}${drop ? " --notes" : ""} --yes`).then(
      (r) => (closeSheet(r.text), s.done(r.text)),
      (x) => (setError(refusalText(x)), setBusy(false)),
    );
  };
  const reach = ask?.lines.find((l) => l.startsWith("Forget cannot reach:"));
  const goes = ask?.lines.filter((l) => l !== reach) ?? [];
  return (
    <Frame
      title={ask || s.title ? `${W.forgetTitle} “${visible(ask?.data.title || s.title || "")}”` : W.forgetTitle}
      danger
      actions={
        <>
          <Cancel label={ask ? W.cancel : W.close} />
          <span className="grow" />
          {ask && (
            <button type="button" className="btn btn-danger" disabled={busy} onClick={(e) => go(e.nativeEvent)}>
              {W.forgetGo}
            </button>
          )}
        </>
      }
    >
      {!ask && !error && <p className="fine">{W.forgetting}</p>}
      <Refusal text={error} />
      {ask && (
        <>
          <p className="ask-ctx">{W.forgetCtx}</p>
          <h3 className="ch-dlg-sub">What goes</h3>
          <ul className="ch-list">
            {goes.map((l, i) => (
              <li key={i}>{visible(l)}</li>
            ))}
          </ul>
          {ask.data.notes > 0 && (
            <label className="field-check">
              <input type="checkbox" checked={drop} onChange={(e) => setDrop(e.target.checked)} /> {W.dropNotes(ask.data.notes)}
            </label>
          )}
          {reach && (
            <>
              <h3 className="ch-dlg-sub">What it cannot reach</h3>
              <p className="ch-quiet">{visible(reach.replace(/^Forget cannot reach: /, ""))}</p>
            </>
          )}
        </>
      )}
    </Frame>
  );
}
