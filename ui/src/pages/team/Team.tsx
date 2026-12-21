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

export function Team() {
  const { status, view, person, node } = useStore(team, (s) => s);
  const changed = useStore(teamUpdates, (s) => s.last);
  const [data, setData] = useState<Loaded | null>(null);
  const [loaded, setLoaded] = useState(false);

  const load = useCallback(async () => {
    const st = await refreshTeam();
    if (!st?.team) return setLoaded(true);
    const errors: Loaded["errors"] = {};
    const read = async <T,>(name: string, args: string, parse: (v: unknown) => T | null, key: keyof Loaded["errors"]): Promise<T | null> => {
      try {
        const reply = await teamCommand(name, args);
        const v = parse(reply.data);
        if (!v) errors[key] = `/${name}${args ? ` ${args}` : ""} did not answer in a form this page reads.`;
        return v;
      } catch (e) {
        errors[key] = refusalText(e);
        return null;
      }
    };
    const board = await read("kanban", "", parseBoard, "board");
    const triage = await read("team", "triage", parseTriage, "triage");
    const ontology = await read("ontology", "", parseOntology, "ontology");
    setData({ board, triage, ontology, errors });
    setLoaded(true);
  }, []);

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

  if (!loaded && !status)
    return (
      <div className="team">
        <p className="team-empty">Reading the team…</p>
      </div>
    );
  if (!status?.team)
    return (
      <div className="team">
        <div className="team-view">
          <h2 className="team-title">No team on this machine</h2>
          <p className="team-lede">
            A team shares what its members' sessions worked on through a git repository on its forge. Join one with{" "}
            <code>hae team join &lt;repository&gt;</code>; https://github.com/rpribau/Haecceity/blob/main/docs/TEAM.md says what leaves this machine and what never does.
          </p>
        </div>
      </div>
    );

  const t = status.team;
  const pending = status.pending_publish.length;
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
            {status.syncing ? "Syncing…" : status.last_sync !== null ? `Synced ${at(status.last_sync)}` : "Never synced"}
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
        {(pending > 0 || status.withheld.length > 0 || status.outbox > 0) && (
          <ul className="team-notes">
            {pending > 0 && (
              <li className="tone-attn">
                {pending === 1 ? "1 session waits" : `${pending} sessions wait`} for your answer before its work record is published:{" "}
                {status.pending_publish.map((p) => visible(p.title)).join(", ")}. <code>/team publish --view</code> shows it exactly as it would
                leave.{" "}
                <button
                  type="button"
                  className="btn btn-secondary btn-sm"
                  disabled={publish.busy}
                  onClick={(e) => publish.act(e.nativeEvent, "team", "publish")}
                >
                  Publish {pending === 1 ? "it" : "the newest"}
                </button>
                {publish.said && <span role="status"> {visible(publish.said)}</span>}
                {publish.error && <span role="alert"> {visible(publish.error)}</span>}
              </li>
            )}
            {status.outbox > 0 && <li>{status.outbox === 1 ? "1 change waits" : `${status.outbox} changes wait`} for the repository to be reachable.</li>}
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
          <Board board={data.board} error={data.errors.board ?? null} role={status.role} reload={load} />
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
