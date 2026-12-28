// The Team place (KNOWLEDGE-CORE-2 §10.3, design 2's principles): the team's state in one line, then five views
// (Map, Board, Triage, Directives, Ontology) and a person opened in place. Everything comes from `/team`, `/kanban`,
// `/team triage`, `/ontology` and `/knowledge open` through `session/op` `Command`; every title, login, reason and label
// is forge, packet or lead text shown through `visible`; every action is a person's own click or key.
import "./team.css";
import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { teamUpdates } from "../../state/app";
import { refusalText } from "../../state/dialogs";
import { useStore } from "../../state/store";
import { visible } from "../../text/visible";
import { Explorer } from "../knowledge/Explorer";
import { at, parseBoard, parseOntology, parseTriage, type Board as BoardData, type OntologyView, type Triage as TriageData } from "./data";
import { teamSource } from "./map";
import { Board } from "./Board";
import { Directives } from "./Directives";
import { Ontology } from "./Ontology";
import { Person } from "./Person";
import { Start } from "./Start";
import { W as START_WORDS } from "./words";
import { refreshTeam, showTeam, team, teamCommand, VIEWS, type TeamView } from "./state";
import { Triage } from "./Triage";
import { useAct } from "./useAct";

const VIEW_NAME: Record<TeamView, string> = { map: "Map", board: "Board", triage: "Triage", directives: "Directives", ontology: "Ontology" };
const ROLE_WORDS = { lead: "lead", member: "member", reader: "reader", none: "not on the roster" } as const;

interface Loaded {
  board: BoardData | null;
  triage: TriageData | null;
  ontology: OntologyView | null;
  errors: Partial<Record<"board" | "triage" | "ontology", string>>;
}

async function read<T>(name: string, args: string, parse: (v: unknown) => T | null): Promise<{ value: T | null; error?: string }> {
  try {
    const value = parse((await teamCommand(name, args)).data);
    return value ? { value } : { value, error: `/${name}${args ? ` ${args}` : ""} did not answer in a form this page reads.` };
  } catch (e) {
    return { value: null, error: refusalText(e) };
  }
}

export function Team() {
  const { status, start, view, person, node } = useStore(team, (s) => s);
  const changed = useStore(teamUpdates, (s) => s.last);
  const [data, setData] = useState<Loaded | null>(null);
  const [loaded, setLoaded] = useState(false);

  // Every repository in the team's scope (T96-001): `/kanban` alone is the chat's own repository.
  // The board alone, drawn as soon as it answers (T93-002: what a moved or a new card needs).
  const readBoard = useCallback(async () => {
    const board = await read("kanban", "--all", parseBoard);
    setData((d) => d && { ...d, board: board.value, errors: { ...d.errors, board: board.error } });
    return board;
  }, []);

  const load = useCallback(async () => {
    const st = await refreshTeam();
    if (!st?.team) return setLoaded(true);
    const board = await readBoard();
    const triage = await read("team", "triage", parseTriage);
    const ontology = await read("ontology", "", parseOntology);
    // The board is not set again: a move may have read a newer one meanwhile.
    setData((d) => ({
      board: d ? d.board : board.value,
      triage: triage.value,
      ontology: ontology.value,
      errors: { board: d ? d.errors.board : board.error, triage: triage.error, ontology: ontology.error },
    }));
    setLoaded(true);
  }, [readBoard]);

  useEffect(() => void load(), [load]);
  // The team store changed (a sync, a publish, a pin, a directive): read it again. The map keeps what it shows until
  // it is opened again, so a person browsing it is not moved.
  const first = useRef(changed);
  useEffect(() => {
    if (changed && changed !== first.current) void load();
  }, [changed, load]);

  const sync = useAct(load);
  const publish = useAct(load);
  // Recomputed each time the map is opened, not when the data is read again while it is open.
  const source = useMemo(() => (status && data ? teamSource({ status, ...data }) : null), [view, person === null, data !== null]); // eslint-disable-line react-hooks/exhaustive-deps
  const tabs = useRef<(HTMLButtonElement | null)[]>([]);
  const onTabKey = (e: KeyboardEvent<HTMLButtonElement>) => {
    const i = VIEWS.indexOf(view);
    const to = e.key === "ArrowRight" ? i + 1 : e.key === "ArrowLeft" ? i - 1 : e.key === "Home" ? 0 : e.key === "End" ? VIEWS.length - 1 : null;
    if (to === null) return;
    e.preventDefault();
    const next = VIEWS[(to + VIEWS.length) % VIEWS.length]!;
    pick(next);
    tabs.current[VIEWS.indexOf(next)]?.focus();
  };
  const pick = (v: TeamView) => showTeam(v);

  if (!loaded && !status && !start)
    return (
      <div className="team">
        <p className="team-empty">Reading the team…</p>
      </div>
    );
  // No team open (V0.3.1 §12): the start page, from the start data `/team` answered.
  if (!status?.team)
    return start ? (
      <Start start={start} reload={() => void load()} />
    ) : (
      <div className="team">
        <p className="team-empty">{loaded ? START_WORDS.unreadable : START_WORDS.reading}</p>
      </div>
    );

  const t = status.team;
  const waiting = status.pending_publish.filter((p) => p.folder === null);
  const elsewhere = status.pending_publish.filter((p) => p.folder !== null);
  const pending = waiting.length;
  const newest = waiting.at(-1);
  return (
    <div className="team">
      <header className="team-head">
        <div className="team-state">
          <h2 className="team-name">{visible(t.name)}</h2>
          <span className="team-meta">
            {ROLE_WORDS[status.role]}
            {status.account ? ` · ${visible(status.account.replace(/^acct:/, ""))}` : ""}
          </span>
          <span className="team-meta" aria-live="polite">
            {status.syncing || sync.busy ? "Syncing…" : status.last_sync !== null ? `Synced ${at(status.last_sync)}` : "Never synced"}
          </span>
          {status.offline && <span className="chip chip-warn">Offline: showing the last sync</span>}
          {status.merged && (
            <span className="chip chip-warn" role="status">
              The team history has merge commits: which record came first across merged branches is not guaranteed.
              Require a linear history on the team branch.
            </span>
          )}
          {status.publish === "auto" && <span className="team-auto">Publishes every session without asking</span>}
          <span className="grow" />
          <button
            type="button"
            className="btn btn-secondary btn-sm"
            disabled={status.syncing || sync.busy}
            onClick={(e) => sync.act(e.nativeEvent, "team", "sync", "Sync started.")}
          >
            Sync now
          </button>
        </div>
        {(status.pending_publish.length > 0 || status.withheld.length > 0 || status.outbox > 0 || status.refused.length > 0) && (
          <ul className="team-notes">
            {newest && (
              <li className="tone-attn">
                {pending === 1 ? "1 session waits" : `${pending} sessions wait`} for your answer before its work record is published:{" "}
                {waiting.map((p) => visible(p.title)).join(", ")}. <code>/team publish {visible(newest.session)} --view</code> shows it exactly as it would
                leave.{" "}
                <button
                  type="button"
                  className="btn btn-secondary btn-sm"
                  disabled={publish.busy}
                  onClick={(e) => publish.act(e.nativeEvent, "team", `publish ${newest.session}`)}
                >
                  Publish {pending === 1 ? "it" : "the newest"}
                </button>
                {publish.busy && <span role="status"> Publishing…</span>}
              </li>
            )}
            {elsewhere.length > 0 && (
              <li>
                {elsewhere.length === 1 ? "1 session of another folder waits" : `${elsewhere.length} sessions of other folders wait`}; open Haecceity there to publish:{" "}
                {elsewhere.map((p) => `${visible(p.title)} (${visible(p.folder!)})`).join(", ")}.
              </li>
            )}
            {status.outbox > 0 && (
              <li>
                {status.outbox === 1 ? "1 change waits" : `${status.outbox} changes wait`} to be sent at the next sync. <code>/team outbox</code> lists{" "}
                {status.outbox === 1 ? "it and drops it" : "them and drops one"}.
              </li>
            )}
            {status.refused.map((line) => (
              <li key={line} className="tone-attn">
                Not sent: {visible(line)}. <code>/team outbox</code> keeps the text until you drop it.
              </li>
            ))}
            {status.withheld.length > 0 && (
              <li>
                <details>
                  <summary>{status.withheld.length === 1 ? "1 file withheld" : `${status.withheld.length} files withheld`} (not verified, so not used)</summary>
                  <ul className="team-withheld">
                    {status.withheld.map((w) => (
                      <li key={w.file}>
                        <span className="mono">{visible(w.file)}</span> · {visible(w.reason)}
                      </li>
                    ))}
                  </ul>
                </details>
              </li>
            )}
          </ul>
        )}
        {publish.said && (
          <p className="row-meta" role="status">
            {visible(publish.said)}
          </p>
        )}
        {publish.error && (
          <p className="page-error" role="alert">
            {visible(publish.error)}
          </p>
        )}
        {sync.error && (
          <p className="page-error" role="alert">
            {visible(sync.error)}
          </p>
        )}
        <div className="team-tabs" role="tablist" aria-label="Team views">
          {VIEWS.map((v, i) => {
            const count =
              v === "triage"
                ? (data?.triage?.groups.length ?? 0)
                : v === "directives"
                  ? status.directives.filter((d) => d.state === "new" || d.state === "held").length
                  : 0;
            return (
              <button
                key={v}
                ref={(el) => {
                  tabs.current[i] = el;
                }}
                type="button"
                role="tab"
                id={`team-tab-${v}`}
                className="tab"
                aria-selected={view === v && !person}
                aria-controls="team-panel"
                tabIndex={view === v ? 0 : -1}
                onClick={() => pick(v)}
                onKeyDown={onTabKey}
              >
                {VIEW_NAME[v]}
                {count > 0 && (
                  <span className="count">
                    {count}
                    <span className="visually-hidden">{v === "triage" ? " to triage" : " new"}</span>
                  </span>
                )}
              </button>
            );
          })}
        </div>
      </header>
      <div id="team-panel" role="tabpanel" aria-labelledby={`team-tab-${view}`} className={`team-view${view === "map" && !person ? " is-map" : ""}`}>
        {person ? (
          <Person personKey={person} onBack={() => showTeam(view)} />
        ) : !data ? (
          <p className="team-empty">Reading the team…</p>
        ) : view === "map" ? (
          source && <Explorer node={node} from={source} />
        ) : view === "board" ? (
          <Board board={data.board} error={data.errors.board ?? null} role={status.role} me={status.account} reload={async () => void (await readBoard())} />
        ) : view === "triage" ? (
          <Triage triage={data.triage} board={data.board} error={data.errors.triage ?? null} reload={load} />
        ) : view === "directives" ? (
          <Directives status={status} reload={load} />
        ) : (
          <Ontology ontology={data.ontology} topics={data.triage?.topics ?? []} error={data.errors.ontology ?? null} reload={load} />
        )}
      </div>
    </div>
  );
}

/** A person's name as a button that opens them in place (`person:<host>/<login>`). */
export function PersonLink({ acct }: { acct: string }) {
  if (!acct.startsWith("acct:")) return <span>{visible(acct)}</span>;
  const login = acct.split("/").pop() ?? acct;
  return (
    <button type="button" className="team-person" onClick={() => team.setState((s) => ({ ...s, person: `person:${acct.slice(5)}` }))}>
      {visible(login)}
    </button>
  );
}
