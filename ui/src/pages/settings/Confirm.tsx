// The confirmation sheet (SETTINGS-UI.md D4, §6.3, §6.4 P4 P5, §19.8; the approved mock's words): the host's own view
// of a confirmed change, drawn as text: its title, what is now and what comes after (a command, an address, a path in
// mono), what it means, the weakening line. The confirm button names the action (the mock's P3) and acts only as
// Review's approve does (TrustGate: the end on screen, 300 ms still, a visible focused window, a person's pointer or a
// key that arrived by Tab). It is a modal region of the Settings body: the rest of the page is inert while it is open,
// Tab stays inside it, Escape is Cancel, and focus starts on Cancel (rule 7).
import { useEffect, useLayoutEffect, useRef, type KeyboardEvent, type MouseEvent } from "react";
import { trustedOk } from "../../dialogs/gesture";
import { Icon } from "../../icons/Icon";
import { useStore } from "../../state/store";
import { visible } from "../../text/visible";
import { Gated } from "../Review";
import { useAddGate } from "./catalog/Recipe";
import { settingsData } from "./data";
import { askAgain, cancelPending, confirmPending, pending, refusalWords, type Labeller, type Worder } from "./save";

/** Two minutes, as the host's own expiry (R3). */
const EXPIRES_MS = 120_000;

/** P3: the action, from the host's title ("Start new chats in Auto?" → "Start new chats in Auto"). */
export function yesWords(title: string): string {
  return title.replace(/\?$/, "").trim() || "Save the change";
}
/** And its opposite: keep what is there now, when there is one value to keep. */
export function noWords(lines: { before?: string | null; mono: boolean }[]): string {
  return lines.length === 1 && lines[0]!.before && !lines[0]!.mono ? `Keep ${lines[0]!.before}` : "Cancel";
}

export function Confirm({ backTo, ctx }: { backTo: string; ctx: { label: Labeller; words: Worder } }) {
  const p = useStore(pending, (s) => s.current)!;
  const file = useStore(settingsData, (s) => s.host?.file.shown ?? null);
  const end = useRef<HTMLParagraphElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const root = useRef<HTMLDivElement>(null);
  const gate = useAddGate(p.view.id, end, p.view);
  const v = p.view;
  const expired = p.refused === "expired" || performance.now() - p.at > EXPIRES_MS;
  const refused = expired ? "expired" : p.refused === "changed" ? "changed" : null;
  const yes = yesWords(v.title);

  // Rule 7: focus on Cancel when a new view opens (a focus by code never counts as a key arrival).
  useLayoutEffect(() => cancel.current?.focus(), [v.id]);
  // The rest of the page is inert while the sheet is open (the nav, the sidebar, the composer).
  useEffect(() => {
    const outside = [...document.querySelectorAll<HTMLElement>(".snav, .sidebar, .composer, .place-head, header")].filter((el) => !root.current?.contains(el));
    for (const el of outside) el.inert = true;
    return () => {
      for (const el of outside) el.inert = false;
    };
  }, []);
  // An expired view stays on screen with its words; redraw when the two minutes pass.
  useEffect(() => {
    const left = EXPIRES_MS - (performance.now() - p.at);
    if (left <= 0) return;
    const t = setTimeout(() => pending.setState((s) => (s.current && s.current.view.id === v.id ? { current: { ...s.current } } : s)), left + 10);
    return () => clearTimeout(t);
  }, [v.id, p.at]);

  // Escape is Cancel wherever the focus is, and never reaches the place (whose Escape leaves Settings).
  useEffect(() => {
    const esc = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      cancelPending();
    };
    window.addEventListener("keydown", esc, true);
    return () => window.removeEventListener("keydown", esc, true);
  }, []);
  const trap = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== "Tab" || !root.current) return;
    const all = [...root.current.querySelectorAll<HTMLElement>("button:not(:disabled), summary, [href], [tabindex='0']")];
    const first = all[0];
    const last = all[all.length - 1];
    if (e.shiftKey && document.activeElement === first) (e.preventDefault(), last?.focus());
    else if (!e.shiftKey && document.activeElement === last) (e.preventDefault(), first?.focus());
  };
  const again = (e: MouseEvent<HTMLButtonElement>) => trustedOk(e.nativeEvent) && void askAgain(e.nativeEvent, ctx);
  // One line for one change: the values in the row's own words when the host's text is the raw value it writes
  // ("auto" → "Auto"), and what is in effect now when the file held none (the host's line has no "before" then).
  const one = v.lines.length === 1 && p.changes.length === 1 && p.rows.length === 1 ? { row: p.rows[0]!, change: p.changes[0]! } : null;
  const raw = (x: unknown) => (typeof x === "string" ? x : JSON.stringify(x));
  const single = v.lines.length === 1 && !v.lines[0]!.mono
    ? {
        ...v.lines[0]!,
        after: one && one.change.value !== undefined && v.lines[0]!.after === raw(one.change.value) ? ctx.words(one.row, one.change.value) : v.lines[0]!.after,
        before: v.lines[0]!.before ?? (one ? ctx.words(one.row, one.row.value) : null),
      }
    : null;
  const no = noWords(single ? [single] : v.lines);
  const reason = refused ? "Nothing was changed." : gate.reason()?.replace("to approve", "to continue") ?? "";

  return (
    <div className="st-confirm" ref={root} role="dialog" aria-modal="true" aria-labelledby="st-conf-h" aria-describedby="st-conf-cap" onKeyDown={trap}>
      <button type="button" className="btn btn-ghost btn-sm cat-back" onClick={cancelPending}>
        ‹ {backTo}
      </button>
      <p className="st-cap" id="st-conf-cap">
        Haecceity asks before it saves this · asked from this page
      </p>
      <h2 id="st-conf-h">{visible(p.undo !== undefined ? `Undo: ${v.title}` : v.title)}</h2>
      {refused && (
        <div className="page-error" role="alert">
          <Icon name="circle-exclamation-point" />
          <span>
            {refusalWords(refused, "", {})}{" "}
            <button type="button" className="btn btn-secondary btn-sm" onClick={again}>
              Ask again
            </button>
          </span>
        </div>
      )}
      {v.weakening && (
        <p className="note st-weak">
          <b>This makes Haecceity less careful. </b>
          If you did not ask for this, choose <b>{no}</b>.
        </p>
      )}
      {single ? (
        <div className="st-change">
          {single.before != null && (
            <>
              <p className="cat-dest-k">Now</p>
              <p className="st-before">{visible(single.before)}</p>
            </>
          )}
          <p className="cat-dest-k">{single.before != null ? "After" : "New"}</p>
          <p className="st-after">{visible(single.after)}</p>
        </div>
      ) : (
        v.lines.map((l, i) =>
          l.mono ? (
            <div className="st-mono" key={i}>
              <p className="cat-dest-k">{visible(l.label)}</p>
              {l.before != null && <p className="st-before">{visible(l.before)}</p>}
              <pre className="st-mono-v">{visible(l.after)}</pre>
            </div>
          ) : (
            <dl className="facts cat-facts" key={i}>
              <dt>{visible(l.label)}</dt>
              <dd>{l.before != null ? `${visible(l.before)} → ${visible(l.after)}` : visible(l.after)}</dd>
            </dl>
          ),
        )
      )}
      {v.means.length > 0 && (
        <>
          <h3>What it means</h3>
          <ul className="st-means">
            {v.means.map((m, i) => (
              <li key={i}>{visible(m)}</li>
            ))}
          </ul>
        </>
      )}
      <details className="how st-how">
        <summary>Details</summary>
        <dl className="facts">
          {p.rows.length > 0 && (
            <>
              <dt>Setting</dt>
              <dd>{p.rows.map((r) => visible(r.key)).join(", ")}</dd>
            </>
          )}
          {/* A server goes to the server list, not to this file (T85-009). */}
          {file && p.rows[0]?.path[0] !== "mcp" && (
            <>
              <dt>Saved in</dt>
              <dd>{visible(file)}</dd>
            </>
          )}
          <dt>Confirmation</dt>
          <dd>{`${visible(v.id.slice(0, 6))} · expires in 2 minutes`}</dd>
        </dl>
      </details>
      <p className="end-rule" ref={end}>
        End of what changes
      </p>
      <div className="detail-actions">
        <button type="button" className="btn btn-ghost" ref={cancel} onClick={cancelPending}>
          {no}
        </button>
        <span className="grow" />
        <Gated gate={gate} className={`btn ${v.weakening ? "btn-danger" : "btn-primary"}`} describedBy="st-conf-why" blocked={!!refused || !!p.sending} onAct={() => void confirmPending(ctx)}>
          {yes}
        </Gated>
      </div>
      <p className="reason cat-reason" id="st-conf-why" role="status">
        {reason}
      </p>
    </div>
  );
}
