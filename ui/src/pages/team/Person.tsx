// A person (KNOWLEDGE-CORE-2 §10.3, Q12): their published work only: repositories, cards, files and decisions from
// `/knowledge open person:<key>` (the team store), and the day their last work record arrived. No timing, no usage,
// no counts of hours: the design refuses productivity metrics. Each thing opens in the team map.
import { useEffect, useRef, useState } from "react";
import { refusalText } from "../../state/dialogs";
import { visible } from "../../text/visible";
import { kindName, parseAnswer, type Opened, type Ref } from "../knowledge/data";
import { showTeam, teamCommand } from "./state";

const SHOWN: [string, string][] = [
  ["repository", "Repositories"],
  ["card", "Cards"],
  ["file", "Files"],
  ["decision", "Decisions"],
];
const MORE_MAX = 200;

/** What tells one from another of its name: a file's folder and repository, a card's number. */
function where(r: Ref): string {
  if (r.kind === "file") return r.key.replace(/^file:[^/]+\//, "").replace(":", " · ");
  if (r.kind === "card") return r.key.replace(/^card:[^/]+\//, "");
  return kindName(r.kind);
}

export function Person({ personKey, onBack }: { personKey: string; onBack: () => void }) {
  const [opened, setOpened] = useState<Opened | null>(null);
  const [rest, setRest] = useState<Ref[]>([]);
  /** How many of their things even `more` left out. */
  const [cut, setCut] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const head = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    let live = true;
    const ask = (args: string) =>
      teamCommand("knowledge", args).then((r) => parseAnswer(r.data && typeof r.data === "object" ? (r.data as { answer?: unknown }).answer : null));
    ask(`open --team ${personKey}`).then(
      async (a) => {
        if (!live) return;
        if (a?.kind === "opened") {
          setOpened(a);
          // `open` lists eight of a group: the rest of what they published, up to the most one `more` answers.
          for (const g of a.groups) {
            if (g.total <= g.nodes.length || !g.nodes.some((n) => SHOWN.some(([k]) => k === n.kind))) continue;
            const m = await ask(`more --team ${personKey} ${g.relation}${g.outgoing ? "" : " --in"} --offset ${g.nodes.length} --limit ${MORE_MAX}`);
            if (!live) return;
            if (m?.kind === "more") {
              setRest((r) => [...r, ...m.group.nodes]);
              setCut((c) => c + Math.max(0, g.total - g.nodes.length - m.group.nodes.length));
            }
          }
        } else setError(`${personKey.replace(/^person:/, "")} has published nothing this machine has.`);
      },
      (e) => live && setError(refusalText(e)),
    );
    head.current?.focus();
    return () => {
      live = false;
    };
  }, [personKey]);

  const all: Ref[] = opened ? [...opened.groups.flatMap((g) => g.nodes), ...rest] : [];
  const by = (kind: string) => all.filter((r, i) => r.kind === kind && all.findIndex((x) => x.key === r.key) === i);
  const last = opened?.node.observed_at ? new Date(opened.node.observed_at * 1000).toISOString().slice(0, 10) : null;
  const name = opened ? visible(opened.node.label) : visible(personKey.split("/").pop() ?? personKey);
  return (
    <div
      className="person"
      onKeyDown={(e) => {
        if (e.key === "Escape" && !e.defaultPrevented) {
          e.preventDefault();
          onBack();
        }
      }}
    >
      <button type="button" className="btn btn-ghost btn-sm" onClick={onBack}>
        ← Back
      </button>
      <h2 className="team-title" ref={head} tabIndex={-1}>
        {name}
      </h2>
      <p className="team-lede">
        <span className="mono">{visible(personKey.replace(/^person:/, ""))}</span>
        {last ? ` · last work record ${last}` : ""}. Only what they published to the team.
      </p>
      {error && (
        <p className="page-error" role="alert">
          {visible(error)}
        </p>
      )}
      {!opened && !error && <p className="row-meta">Reading…</p>}
      {opened &&
        SHOWN.map(([kind, title]) => {
          const rows = by(kind);
          if (!rows.length) return null;
          return (
            <section key={kind} aria-label={title}>
              <h3 className="team-sub">
                {title} <span className="lane-count">{rows.length}</span>
              </h3>
              <ul className="team-rows">
                {rows.map((r) => (
                  <li key={r.key} className="team-row">
                    <button type="button" className="team-person" onClick={() => showTeam("map", { node: r.key })}>
                      {visible(r.label)}
                    </button>
                    <span className="row-meta">{visible(where(r))}</span>
                  </li>
                ))}
              </ul>
            </section>
          );
        })}
      {cut > 0 && <p className="row-meta">{cut} more are not listed here.</p>}
      {opened && SHOWN.every(([k]) => !by(k).length) && <p className="empty-line">Nothing published yet.</p>}
      <p>
        <button type="button" className="btn btn-secondary btn-sm" onClick={() => showTeam("map", { node: personKey })}>
          Show in map
        </button>
      </p>
    </div>
  );
}
