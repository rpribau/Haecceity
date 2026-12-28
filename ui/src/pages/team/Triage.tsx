// Triage (KNOWLEDGE-CORE-2 §6.3, §10.3): sessions grouped by repository and branch, the top proposal with its reasons,
// one click to confirm (every session of the branch), one to pick another card, one for "no card"; the proposer's
// accuracy line. Who may confirm is the engine's rule: a refusal is shown in its words.
import { useState } from "react";
import { visible } from "../../text/visible";
import { at, percent, repoLabel, triageConfirm, triageNone, type Board, type Triage as TriageData, type TriageGroup } from "./data";
import { PersonLink } from "./Team";
import { useAct } from "./useAct";

export function Triage({ triage, board, error, reload }: { triage: TriageData | null; board: Board | null; error: string | null; reload: () => void }) {
  const act = useAct(reload);
  if (!triage)
    return (
      <p className="page-error" role="alert">
        {visible(error ?? "Triage did not answer.")}
      </p>
    );
  const ev = triage.evaluation;
  return (
    <div className="triage">
      <p className="team-lede">
        {triage.scope === "team"
          ? "Every member's sessions the proposer could not link for certain."
          : "Your sessions the proposer could not link for certain."}{" "}
        Confirming a branch links every session on it, signed by you.
      </p>
      {ev && (
        <p className={`team-accuracy${ev.dropped ? " tone-attn" : ""}`}>
          Right first {percent(ev.top1)}, in the top three {percent(ev.top3)} of {ev.links} known links ({at(ev.at)}).
          {ev.dropped ? " More than 15 points below the last run." : ""}
        </p>
      )}
      <div className="team-live visually-hidden" aria-live="polite">
        {act.said}
      </div>
      {act.busy && (
        <p className="row-meta" role="status">
          Working…
        </p>
      )}
      {act.error && (
        <p className="page-error" role="alert">
          {visible(act.error)}
        </p>
      )}
      {triage.groups.length === 0 ? (
        <p className="empty-line">Nothing to triage.</p>
      ) : (
        <ul className="triage-groups">
          {triage.groups.map((g) => (
            <Group key={`${g.repository}@${g.branch ?? ""}`} g={g} board={board} act={act.act} busy={act.busy} />
          ))}
        </ul>
      )}
    </div>
  );
}

function Group({
  g,
  board,
  act,
  busy,
}: {
  g: TriageGroup;
  board: Board | null;
  act: (e: Event, name: string, args: string, done?: string) => boolean;
  busy: boolean;
}) {
  const [other, setOther] = useState(false);
  const top = g.proposals[0];
  const where = `${repoLabel(g.repository)}${g.branch ? ` @ ${g.branch}` : ""}`;
  // "Another card": the other proposals, then the board's open cards of this repository.
  const choices = [
    ...g.proposals.slice(1).map((p) => ({ key: p.card, title: p.title })),
    ...(board?.lanes ?? [])
      .flatMap((l) => l.cards)
      .filter((c) => c.repository === g.repository && c.state === "open" && c.key !== top?.card)
      .map((c) => ({ key: c.key, title: c.title })),
  ].filter((c, i, a) => a.findIndex((x) => x.key === c.key) === i);
  const [pick, setPick] = useState(choices[0]?.key ?? "");
  const n = g.sessions.length;
  return (
    <li className="triage-group">
      <h3 className="team-sub mono">{visible(where)}</h3>
      <ul className="team-rows">
        {g.sessions.map((s) => (
          <li key={s.key} className="team-row">
            <span className="row-main">{visible(s.title)}</span>
            <span className="row-meta">
              <PersonLink acct={s.author} /> · {visible(s.day)}
            </span>
          </li>
        ))}
      </ul>
      {top ? (
        <div className="proposal">
          <p className="proposal-head">
            Maybe <b>{visible(top.title)}</b> <span className="row-meta">{percent(top.share)} of the vote</span>
          </p>
          {top.reasons.length > 0 && (
            <ul className="proposal-reasons" aria-label="Why">
              {top.reasons.map((r, i) => (
                <li key={i}>{visible(r)}</li>
              ))}
            </ul>
          )}
        </div>
      ) : (
        <p className="row-meta">No card scored above the floor.</p>
      )}
      <div className="triage-acts">
        {top && (
          <button
            type="button"
            className="btn btn-secondary btn-sm"
            disabled={busy}
            onClick={(e) =>
              act(e.nativeEvent, "team", triageConfirm(g, top.card), `Linked ${n === 1 ? "1 session" : `${n} sessions`} to ${visible(top.title)}.`)
            }
          >
            Confirm
          </button>
        )}
        <button type="button" className="btn btn-secondary btn-sm" aria-expanded={other} disabled={!choices.length} onClick={() => setOther((v) => !v)}>
          Another card…
        </button>
        <button
          type="button"
          className="btn btn-ghost btn-sm"
          disabled={busy}
          onClick={(e) => act(e.nativeEvent, "team", triageNone(g), `Marked ${visible(where)} as no card.`)}
        >
          No card
        </button>
      </div>
      {other && choices.length > 0 && (
        <form className="triage-other" onSubmit={(e) => e.preventDefault()}>
          <label>
            Card{" "}
            <select value={pick} onChange={(e) => setPick(e.target.value)}>
              {choices.map((c) => (
                <option key={c.key} value={c.key}>
                  {visible(c.title)}
                </option>
              ))}
            </select>
          </label>
          <button
            type="submit"
            onClick={(e) => {
              if (pick) act(e.nativeEvent, "team", triageConfirm(g, pick), "Linked to the card you chose.");
            }}
            className="btn btn-secondary btn-sm"
            disabled={busy}
          >
            Link
          </button>
        </form>
      )}
    </li>
  );
}
