// Review (UI-DESIGN-2 §5, plan W5a): everything waiting for a decision outside a chat, in one queue: project code
// that has not run (MCP servers, hooks, language servers, skills: the trust items) and the memory writes the model
// asked for. The trust rules are 0.2's (UI.md §4.2, TRUST-WITHOUT-CODE §5): the list approves nothing; the detail
// shows every field as text, starts on "Don't run it", and its approve and forget buttons act only when the end of
// the details was on screen, the view has been still for 300 ms in a visible, focused window, and a person's own
// pointer or key (focus arrived by Tab or an arrow) pressed them. The decision carries the hash the detail showed;
// the host checks it and the timing again (WIRE §4.2). Memory writes are not trust items (scope F26): plain buttons
// on a trusted gesture.
import { useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import type { TrustDecision, TrustEntry, TrustStatus } from "../gen";
import { Icon } from "../icons/Icon";
import { keyArrival, pointerOk, TrustGate, trustedOk } from "../dialogs/gesture";
import { useStore } from "../state/store";
import { slot } from "../state/store";
import { commandFor } from "../state/app";
import { refusalText } from "../state/dialogs";
import { approved, askLines, commandLine, decide, facts, keyOf, KIND_WORDS, kindLine, listTrust, trustView } from "../state/trust";
import { controller } from "../start";
import { visible, visibleLines } from "../text/visible";

/** The person's words for a trust item's state (UI-DESIGN-2 §5): the list says what will happen, not the engine's state. */
const STATE: Record<TrustStatus, { word: string; tone: string }> = {
  pending: { word: "Not run yet", tone: "attn" },
  session: { word: "This session", tone: "ok" },
  remembered: { word: "Approved", tone: "ok" },
  rule: { word: "Allowed by a rule", tone: "ok" },
  rejected: { word: "Won't run", tone: "off" },
};

/** An approve or forget button (and the catalog's add, MC4): disabled with the reason until the gate opens (or while
 * `blocked`); acts on a real pointer click or an
 * Enter/Space whose focus arrived by key; a script's `click()`, a key-made click or a hover never acts. */
export function Gated({ gate, onAct, className, describedBy, blocked, children }: { gate: TrustGate; onAct: () => void; className: string; describedBy: string; blocked?: boolean; children: ReactNode }) {
  const ready = gate.ready() && !blocked;
  const click = (e: MouseEvent<HTMLButtonElement>) => {
    if (pointerOk(e.nativeEvent) && gate.ready() && !blocked) onAct();
  };
  const key = (e: KeyboardEvent<HTMLButtonElement>) => {
    if (e.key !== "Enter" && e.key !== " ") return;
    e.preventDefault(); // the browser's own key-made click is not used
    if (keyArrival.keyOk(e.currentTarget, { key: e.key, repeat: e.repeat, isTrusted: e.nativeEvent.isTrusted }) && gate.ready() && !blocked) onAct();
  };
  return (
    <button type="button" className={className} disabled={!ready} aria-describedby={describedBy} onClick={click} onKeyDown={key} onFocus={(e) => keyArrival.focused(e.currentTarget)}>
      {children}
    </button>
  );
}

function Detail({ entry }: { entry: TrustEntry }) {
  const view = useStore(trustView, (v) => v);
  const gate = useMemo(() => new TrustGate(), []);
  const [, tick] = useReducer((n: number) => n + 1, 0);
  const end = useRef<HTMLDivElement>(null);
  const reject = useRef<HTMLButtonElement>(null);
  const busy = useRef(false);
  const key = keyOf(entry);
  const reasonId = `trust-reason-${entry.item.kind}-${entry.item.id}`.replace(/[^A-Za-z0-9_-]/g, "_");

  // A new item: nothing seen yet, focus on Reject (rule 7; code focus never counts as a key arrival).
  useLayoutEffect(() => {
    gate.reset();
    reject.current?.focus();
    tick();
  }, [key, gate]);
  // Any re-render of the details (a new TrustState, a new hash) restarts the wait (rule 5).
  useEffect(() => {
    gate.rendered();
    tick();
  }, [entry, gate]);
  // Rule 4: the end marker on screen once.
  useEffect(() => {
    const el = end.current;
    if (!el || typeof IntersectionObserver === "undefined") return;
    const io = new IntersectionObserver((seen) => {
      if (seen.some((s) => s.isIntersecting)) {
        gate.sawEnd();
        tick();
      }
    });
    io.observe(el);
    return () => io.disconnect();
  }, [key, gate]);
  // Rule 6: a hidden or unfocused window holds the buttons; coming back restarts the wait.
  useEffect(() => {
    const update = () => {
      gate.windowState(document.visibilityState === "visible", document.hasFocus());
      tick();
    };
    update();
    window.addEventListener("focus", update);
    window.addEventListener("blur", update);
    document.addEventListener("visibilitychange", update);
    return () => {
      window.removeEventListener("focus", update);
      window.removeEventListener("blur", update);
      document.removeEventListener("visibilitychange", update);
    };
  }, [gate]);
  // Redraw when the wait ends.
  const left = gate.waitLeft();
  useEffect(() => {
    if (left <= 0) return;
    const t = setTimeout(tick, left + 10);
    return () => clearTimeout(t);
  }, [left]);

  const act = (decision: TrustDecision) => {
    if (busy.current || !controller) return;
    busy.current = true;
    void decide(controller, entry, decision).finally(() => {
      busy.current = false;
    });
  };
  const plain = (decision: TrustDecision) => (e: MouseEvent<HTMLButtonElement>) => {
    if (trustedOk(e.nativeEvent)) act(decision);
  };
  const files = askLines(entry, "skill_files");
  const findings = askLines(entry, "skill_findings");
  const license = askLines(entry, "license")[0];
  const isApproved = approved(entry.status);
  const reason = gate.reason();
  const titleId = `trust-title-${reasonId}`;
  const kind = KIND_WORDS[entry.item.kind];
  return (
    <article className="detail" aria-labelledby={titleId}>
      <h2 id={titleId} className="detail-title">
        {kind.charAt(0).toUpperCase() + kind.slice(1)} “{visible(entry.item.id)}”
      </h2>
      <p className="detail-sub">
        {entry.status === "pending" ? "Found in the project; has not run" : STATE[entry.status].word}
        {entry.item.sources.length > 0 && <> · declared in {entry.item.sources.map((s) => visible(s)).join(", ")}</>}
      </p>
      {view.error && (
        <p className="page-error" role="alert">
          <Icon name="circle-exclamation-point" />
          <span>
            {view.error}
            {view.changed.length > 0 && <> Changed while you were looking: {view.changed.map((c) => visible(c)).join(", ")}.</>}
          </span>
        </p>
      )}
      <dl className="facts">
        {facts(entry).map(([term, value], i) => (
          <div key={i} className="facts-row">
            <dt>{term}</dt>
            <dd>{visible(value)}</dd>
          </div>
        ))}
        {license && (
          <div className="facts-row">
            <dt>licence</dt>
            <dd>{visible(license)}</dd>
          </div>
        )}
      </dl>
      {files.length > 0 && (
        <pre className="row-pre detail-pre" aria-label="Files of the skill">
          {files.map((f) => visible(f)).join("\n")}
        </pre>
      )}
      {findings.length > 0 && (
        <pre className="row-pre detail-pre" aria-label="Scanner findings">
          {findings.map((f) => visible(f)).join("\n")}
        </pre>
      )}
      {entry.content_not_bound && (
        <p className="note" role="note">
          <b>Changes without asking.</b> Not bound to its code: what runs can change after you approve (for example a
          package downloaded at each start), so approving trusts whatever that name points to later.
        </p>
      )}
      {entry.changed.length > 0 && (
        <p className="note" role="note">
          <b>Changed since it was approved:</b> {entry.changed.map((c) => visible(c)).join(", ")}.
        </p>
      )}
      <p className="end-rule" ref={end}>
        End of details
      </p>
      <div className="detail-actions">
        {isApproved ? (
          <>
            <button type="button" ref={reject} className="btn btn-secondary" onClick={(e) => trustedOk(e.nativeEvent) && trustView.setState((v) => ({ ...v, open: null, focusAfter: key }))}>
              Keep
            </button>
            <span className="grow" />
            <button type="button" className="btn btn-secondary" onClick={plain("reject")}>
              Don't run it in this session
            </button>
            <Gated gate={gate} className="btn btn-danger" describedBy={reasonId} onAct={() => act("forget")}>
              Stop trusting it
            </Gated>
          </>
        ) : (
          <>
            <button type="button" ref={reject} className="btn btn-secondary" onClick={plain("reject")}>
              Don't run it
            </button>
            <span className="grow" />
            <Gated gate={gate} className="btn btn-secondary" describedBy={reasonId} onAct={() => act("session")}>
              Run in this session
            </Gated>
            <Gated gate={gate} className="btn btn-primary" describedBy={reasonId} onAct={() => act("remember")}>
              Approve and remember
            </Gated>
          </>
        )}
      </div>
      <p className="reason" id={reasonId}>
        {reason ?? "Any change to what it runs or its environment asks again."}
      </p>
    </article>
  );
}

/** A memory write the model asked for (`/memory pending`). Model text: shown through `visible`. */
interface MemoryWrite {
  n: number;
  action: string;
  file: string;
  content: string;
  old_text?: string | null;
}

const ACTION_WORDS: Record<string, string> = { add: "Add to", replace: "Replace in", remove: "Remove from" };

/** The selected row of the queue: a trust item's key, or the memory writes. */
const MEMORY = "memory:writes";

/** The pending memory writes, each with the words it adds (and, for a replace, what it replaces: before → after),
 * saved or dropped by `/memory approve|reject <n>` on a trusted gesture. */
function MemoryDetail({ writes, busy, onDecide, note, error }: { writes: MemoryWrite[]; busy: boolean; onDecide: (n: number, verb: "approve" | "reject") => void; note: string | null; error: string | null }) {
  return (
    <article className="detail" aria-labelledby="memory-title">
      <h2 id="memory-title" className="detail-title">
        What the model asked to remember
      </h2>
      <p className="detail-sub">Nothing is saved until you approve it. Saved entries are read at the start of every session.</p>
      {error && (
        <p className="page-error" role="alert">
          <Icon name="circle-exclamation-point" />
          <span>{visible(error)}</span>
        </p>
      )}
      {note && (
        <p className="panel-note" role="status">
          {visible(note)}
        </p>
      )}
      {writes.length === 0 ? (
        <p className="empty-line">No memory writes are waiting.</p>
      ) : (
        <ul className="mem-list" aria-label="Pending memory writes">
          {writes.map((w) => (
            <li key={w.n}>
              <p className="mem-what">
                {ACTION_WORDS[w.action] ?? visible(w.action)} <span className="mono">{visible(w.file)}</span>
              </p>
              {w.old_text ? (
                <div className="mem-change">
                  <span className="mem-label">Before</span>
                  <pre className="row-pre mem-before" aria-label="Replaces">
                    {visibleLines(w.old_text)}
                  </pre>
                  <span className="mem-label">After</span>
                  <pre className="row-pre" aria-label="Entry">
                    {visibleLines(w.content)}
                  </pre>
                </div>
              ) : (
                <pre className="row-pre" aria-label="Entry">
                  {visibleLines(w.content)}
                </pre>
              )}
              <div className="detail-actions">
                <button type="button" className="btn btn-secondary" disabled={busy} onClick={(e) => trustedOk(e.nativeEvent) && onDecide(w.n, "reject")}>
                  Don't save it
                </button>
                <span className="grow" />
                <button type="button" className="btn btn-secondary" disabled={busy} onClick={(e) => trustedOk(e.nativeEvent) && onDecide(w.n, "approve")}>
                  Save it
                </button>
              </div>
            </li>
          ))}
        </ul>
      )}
    </article>
  );
}

/** `/memory pending` and the decision on one write. Replies are matched by command name, so one at a time. */
function useMemoryWrites() {
  const busy = useStore(slot, (s) => s.busy);
  const [writes, setWrites] = useState<MemoryWrite[] | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const load = () => {
    if (!controller) return;
    commandFor(controller, "memory", "pending").then(
      (reply) => {
        const data = reply.data as { pending?: MemoryWrite[] } | null | undefined;
        setWrites(Array.isArray(data?.pending) ? data.pending : []);
        if (reply.is_error) setError(reply.text);
      },
      (e) => setError(refusalText(e)),
    );
  };
  // The engine answers `/memory` between turns.
  useEffect(() => {
    if (!busy) load();
  }, [busy]);
  const decide = (n: number, verb: "approve" | "reject") => {
    if (!controller) return;
    setError(null);
    commandFor(controller, "memory", `${verb} ${n}`).then(
      (reply) => {
        if (reply.is_error) setError(reply.text);
        else setNote(reply.text);
        load();
      },
      (e) => setError(refusalText(e)),
    );
  };
  return { writes, busy, note, error, decide };
}

export function Review() {
  const view = useStore(trustView, (v) => v);
  const live = useStore(slot, (s) => s.trust);
  const memory = useMemoryWrites();
  const [memoryOpen, setMemoryOpen] = useState(false);
  const list = useRef<HTMLUListElement>(null);
  // Opened by a person (the page only opens from a click, a key or `/trust`): list on this connection (rule 2), and
  // again whenever a new TrustState makes the shown list stale (WIRE §4.2).
  useEffect(() => {
    if (controller) void listTrust(controller);
  }, [live]);
  // Capture every key, to know when focus arrives by Tab or an arrow (rule 9).
  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => keyArrival.key(e);
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, []);
  // Rule 11: after a decision, the next pending row (a row, not a button) has the focus.
  useEffect(() => {
    if (!view.focusAfter || view.open) return;
    const row = list.current?.querySelector<HTMLButtonElement>(`[data-key="${CSS.escape(view.focusAfter)}"]`);
    row?.focus();
    trustView.setState((v) => ({ ...v, focusAfter: null }));
  }, [view.focusAfter, view.open, view.items]);

  const items = view.items ?? [];
  const open = memoryOpen ? undefined : items.find((e) => keyOf(e) === view.open);
  const writes = memory.writes ?? [];
  const pick = (key: string) => {
    setMemoryOpen(false);
    trustView.setState((v) => ({ ...v, open: key, error: null, changed: [] }));
  };
  const lede = (
    <p className="lede">
      Code from this project that has not run yet, and what the model asked to remember. Nothing here starts or is saved
      until you approve it; your chats work without it.
    </p>
  );
  if (view.items === null) return <div className="review">{lede}<p className="empty-line">{view.error ?? "Loading what waits for you…"}</p></div>;
  if (!items.length && !writes.length)
    return (
      <div className="review">
        {lede}
        <p className="empty-line">Nothing waits for you. Project MCP servers, hooks, language servers, installed skills and memory writes appear here before they run or are saved.</p>
      </div>
    );
  return (
    <div className="review">
      {lede}
      {!open && view.error && (
        <p className="page-error" role="alert">
          <Icon name="circle-exclamation-point" />
          <span>{view.error}</span>
        </p>
      )}
      <div className="split">
        <div>
          {items.length > 0 && (
            <ul className="item-list" aria-label="Waiting to run" ref={list}>
              {items.map((e) => (
                <li key={keyOf(e)}>
                  <button type="button" className="item" data-key={keyOf(e)} aria-current={!memoryOpen && keyOf(e) === view.open ? "true" : undefined} onClick={() => pick(keyOf(e))}>
                    <span className="item-name">{visible(e.item.id)}</span>
                    <span className={`item-tag tone-${STATE[e.status].tone}`}>{STATE[e.status].word}</span>
                    <span className="item-kind">
                      {visible(kindLine(e.item))} · {visible(commandLine(e.item)).slice(0, 80)}
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          )}
          {writes.length > 0 && (
            <ul className="item-list item-list-memory" aria-label="Memory writes">
              <li>
                <button type="button" className="item" data-key={MEMORY} aria-current={memoryOpen ? "true" : undefined} onClick={() => setMemoryOpen(true)}>
                  <span className="item-name">
                    Memory: {writes.length} {writes.length === 1 ? "write" : "writes"}
                  </span>
                  <span className="item-tag tone-attn">Not saved yet</span>
                  <span className="item-kind">{[...new Set(writes.map((w) => visible(w.file)))].join(", ")}</span>
                </button>
              </li>
            </ul>
          )}
        </div>
        {memoryOpen ? (
          <MemoryDetail writes={writes} busy={memory.busy} onDecide={memory.decide} note={memory.note} error={memory.error} />
        ) : open ? (
          <Detail entry={open} />
        ) : (
          <p className="empty-line">Pick an item to read what it runs, or the memory writes to read what would be saved.</p>
        )}
      </div>
    </div>
  );
}
