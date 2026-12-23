// The board (KNOWLEDGE-CORE-2 §7, §10.3): five lanes with their counts, the cards with their chips (`maybe N` dashed,
// `stalled`, `pinned by …`, `PR #88`), the Unplanned rail per repository. Dragging a card to a lane, or "Move to" on
// the card, sends `/card pin <n> <lane>`: a person's own gesture only (the drop's and the click's `isTrusted`). A card
// opens in place to its history and what it connects to (Show in map).
import { useState, type DragEvent, type ReactNode } from "react";
import { trustedOk } from "../../dialogs/gesture";
import { visible } from "../../text/visible";
import { age, cardRef, LANE_NAME, LANES, login, pinArgs, repoLabel, statusBy, at, type Board as BoardData, type BoardCard, type Lane, type Role } from "./data";
import { showTeam } from "./state";
import { PersonLink } from "./Team";
import { useAct } from "./useAct";
import { BoardCameFrom } from "../knowledge/Chat";
import { openSheet } from "../../dialogs/ChatSheets";
import { W } from "../knowledge/chats";

export function Board({ board, error, role, reload }: { board: BoardData | null; error: string | null; role: Role; reload: () => void }) {
  const pin = useAct(reload);
  const [over, setOver] = useState<Lane | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const canPin = role === "lead" || role === "member";
  if (!board)
    return (
      <p className="page-error" role="alert">
        {visible(error ?? "The board did not answer.")}
      </p>
    );
  const cards = board.lanes.flatMap((l) => l.cards);
  const drop = (lane: Lane) => (e: DragEvent<HTMLElement>) => {
    e.preventDefault();
    setOver(null);
    const key = e.dataTransfer.getData("text/x-hae-card");
    const c = cards.find((x) => x.key === key);
    const args = c && c.lane !== lane ? pinArgs(c, lane) : null;
    if (args && trustedOk(e.nativeEvent)) pin.act(e.nativeEvent, "card", args, `${cardRef(c!)} pinned to ${LANE_NAME[lane]}.`);
  };
  const total = cards.length;
  return (
    <div className="board-wrap">
      <p className="team-lede">
        {board.repository ? visible(repoLabel(board.repository)) : "Every repository in the team's scope"} · {total === 1 ? "1 card" : `${total} cards`}
        {board.cached_age !== null ? ` · forge data cached ${age(board.cached_age)} ago` : ""}
        {canPin ? " · drag a card to pin its lane" : ""}
        {canPin && (
          <>
            {" "}
            <button type="button" className="btn btn-ghost btn-sm" onClick={() => openSheet({ kind: "card", note: null, done: reload })}>
              {W.newCard}
            </button>
          </>
        )}
      </p>
      <div className="team-live visually-hidden" aria-live="polite">
        {pin.said}
      </div>
      {pin.error && (
        <p className="page-error" role="alert">
          {visible(pin.error)}
        </p>
      )}
      <div className="board">
        {board.lanes.map((l) => (
          <section
            key={l.lane}
            className="lane"
            aria-labelledby={`lane-${l.lane}`}
            data-over={over === l.lane ? "" : undefined}
            onDragOver={(e) => {
              if (!canPin || !e.dataTransfer.types.includes("text/x-hae-card")) return;
              e.preventDefault();
              setOver(l.lane);
            }}
            onDragLeave={() => setOver((o) => (o === l.lane ? null : o))}
            onDrop={drop(l.lane)}
          >
            <h3 className="lane-head" id={`lane-${l.lane}`}>
              {LANE_NAME[l.lane]} <span className="lane-count">{l.cards.length}</span>
            </h3>
            <ul className="lane-cards">
              {l.cards.map((c) => (
                <Card
                  key={c.key}
                  c={c}
                  open={open === c.key}
                  toggle={() => setOpen(open === c.key ? null : c.key)}
                  canPin={canPin && pinArgs(c, c.lane) !== null}
                  pin={pin.act}
                  busy={pin.busy}
                  from={<BoardCameFrom came={c.came_from} />}
                />
              ))}
            </ul>
          </section>
        ))}
      </div>
      {board.unplanned.length > 0 && (
        <section className="unplanned" aria-labelledby="unplanned-head">
          <h3 id="unplanned-head" className="team-sub">
            Unplanned
          </h3>
          <p className="team-lede">Sessions with no card. They count until someone links them, in triage or with /card.</p>
          {board.unplanned.map((u) => (
            <div key={u.repository} className="unplanned-repo">
              <h4 className="mono">
                {visible(repoLabel(u.repository))} · {u.sessions.length}
              </h4>
              <ul className="team-rows">
                {u.sessions.map((s) => (
                  <li key={s.key} className="team-row">
                    <span className="row-main">{visible(s.title)}</span>
                    <span className="row-meta">
                      <PersonLink acct={s.author} /> · {visible(s.day)}
                      {s.branch ? (
                        <>
                          {" · "}
                          <span className="mono">{visible(s.branch)}</span>
                        </>
                      ) : null}
                    </span>
                  </li>
                ))}
              </ul>
            </div>
          ))}
        </section>
      )}
    </div>
  );
}

function Card({
  c,
  open,
  toggle,
  canPin,
  pin,
  busy,
  from,
}: {
  c: BoardCard;
  open: boolean;
  toggle: () => void;
  canPin: boolean;
  pin: (e: Event, name: string, args: string, done?: string) => boolean;
  busy: boolean;
  from?: ReactNode;
}) {
  const [to, setTo] = useState<Lane>(c.lane);
  const pinnedBy = c.status_by.startsWith("pin:") ? login(c.status_by.slice(4)) : null;
  const id = `card-${c.key.replace(/[^a-zA-Z0-9]/g, "-")}`;
  return (
    <li
      className="tcard"
      draggable={canPin}
      data-key={c.key}
      onDragStart={(e) => {
        e.dataTransfer.setData("text/x-hae-card", c.key);
        e.dataTransfer.effectAllowed = "move";
      }}
    >
      <button type="button" className="tcard-title" aria-expanded={open} aria-controls={id} onClick={toggle}>
        <span className="tcard-ref mono">{c.is_pull ? `PR ${cardRef(c)}` : cardRef(c)}</span> {visible(c.title)}
      </button>
      <div className="tcard-chips">
        {c.maybe > 0 && <span className="chip chip-maybe">maybe {c.maybe}</span>}
        {c.stalled && <span className="chip chip-warn">stalled</span>}
        {pinnedBy && <span className="chip">pinned by {visible(pinnedBy)}</span>}
        {c.pinned_open && <span className="chip">done by a pin, still open</span>}
        {c.pull_requests.map((n) => (
          <span key={n} className="chip">
            PR #{n}
          </span>
        ))}
        {c.sessions > 0 && <span className="chip">{c.sessions === 1 ? "1 session" : `${c.sessions} sessions`}</span>}
      </div>
      {from}
      {c.assignees.length > 0 && <div className="tcard-meta">{c.assignees.map((a) => visible(a)).join(", ")}</div>}
      {open && (
        <div className="tcard-more" id={id}>
          <p className="tcard-meta">
            {c.state === "closed" ? "Closed on the forge" : "Open on the forge"} · {visible(statusBy(c.status_by))}
            {c.since !== null ? ` · in ${LANE_NAME[c.lane]} since ${at(c.since)}` : ""}
            {c.iteration ? ` · ${visible(c.iteration)}` : ""}
          </p>
          {c.labels.length > 0 && <p className="tcard-meta">Labels: {c.labels.map((l) => visible(l)).join(", ")}</p>}
          {c.url && <p className="tcard-meta mono">{visible(c.url)}</p>}
          {c.history.length > 0 && (
            <ol className="tcard-history" aria-label="Lane history">
              {c.history.map((h, i) => (
                <li key={i}>
                  {LANE_NAME[h.lane]} · {visible(h.cause)} · {at(h.at)}
                </li>
              ))}
            </ol>
          )}
          <div className="tcard-acts">
            <button type="button" className="btn btn-ghost btn-sm" onClick={() => showTeam("map", { node: c.key })}>
              Show in map
            </button>
            {canPin && (
              <form className="tcard-move" onSubmit={(e) => e.preventDefault()}>
                <label>
                  <span className="visually-hidden">Move {cardRef(c)} to</span>
                  <select value={to} onChange={(e) => setTo(e.target.value as Lane)}>
                    {LANES.map((l) => (
                      <option key={l} value={l}>
                        {LANE_NAME[l]}
                      </option>
                    ))}
                  </select>
                </label>
                <button
                  type="submit"
                  onClick={(e) => {
                    const args = to !== c.lane ? pinArgs(c, to) : null;
                    if (args) pin(e.nativeEvent, "card", args, `${cardRef(c)} pinned to ${LANE_NAME[to]}.`);
                  }}
                  className="btn btn-secondary btn-sm"
                  disabled={busy || to === c.lane}
                >
                  Pin
                </button>
              </form>
            )}
          </div>
        </div>
      )}
    </li>
  );
}
