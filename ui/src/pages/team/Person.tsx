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

export function Person({ personKey, onBack }: { personKey: string; onBack: () => void }) {
  const [opened, setOpened] = useState<Opened | null>(null);
  const [error, setError] = useState<string | null>(null);
  const head = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    let live = true;
    teamCommand("knowledge", `open ${personKey}`).then(
      (r) => {
        if (!live) return;
        const a = parseAnswer(r.data && typeof r.data === "object" ? (r.data as { answer?: unknown }).answer : null);
        if (a?.kind === "opened") setOpened(a);
        else setError(`${personKey.replace(/^person:/, "")} has published nothing this machine has.`);
      },
      (e) => live && setError(refusalText(e)),
    );
    head.current?.focus();
    return () => {
      live = false;
    };
  }, [personKey]);

  const all: Ref[] = opened ? opened.groups.flatMap((g) => g.nodes) : [];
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
                      {visible(r.display ?? r.label)}
                    </button>
                    <span className="row-meta">{kindName(r.kind)}</span>
                  </li>
                ))}
              </ul>
            </section>
          );
        })}
      {opened && SHOWN.every(([k]) => !by(k).length) && <p className="empty-line">Nothing published yet.</p>}
      <p>
        <button type="button" className="btn btn-secondary btn-sm" onClick={() => showTeam("map", { node: personKey })}>
          Show in map
        </button>
      </p>
    </div>
  );
}
