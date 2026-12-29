// The board (KNOWLEDGE-CORE-2 §7, §10.3): five lanes with their counts, the cards with their chips (`maybe N` dashed,
// `stalled`, `pinned by …`, `PR #88`), the Unplanned rail per repository. Dragging a card to a lane, or "Move to" on
// the card, sends `/card pin <n> <lane>`: a person's own gesture only (the drop's and the click's `isTrusted`). A card
// opens in place to its history and what it connects to (Show in map). "Unpin" takes back the person's own pin, and a
// lead's any (`/card unpin`, T96-004): the card moves by itself again.
import { useState, type DragEvent, type ReactNode } from "react";
import { app } from "../../state/app";
import { refusalText } from "../../state/dialogs";
import { useStore } from "../../state/store";
import { visible } from "../../text/visible";
import { inApp } from "../../wire/app";
import { age, cardRef, LANE_NAME, LANES, login, pinArgs, pinner, repoLabel, statusBy, at, type Board as BoardData, type BoardCard, type Lane, type Role } from "./data";
import { exportBoard, showTeam } from "./state";
import { PersonLink } from "./Team";
import { useAct } from "./useAct";
import { BoardCameFrom } from "../knowledge/Chat";
import { openSheet } from "../../dialogs/ChatSheets";
import { W } from "../knowledge/chats";

/** Beside a button that writes, in a window that was opened to look. */
const LOOK_ONLY = "this tab may not write";
/** The desktop app's window refuses every download (DESKTOP-APP.md S4 to S8). */
const NO_FILES = "This window saves no files. Run hae team export in a terminal.";

export function Board({
  board,
  error,
  role,
  me = null,
  reload,
}: {
  board: BoardData | null;
  error: string | null;
  role: Role;
  /** This person's account (`acct:…`). */
  me?: string | null;
  reload: () => Promise<void> | void;
}) {
  const pin = useAct(reload);
  // T93-002: lanes drawn ahead of the engine, until the board is read again (or the pin refused).
  const [moving, setMoving] = useState<Record<string, Lane>>({});
  const [over, setOver] = useState<Lane | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const canPin = role === "lead" || role === "member";
  // Only a window that may write saves a file (as PG1 and PG2: the host said so in `initialize`).
  const may = useStore(app, (s) => !!s.attach);
  const no = !may ? LOOK_ONLY : inApp ? NO_FILES : null;
  const [saved, setSaved] = useState<{ said?: string; error?: string }>({});
  const [saving, setSaving] = useState(false);
  if (!board)
    return (
      <p className="page-error" role="alert">
        {visible(error ?? "The board did not answer.")}
      </p>
    );
  const cards = board.lanes.flatMap((l) => l.cards).map((c) => (moving[c.key] ? { ...c, lane: moving[c.key]! } : c));
  const lanes = board.lanes.map((l) => ({ lane: l.lane, cards: cards.filter((c) => c.lane === l.lane) }));
  const everywhere = board.repository === null;
  const named = (c: BoardCard) => (c.number === null ? visible(c.title) : cardRef(c, everywhere));
  const unpin = (gesture: Event, c: BoardCard) => void pin.act(gesture, "card", `unpin ${c.key}`, `${named(c)} unpinned.`);
  const move = (gesture: Event, c: BoardCard, lane: Lane) => {
    const args = c.lane !== lane ? pinArgs(c, lane) : null;
    const settled = () =>
      setMoving((m) => {
        if (m[c.key] !== lane) return m;
        const { [c.key]: _, ...rest } = m;
        return rest;
      });
    if (args && pin.act(gesture, "card", args, `${named(c)} pinned to ${LANE_NAME[lane]}.`, settled))
      setMoving((m) => ({ ...m, [c.key]: lane }));
  };
  const drop = (lane: Lane) => (e: DragEvent<HTMLElement>) => {
    e.preventDefault();
    setOver(null);
    const key = e.dataTransfer.getData("text/x-hae-card");
    const c = cards.find((x) => x.key === key);
    if (c) move(e.nativeEvent, c, lane);
  };
  const total = cards.length;
  const count = total === 1 ? "1 card" : `${total} cards`;
  const save = () => {
    if (saving) return;
    setSaving(true);
    setSaved({});
    const read = board.cached_age === null ? "the forge was never read" : `the forge was read ${age(board.cached_age)} ago`;
    exportBoard(board.repository)
      .then(
        (name) => setSaved({ said: `wrote ${name} (${count} in ${lanes.length} lanes; ${read})` }),
        (e) => setSaved({ error: refusalText(e) }),
      )
      .finally(() => setSaving(false));
  };
  return (
    <div className="board-wrap">
      <p className="team-lede">
        {board.repository ? visible(repoLabel(board.repository)) : "Every repository in the team's scope"} · {count}
        {board.cached_age !== null ? ` · forge data cached ${age(board.cached_age)} ago` : ""}
        {canPin ? " · drag a card to pin its lane" : ""}
        {canPin && (
          <>
            {" "}
            <button type="button" className="btn btn-ghost btn-sm" onClick={() => openSheet({ kind: "card", note: null, done: reload })}>
              {W.newCard}
            </button>
          </>
        )}{" "}
        <button type="button" className="btn btn-ghost btn-sm" disabled={no !== null} title={no ?? undefined} aria-busy={saving || undefined} onClick={save}>
          Export the board…
        </button>
      </p>
      {no && <p className="row-meta">{no}</p>}
      {saved.said && (
        <p className="board-saved" role="status">
          {visible(saved.said)}
        </p>
      )}
      {saved.error && (
        <p className="page-error" role="alert">
          {visible(saved.error)}
        </p>
      )}
      <div className="team-live visually-hidden" aria-live="polite">
        {pin.said}
      </div>
      {pin.busy && (
        <p className="row-meta" role="status">
          Working…
        </p>
      )}
      {pin.error && (
        <p className="page-error" role="alert">
          {visible(pin.error)}
        </p>
      )}
      <div className="board">
        {lanes.map((l) => (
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
                  everywhere={everywhere}
                  move={move}
                  unpin={pinner(c) && (role === "lead" || (canPin && pinner(c) === me)) ? unpin : null}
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
  everywhere,
  move,
  unpin,
  busy,
  from,
}: {
  c: BoardCard;
  open: boolean;
  toggle: () => void;
  canPin: boolean;
  everywhere: boolean;
  move: (gesture: Event, c: BoardCard, lane: Lane) => void;
  unpin: ((gesture: Event, c: BoardCard) => void) | null;
  busy: boolean;
  from?: ReactNode;
}) {
  const [to, setTo] = useState<Lane>(c.lane);
  const pin = pinner(c);
  const pinnedBy = pin && login(pin);
  const ref = cardRef(c, everywhere);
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
        <span className="tcard-ref mono">{c.is_pull ? `PR ${ref}` : ref}</span> {visible(c.title)}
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
            {c.state === "closed" ? "Closed" : "Open"} {c.number === null ? "in the team repository" : "on the forge"} · {visible(statusBy(c.status_by))}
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
            {unpin && (
              <button type="button" className="btn btn-ghost btn-sm" disabled={busy} onClick={(e) => unpin(e.nativeEvent, c)}>
                Unpin
              </button>
            )}
            {canPin && (
              <form className="tcard-move" onSubmit={(e) => e.preventDefault()}>
                <label>
                  <span className="visually-hidden">Move {c.number === null ? visible(c.title) : ref} to</span>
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
                  onClick={(e) => move(e.nativeEvent, c, to)}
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
