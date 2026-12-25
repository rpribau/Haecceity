// "Asks, in the page" (SETTINGS-UI.md §9.5, the approved mock's two questions of Knowledge and chats): the generic
// control of a row, with a plain question of the page before its `settings/set` when a change has a consequence worth
// reading. Not a security class: the host still classes the change and may still draw its own confirmation. The
// question's Yes takes the person's own gesture again (`change` checks it). Owner: ST6r.
import { useState } from "react";
import type { JsonValue } from "../../../gen";
import { trustedOk } from "../../../dialogs/gesture";
import { Control, Fact } from "../controls";
import { wordsFor } from "../Row";
import { change, notes } from "../save";
import type { RowControlProps } from "../sections";
import "./ask.css";

export interface Question {
  title: string;
  text: string;
  yes: string;
  no: string;
}

/** A row control that asks `question(before, next)` first (null: no question), and adds `after` to the saved note.
 * `first`: the number the generic control proposes when a person leaves the zero word ("After" on "Keep"); the
 * control's own is the built-in value or 1, and one day is no place to start emptying chats. */
export function asking(question: (before: JsonValue, next: JsonValue | undefined) => Question | null, after?: string, first?: number) {
  return function AskingControl({ section, row, host, env, blocked }: RowControlProps) {
    const [asked, setAsked] = useState<{ q: Question; value: JsonValue | undefined } | null>(null);
    const [round, setRound] = useState(0); // a cancelled question puts the control back as it was
    if (!host) return null;
    if (host.class === "never" || host.origin === "imported" || host.origin === "plugin") return <Fact row={host} def={row} env={env} />;
    const save = (value: JsonValue | undefined, e: { isTrusted: boolean }) => {
      setAsked(null);
      void change([{ row: host, ...(value === undefined ? {} : { value }) }], e, { from: section, ...wordsFor(env) }).then((r) => {
        if (r === "saved" && after) notes.setState((n) => (n[host.key] ? { ...n, [host.key]: { ...n[host.key]!, text: `${n[host.key]!.text} ${after}` } } : n));
      });
    };
    const refuse = (text: string) => notes.setState((n) => ({ ...n, [host.key]: { kind: "refused", text } }));
    const onChange = (value: JsonValue | undefined, e: { isTrusted: boolean }) => {
      if (!trustedOk(e)) return refuse("Not saved: only a click or a key of yours changes a setting.");
      const q = question(host.value, value === undefined ? host.default : value);
      if (q) setAsked({ q, value });
      else save(value, e);
    };
    const cancel = () => {
      setAsked(null);
      setRound(round + 1);
    };
    return (
      <>
        <Control key={round} row={first === undefined ? host : { ...host, default: first }} def={row} env={env} blocked={blocked} onChange={onChange} onRefuse={refuse} />
        {asked && (
          <div className="st-ask" role="group" aria-label={asked.q.title}>
            <p>
              <b>{asked.q.title}</b> {asked.q.text}
            </p>
            <div className="detail-actions">
              <button type="button" className="btn btn-ghost btn-sm" onClick={cancel}>
                {asked.q.no}
              </button>
              <button type="button" className="btn btn-primary btn-sm" disabled={!!blocked} onClick={(e) => save(asked.value, e.nativeEvent)}>
                {asked.q.yes}
              </button>
            </div>
          </div>
        )}
      </>
    );
  };
}
