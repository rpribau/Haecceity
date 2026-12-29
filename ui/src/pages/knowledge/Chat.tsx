// A chat's place in the explorer (CHATS-IN-ONTOLOGY.md §4.3, §5, §7; CH5, ported from the CH0 mock
// docs/design/ui-mock-3/chats.html): a chat's inspector (what came out of it, its turns, Forget), the Made in block on
// a file, a symbol, a commit and a card, Came from on a card, a note's own view, Keep on what the model named, and a
// turn read in full in the source panel. Everything is the engine's answer; every title, prompt, answer, note and
// name is hostile text, drawn through `visible` as text. The writing gestures open the sheets of dialogs/ChatSheets.
import "../chats.css";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { openSheet } from "../../dialogs/ChatSheets";
import { trustedOk } from "../../dialogs/gesture";
import { refusalText } from "../../state/dialogs";
import { slot, useStore } from "../../state/store";
import { visible, visibleLines } from "../../text/visible";
import { chatCommand, dayText, howWord, loginOf, parseMade, parseNotes, parseSharing, parseShownTurn, turnText, W, wordOf, type CameFrom, type Made, type ChatRecord, type NoteRow, type Sharing, type ShownTurn } from "./chats";
import { Icon } from "../../icons/Icon";
import { useAct } from "../team/useAct";
import { count, type Group, type Ref } from "./data";
import type { ExplorerApi } from "./Explorer";

const turnOf = (key: string) => Number(key.split("/").pop()) || 0;
const sessionOfTurn = (key: string) => key.replace(/^turn:/, "").replace(/\/\d+$/, "");
export const noteId = (key: string) => key.replace(/^mem:note\//, "");
export const isNote = (key: string) => key.startsWith("mem:note/");
const TURNS_SHOWN = 8;

/** Nodes of the groups with this relation and direction whose kind is `kind`, and their store total. */
function members(groups: Group[], relation: string, outgoing: boolean, kind: string): { nodes: Ref[]; total: number } {
  const gs = groups.filter((g) => g.relation === relation && g.outgoing === outgoing);
  const nodes = gs.flatMap((g) => g.nodes).filter((r) => r.kind === kind);
  const exact = gs.filter((g) => g.kind === kind || g.nodes.every((r) => r.kind === kind));
  return { nodes, total: Math.max(nodes.length, exact.reduce((n, g) => n + g.total, 0)) };
}

/** `/team`'s sharing level, read once per view (no team, or a build without one: off). */
export function useSharing(): Sharing {
  const [s, set] = useState<Sharing>({ team: false, level: "off", excerpts: false });
  useEffect(() => {
    let live = true;
    chatCommand("team").then(
      (r) => live && set(parseSharing(r.data)),
      () => {},
    );
    return () => {
      live = false;
    };
  }, []);
  return s;
}

/** This project's notes (`/note`), read once per view; the open chat's unkept suggestions with them. */
export function useNotes(): { notes: NoteRow[]; suggestions: string[] } {
  const [n, set] = useState<{ notes: NoteRow[]; suggestions: string[] }>({ notes: [], suggestions: [] });
  useEffect(() => {
    let live = true;
    chatCommand("note").then(
      (r) => live && set(parseNotes(r.data)),
      () => {},
    );
    return () => {
      live = false;
    };
  }, []);
  return n;
}

export function HowChip({ how }: { how: string }) {
  return <span className={`chip ch-how ch-${how}`}>{howWord(how)}</span>;
}

function Sec({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="sec" aria-label={title}>
      <h3>{title}</h3>
      {children}
    </section>
  );
}

function Row({ dot, title, meta, mono, onClick }: { dot: string; title: ReactNode; meta?: ReactNode; mono?: boolean; onClick: () => void }) {
  return (
    <button type="button" className="ch-row" onClick={onClick}>
      <span className={`dot p-${dot}`} aria-hidden="true" />
      <span className={`ch-row-t${mono ? " mono" : ""}`}>{title}</span>
      {meta && <span className="ch-row-m">{meta}</span>}
    </button>
  );
}

function Ref_({ api, r, dot, kind }: { api: ExplorerApi; r: Ref; dot: string; kind: string }) {
  return (
    <button type="button" className="ref" onClick={() => (api.tree.add(r), api.select(r.key))}>
      <span className={`dot p-${dot}`} aria-hidden="true" />
      <span className="rl">{visible(r.display ?? r.label)}</span>
      <span className="rk">{kind}</span>
    </button>
  );
}

/** Whether the chat's work record is with the team, as the engine says it, with Publish when that is what it waits for. */
function RecordLine({ api, id, record }: { api: ExplorerApi; id: string; record: ChatRecord }) {
  const publish = useAct(api.reload);
  return (
    <div className="ch-record">
      <p role="status">
        {record.state === "published" && <Icon name="check" className="icon-sm" />}
        <span>{publish.busy ? W.publishing : record.state === "published" ? W.recordPublished(record.day) : record.state === "waiting" ? W.recordWaiting : W.recordNone}</span>
      </p>
      {record.publish && (
        <button type="button" className="btn btn-secondary btn-sm" disabled={publish.busy} onClick={(e) => publish.act(e.nativeEvent, "team", `publish ${id}`)}>
          {W.publish}
        </button>
      )}
      {publish.error && (
        <p className="page-error" role="alert">
          {visible(publish.error)}
        </p>
      )}
    </div>
  );
}

/** A chat's place (§4.3): "what came out of it" first, then its turns; Open chat; Forget this chat…. */
export function ChatPlace({ api, k }: { api: ExplorerApi; k: string }) {
  const t = api.tree.get(k);
  const [shown, setShown] = useState(TURNS_SHOWN);
  const open = useStore(slot, (s) => s.sessionId);
  const id = k.replace(/^ses:/, "");
  const notes = useNotes();
  if (!t) return null;
  const o = t.opened;
  const g = o?.groups ?? [];
  const turns = members(g, "contains", true, "turn");
  const files = members(g, "touches", true, "file");
  const symbols = members(g, "touches", true, "symbol");
  const mcp = members(g, "ran", true, "mcp_server");
  const pages = members(g, "touches", true, "web_page");
  const kids = members(g, "contains", true, "session");
  const verdicts = members(g, "contains", true, "verdict");
  const noteRefs = members(g, "records", false, "memory_entry");
  const cards = members(g, "links", true, "card");
  const commits = o?.commits ?? [];
  const lines = new Map(o?.changed.map((c) => [`file:${c.path}`, c.ranges]));
  const sortedTurns = [...turns.nodes].sort((a, b) => turnOf(a.key) - turnOf(b.key));
  const total = Math.max(turns.total, sortedTurns.length);
  const isOpen = open === id;
  const waiting = isOpen ? notes.suggestions : [];
  const node = t.node;
  return (
    <>
      <header>
        <div className="kind">
          {W.Chat} · {total === 1 ? "1 turn" : `${count(total)} turns`}
        </div>
        <h2>{api.name(k)}</h2>
        <div className="path mono">
          {node?.observed_at ? `${new Date(node.observed_at * 1000).toISOString().slice(0, 10)} · ` : ""}
          {visible(k)}
        </div>
      </header>
      {t.record && <RecordLine key={k} api={api} id={id} record={t.record} />}
      <div className="prov p-conv">
        <div className="pv-head">{W.observed}</div>
        {verdicts.nodes[0] && <p className="ch-verdict">{visible(verdicts.nodes[0].display ?? verdicts.nodes[0].label)}</p>}
        <button type="button" className="ev" onClick={() => api.openSession(id)}>
          <span>{W.wholeChat(total)}</span>
          <span className="go">{W.openChat}</span>
        </button>
      </div>
      {t.shared && t.shared.length > 0 && <p className="ch-plain">{W.shared(t.shared.length)}</p>}
      <h3 className="ch-what">{W.whatCameOut}</h3>
      <Sec title={W.changed(files.total)}>
        {files.nodes.length ? (
          <>
            {files.nodes.map((r) => {
              const at = lines.get(r.key);
              return (
                <Row
                  key={r.key}
                  dot="files"
                  mono
                  title={visible(r.evidence.path ?? r.display ?? r.label) + (at?.length ? ` · ${W.ranges(at)}` : "")}
                  onClick={() => (api.tree.add(r), api.select(r.key))}
                />
              );
            })}
            <p className="fine">{W.changedFine}</p>
          </>
        ) : (
          <p className="fine">{W.changedNone}</p>
        )}
      </Sec>
      {symbols.nodes.length > 0 && (
        <Sec title={W.symbols}>
          {symbols.nodes.map((r) => (
            <Ref_ key={r.key} api={api} r={r} dot="files" kind="symbol" />
          ))}
        </Sec>
      )}
      <Sec title={W.commits}>
        {commits.length ? (
          commits.map((c) => (
            <Row
              key={c.commit.key}
              dot="git"
              title={visible(c.commit.display ?? c.commit.label)}
              meta={
                c.partly ? (
                  W.partlyLine(c.partly)
                ) : (
                  <>
                    <HowChip how={c.how} />
                    {c.how === "probable" ? ` · ${W.probableFine}` : ""}
                  </>
                )
              }
              onClick={() => (api.tree.add(c.commit), api.select(c.commit.key))}
            />
          ))
        ) : (
          <p className="fine">{files.total ? W.commitsNone : W.changedNone}</p>
        )}
      </Sec>
      {cards.nodes.length > 0 && (
        <Sec title={W.cards}>
          {cards.nodes.map((r) => (
            <Ref_ key={r.key} api={api} r={r} dot="files" kind="card" />
          ))}
        </Sec>
      )}
      {(mcp.nodes.length > 0 || pages.nodes.length > 0) && (
        <Sec title={W.used}>
          {mcp.nodes.map((r) => (
            <Ref_ key={r.key} api={api} r={r} dot="conv" kind="MCP server" />
          ))}
          {pages.nodes.map((r) => (
            <Ref_ key={r.key} api={api} r={r} dot="conv" kind="page read" />
          ))}
        </Sec>
      )}
      {kids.nodes.length > 0 && (
        <Sec title={W.subagents}>
          {kids.nodes.map((r) => (
            <Ref_ key={r.key} api={api} r={r} dot="conv" kind={W.chat} />
          ))}
        </Sec>
      )}
      <Sec title={W.Notes}>
        {noteRefs.nodes.map((r) => (
          <Row key={r.key} dot="you" title={visible(r.display ?? r.label)} meta={r.evidence.turn !== null ? `turn ${r.evidence.turn}` : undefined} onClick={() => (api.tree.add(r), api.select(r.key))} />
        ))}
        {!noteRefs.nodes.length && !waiting.length && <p className="fine">{W.notesNone}</p>}
        {waiting.length > 0 && (
          <div className="ch-sugg">
            <p className="ch-sugg-h">
              {W.suggestions(waiting.length)}
              <span className="fine">{W.suggestionsFine}</span>
            </p>
            {waiting.map((key) => (
              <div key={key} className="ch-sugg-r">
                <button type="button" className="ref" onClick={() => api.select(key)}>
                  <span className="dot p-model" aria-hidden="true" />
                  <span className="rl ch-model">{visible(api.name(key))}</span>
                </button>
                <button type="button" className="btn btn-ghost btn-sm" onClick={() => openSheet({ kind: "keep", key, done: api.reload })}>
                  {W.keepAs}
                </button>
              </div>
            ))}
          </div>
        )}
      </Sec>
      <Sec title={W.turns(total)}>
        <ol className="ch-turns">
          {sortedTurns.slice(0, shown).map((r) => (
            <li key={r.key}>
              <button type="button" className="ch-turn" onClick={() => api.openTurn(id, turnOf(r.key), total)}>
                <span className="ch-turn-n">{turnOf(r.key)}</span>
                <span className="ch-turn-t">{visible(r.display ?? r.label)}</span>
              </button>
            </li>
          ))}
        </ol>
        {sortedTurns.length > shown && (
          <p className="fine conn-more">
            {count(sortedTurns.length - shown)} more.{" "}
            <button type="button" className="link-btn" onClick={() => setShown((n) => n + 32)}>
              Show {count(Math.min(32, sortedTurns.length - shown))} more
            </button>
          </p>
        )}
      </Sec>
      <div className="ins-acts">
        {total > 0 && (
          <button type="button" className="btn btn-secondary btn-sm" onClick={() => api.openTurn(id, turnOf(sortedTurns[0]?.key ?? "") || 1, total)}>
            {W.readTurn(turnOf(sortedTurns[0]?.key ?? "") || 1)}
          </button>
        )}
        <span className="grow" />
        <button type="button" className="btn btn-ghost btn-sm ch-danger" onClick={() => openSheet({ kind: "forget", session: id, run: api.run, done: api.forgotten })}>
          {W.forgetThis}
        </button>
      </div>
    </>
  );
}

/** Made in (§4.3): which chats made a file, a symbol, a commit or a card, in the four words. */
export function MadeBlock({ api, k }: { api: ExplorerApi; k: string }) {
  const [made, setMade] = useState<Made | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [all, setAll] = useState(false);
  const kind = api.tree.get(k)?.kind ?? "";
  useEffect(() => {
    let live = true;
    setMade(null);
    setError(null);
    setAll(false);
    api.run(`made ${k}`).then(
      (r) => live && (parseMade(r.data) ? setMade(parseMade(r.data)) : setError(r.text)),
      (e) => live && setError(refusalText(e)),
    );
    return () => {
      live = false;
    };
  }, [k]); // eslint-disable-line react-hooks/exhaustive-deps
  if (error)
    return (
      <div className="prov ch-made ch-none">
        <div className="pv-head">{kind === "commit" ? W.whichChat : W.madeInHead}</div>
        <p className="ch-unknown">{visible(error)}</p>
      </div>
    );
  if (!made) return <p className="fine">{W.madeReading}</p>;
  if (!made.chats.length)
    return (
      <div className="prov ch-made ch-none">
        <div className="pv-head">{kind === "commit" ? W.whichChat : W.madeInHead}</div>
        <p className="ch-unknown">
          {W.unknown}: {visible(made.unknown ?? "")}
        </p>
        {kind !== "commit" && <p className="fine">{W.noChatFine}</p>}
      </div>
    );
  if (kind === "commit") {
    const by = (c: (typeof made.chats)[number]) => c.commits.find((m) => m.commit.key === k);
    const first = by(made.chats[0]!);
    const how = first ? wordOf(first) : "probable";
    const head = how === "partly" ? W.partlyHead : how === "made" ? W.madeInHead : how === "carried" ? W.carriesHead : how === "listed" ? W.listedHead : W.probablyHead;
    return (
      <div className={`prov ch-made ${how === "probable" ? "ch-probably" : "p-conv"}`}>
        <div className="pv-head">
          {head} <HowChip how={how} />
        </div>
        {made.chats.map((c) => (
          <ChatLine key={c.session.key} api={api} c={c} line={[...c.turns.map(turnText), ...[by(c)?.partly].flatMap((p) => (p ? [W.partlyLine(p)] : []))].join(" · ")} />
        ))}
      </div>
    );
  }
  const shown = all ? made.chats : made.chats.slice(0, 2);
  const oldest = made.chats[made.chats.length - 1]!;
  return (
    <>
      <div className="prov p-conv ch-made">
        <div className="pv-head">{W.madeIn(made.chats.length, made.more)}</div>
        {shown.map((c) => (
          <ChatLine
            key={c.session.key}
            api={api}
            c={c}
            line={
              <>
                {c.change ? W.didToFile(visible(c.change)) : c.turns.map(turnText).join(" · ")}
                {c.commits.map((m, i) => (
                  <span key={m.commit.key}>
                    {(i > 0 || c.change || c.turns.length > 0) && " · "}
                    <span className="mono">{visible(m.commit.key.replace(/^commit:/, "").slice(0, 7))}</span> <HowChip how={wordOf(m)} />
                  </span>
                ))}
              </>
            }
          />
        ))}
        {made.chats.length > 2 && (
          <button type="button" className="link-btn ch-more" onClick={() => setAll((a) => !a)}>
            {all ? W.fewer : W.more(made.chats.length - 2)}
          </button>
        )}
      </div>
      {made.now && (
        <p className="ch-now">
          <b>{W.now}</b>
          {visible(made.now)}
        </p>
      )}
      {made.unknown && (
        <p className="ch-unknown">
          Before {dayText(oldest.day)}: {W.unknown}: {visible(made.unknown)}
        </p>
      )}
    </>
  );
}

function ChatLine({ api, c, line }: { api: ExplorerApi; c: Made["chats"][number]; line: ReactNode }) {
  const id = c.session.key.replace(/^ses:/, "");
  const first = c.turns[0]?.turn ?? null;
  const by = c.session.by;
  return (
    <div className="ch-in">
      {by ? (
        // A teammate's chat is not on this machine: its work record is what there is, no place to open.
        <div className="ev">
          <span className="ch-in-t">
            {visible(c.session.display ?? c.session.label)} <span className="ch-quiet">{W.byWhom(visible(loginOf(by)))}</span>
          </span>
          <span className="go">{dayText(c.day)}</span>
        </div>
      ) : (
        <button type="button" className="ev" onClick={() => (api.tree.add(c.session), api.select(c.session.key))}>
          <span className="ch-in-t">{visible(c.session.display ?? c.session.label)}</span>
          <span className="go">{dayText(c.day)}</span>
        </button>
      )}
      <p className="ch-in-l">{line}</p>
      {c.unknown && (
        <p className="ch-in-l ch-quiet">
          {W.unknown}: {visible(c.unknown)}
        </p>
      )}
      {first !== null && (
        <div className="ch-in-acts">
          <button type="button" className="link-btn" onClick={() => api.openTurn(id, first)}>
            {W.readTurn(first)}
          </button>
        </div>
      )}
    </div>
  );
}

/** Came from on a card (§7.3): your note and its turn, from the map's `note links card`. */
export function CardCameFrom({ api, k }: { api: ExplorerApi; k: string }) {
  const o = api.tree.get(k)?.opened;
  const notes = members(o?.groups ?? [], "links", false, "memory_entry").nodes.filter((r) => isNote(r.key));
  if (!notes.length) return null;
  return (
    <div className="prov p-conv ch-cf">
      {notes.map((r) => (
        <p key={r.key} className="ch-cf-l">
          <span className="ch-cf-k">{W.cameFrom}</span>{" "}
          <button type="button" className="link-btn" onClick={() => (api.tree.add(r), api.select(r.key))}>
            {W.yourNote} “{visible(cut(r.label, 40))}”
          </button>
          {" · "}
          {r.evidence.session ? (
            <button type="button" className="link-btn" onClick={() => api.openTurn(r.evidence.session!, r.evidence.turn ?? 1)}>
              {W.chat} “{visible(api.name(`ses:${r.evidence.session}`))}”{r.evidence.turn !== null ? `, turn ${r.evidence.turn}` : ""}
            </button>
          ) : (
            W.chatForgot
          )}
        </p>
      ))}
    </div>
  );
}

const cut = (s: string, n: number) => ([...s].length > n ? `${[...s].slice(0, n).join("")}…` : s);

/** A note's own view (§7): its text, the turn it came from, On the board, With the team, Drop. */
export function NoteView({ api, k }: { api: ExplorerApi; k: string }) {
  const t = api.tree.get(k);
  const sharing = useSharing();
  const [error, setError] = useState<string | null>(null);
  if (!t) return null;
  const node = t.node;
  const kept = node?.suggestedBy === "model";
  const ev = t.evidence;
  const card = members(t.opened?.groups ?? [], "links", true, "card").nodes[0];
  const id = noteId(k);
  const drop = (e: Event) => {
    if (!trustedOk(e)) return;
    chatCommand("note", `drop ${id}`).then(
      () => (api.tree.rejected.add(k), api.select(t.evidence.session ? `ses:${t.evidence.session}` : null), api.reload()),
      (x) => setError(refusalText(x)),
    );
  };
  return (
    <>
      <header>
        <div className="kind">{W.noteHead(kept)}</div>
        <h2>{visible(cut(node?.text || t.label, 60))}</h2>
      </header>
      <p className="txt ch-note-text">{visibleLines(node?.text || t.label)}</p>
      <div className="prov">
        <div className="pv-head">
          {W.addedByYou}
          {kept ? W.fromSuggestion : ""}
        </div>
        {ev.session ? (
          <button type="button" className="ev" onClick={() => api.openTurn(ev.session!, ev.turn ?? 1)}>
            <span>
              {visible(api.name(`ses:${ev.session}`))}
              {ev.turn !== null ? `, turn ${ev.turn}` : ""}
            </span>
            <span className="go">{W.readTheTurn}</span>
          </button>
        ) : (
          <p className="ch-unknown">From {W.chatForgot}.</p>
        )}
        <p className="fine">{W.noteFine}</p>
      </div>
      <Sec title={W.onTheBoard}>
        {card ? (
          <Ref_ api={api} r={card} dot="files" kind={card.key.startsWith("card:team/") ? "team board" : "issue"} />
        ) : (
          <>
            <button type="button" className="btn btn-secondary btn-sm" disabled={!sharing.team} onClick={() => openSheet({ kind: "card", note: id, done: api.reload })}>
              {W.putOnBoard}
            </button>{" "}
            <button type="button" className="btn btn-secondary btn-sm" disabled={!sharing.team} onClick={() => openSheet({ kind: "issue", note: id, done: api.reload })}>
              {W.openIssue}
            </button>
            {!sharing.team && <p className="fine">{W.joinFirst}</p>}
          </>
        )}
      </Sec>
      {sharing.team && sharing.level !== "off" && (
        <Sec title={W.withTheTeam}>
          <button type="button" className="btn btn-secondary btn-sm" onClick={() => openSheet({ kind: "share", what: { note: id } })}>
            {W.shareWithTeam}
          </button>
          <p className="fine">{W.shareFine(sharing.level)}</p>
        </Sec>
      )}
      {error && (
        <p className="page-error" role="alert">
          {visible(error)}
        </p>
      )}
      <div className="ins-acts">
        <span className="grow" />
        <button type="button" className="btn btn-ghost btn-sm ch-danger" onClick={(e) => drop(e.nativeEvent)}>
          {W.drop}
        </button>
      </div>
    </>
  );
}

/** Keep as a note…, beside Reject on what the model named (a decision, a problem, a fact). */
export const KEEPABLE = new Set(["decision", "problem", "fact"]);

export function KeepButton({ api, k }: { api: ExplorerApi; k: string }) {
  return (
    <button type="button" className="btn btn-secondary btn-sm" onClick={() => openSheet({ kind: "keep", key: k, done: api.reload })}>
      {W.keepAs}
    </button>
  );
}

/** A turn read in full (§5 `show`): the person only, from the session file, under the line that it is said text;
 * tool calls by name and path, never their output or the reasoning. Save a note on it or on a selection of it. */
export function TurnReader({ api, session, n, total, onClose }: { api: ExplorerApi; session: string; n: number; total: number | null; onClose: () => void }) {
  const [turn, setTurn] = useState<ShownTurn | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [at, setAt] = useState(n);
  const [sel, setSel] = useState("");
  const open = useStore(slot, (s) => s.sessionId);
  const sharing = useSharing();
  const body = useRef<HTMLDivElement>(null);
  const close = useRef<HTMLButtonElement>(null);
  useEffect(() => setAt(n), [session, n]);
  useEffect(() => {
    let live = true;
    setTurn(null);
    setError(null);
    setSel("");
    api.run(`show turn:${session}/${at}`).then(
      (r) => live && (parseShownTurn(r.data) ? setTurn(parseShownTurn(r.data)) : setError(r.text)),
      (e) => live && setError(refusalText(e)),
    );
    return () => {
      live = false;
    };
  }, [session, at]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => close.current?.focus(), []);
  useEffect(() => {
    const on = () => {
      const s = getSelection();
      const text = s && !s.isCollapsed ? s.toString().trim() : "";
      const node = s?.anchorNode ?? null;
      const el = node ? (node.nodeType === 1 ? (node as Element) : node.parentElement) : null;
      // [A14]: a selection counts only when it starts in the prompt or the final answer.
      setSel(text && el?.closest(".ch-said-text") && body.current?.contains(el) ? text : "");
    };
    document.addEventListener("selectionchange", on);
    return () => document.removeEventListener("selectionchange", on);
  }, []);
  const mine = open === session;
  const shareTurn = mine && sharing.team && sharing.level === "excerpts" && sharing.excerpts;
  // CH6's `/note turn turn:<chat>/<n>` names a past chat's turn; the open chat's turn is named by its number.
  const note = (prefill: string) => openSheet({ kind: "note", turn: at, chat: mine ? undefined : session, prefill, done: api.reload });
  const share = (prefill: string) => openSheet({ kind: "share", what: { turn: at }, prefill });
  return (
    <div className="srcview ch-reader" role="dialog" aria-label={`Turn ${at}, ${visible(turn?.title ?? "")}`} onKeyDown={(e) => e.key === "Escape" && (e.stopPropagation(), onClose())}>
      <div className="bar">
        <span className="t ch-reader-t">
          Turn {at}
          {total ? ` of ${count(total)}` : ""}
          {turn ? ` · ${visible(turn.title)}` : ""}
        </span>
        <span className="muted">{W.readOnly}</span>
        <span className="ch-step">
          <button type="button" className="icon-btn icon-btn-sm" aria-label={W.turnBefore} disabled={at <= 1} onClick={() => setAt((x) => Math.max(1, x - 1))}>
            ‹
          </button>
          <button type="button" className="icon-btn icon-btn-sm" aria-label={W.turnAfter} disabled={total !== null && at >= total} onClick={() => setAt((x) => x + 1)}>
            ›
          </button>
        </span>
        <button type="button" ref={close} className="btn btn-ghost btn-sm" onClick={onClose}>
          {W.close} <kbd>Esc</kbd>
        </button>
      </div>
      <div className="ch-reader-body" ref={body}>
        <p className="ch-said">{W.said}</p>
        {error ? (
          <p className="src-note" role="alert">
            {visible(error)}
          </p>
        ) : !turn ? (
          <p className="src-note">{W.reading}</p>
        ) : (
          <>
            <h4 className="ch-side">{W.youAsked}</h4>
            <div className="ch-said-text ch-prompt" data-side="prompt">
              {visibleLines(turn.prompt)}
            </div>
            {turn.calls.length > 0 && (
              <ul className="ch-calls" aria-label={W.calls}>
                {turn.calls.map((c, i) => {
                  const [v, ...rest] = c.split(" ");
                  return (
                    <li key={`${i}-${c}`}>
                      <span className="ch-call-v">{visible(v ?? "")}</span>
                      <span className="mono">{visible(rest.join(" "))}</span>
                    </li>
                  );
                })}
              </ul>
            )}
            <h4 className="ch-side">{W.theAnswer}</h4>
            <div className="ch-said-text ch-answer" data-side="answer">
              {turn.answer.split(/\n{2,}/).map((p, i) => (
                <p key={i} className="ch-said-p">
                  {visibleLines(p)}
                </p>
              ))}
            </div>
            {turn.truncated && <p className="fine">{W.cut}</p>}
            <p className="fine ch-reader-fine">{W.saidFine}</p>
            {sel && (
              <div className="ch-selbar" role="toolbar" aria-label={W.selection}>
                <button type="button" className="btn btn-primary btn-sm" onMouseDown={(e) => e.preventDefault()} onClick={() => note(sel)}>
                  {W.saveNote}
                </button>
                {shareTurn && (
                  <button type="button" className="btn btn-secondary btn-sm" onMouseDown={(e) => e.preventDefault()} onClick={() => share(sel)}>
                    {W.shareWithTeam}
                  </button>
                )}
              </div>
            )}
          </>
        )}
      </div>
      <div className="ch-reader-acts">
        <button type="button" className="btn btn-secondary btn-sm" disabled={!turn} onClick={() => note("")}>
          {W.saveNote}
        </button>
        {shareTurn && (
          <button type="button" className="btn btn-ghost btn-sm" disabled={!turn} onClick={() => share("")}>
            {W.shareWithTeam}
          </button>
        )}
        <span className="grow" />
        <span className="fine">{W.selectToSave}</span>
      </div>
    </div>
  );
}

/** Came from on a card of the Team board (§7.3), from the card's own `came_from` (CH6's one field): your note and
 * its chat's turn, else its author's own published chat (`[A17]`); else nothing at all. */
export function BoardCameFrom({ came }: { came: CameFrom | null }) {
  if (!came) return null;
  if (came.note !== null)
    return (
      <p className="tcard-meta ch-cf-l">
        <span className="ch-cf-k">{W.cameFrom}</span> {W.yourNote} “{visible(cut(came.note, 40))}”
        {came.chat ? (
          <>
            {" · "}
            {W.chat} “{visible(came.chat)}”{came.turn !== null ? `, turn ${came.turn}` : ""}
          </>
        ) : (
          ` · ${W.chatForgot}`
        )}
      </p>
    );
  return (
    <p className="tcard-meta ch-cf-l">
      <span className="ch-cf-k">{W.cameFrom}</span> {visible(W.teammateChat(loginOf(came.author ?? "")))} “{visible(came.chat)}”{came.day ? ` (${dayText(came.day)})` : ""}
    </p>
  );
}

export { sessionOfTurn };
