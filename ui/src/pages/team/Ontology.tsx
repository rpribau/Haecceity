// The ontology (KNOWLEDGE-CORE-2 §8.2, §10.3): the team's concepts with their status and lock; the topics members'
// sessions carry and the proposals, which a lead approves; a lead's rename, merge, retire and lock, each confirmed in
// place. Anyone may propose a concept. Every verb is `/ontology …` (TK4's syntax); labels are text.
import { useState } from "react";
import { visible } from "../../text/visible";
import type { ConceptRow, OntologyView } from "./data";
import { showTeam } from "./state";
import { PersonLink } from "./Team";
import { useAct } from "./useAct";

type Act = (e: Event, name: string, args: string, done?: string, settled?: (ok: boolean) => void) => boolean;
/** A label or definition the verb's parser would split (` -- `) or a line break. */
const bad = (s: string) => /(^|\s)--(\s|$)|[\r\n]/.test(s);

export function Ontology({
  ontology,
  topics,
  error,
  reload,
}: {
  ontology: OntologyView | null;
  topics: { label: string; sessions: number }[];
  error: string | null;
  reload: () => void;
}) {
  const act = useAct(reload);
  if (!ontology)
    return (
      <p className="page-error" role="alert">
        {visible(error ?? "The ontology did not answer.")}
      </p>
    );
  const lead = ontology.lead;
  const active = ontology.concepts.filter((c) => c.status === "active");
  const retired = ontology.concepts.filter((c) => c.status === "retired");
  return (
    <div className="ontology">
      <p className="team-lede">
        {ontology.version ? `Version ${ontology.version}.` : "No vocabulary yet."}{" "}
        {lead ? "You keep it: every change is signed and reaches members at their next sync." : "A lead keeps it; you may propose a concept."}
      </p>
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
      {active.length === 0 ? (
        <p className="empty-line">No concepts.</p>
      ) : (
        <ul className="team-rows">
          {active.map((c) => (
            <Concept key={c.slug} c={c} lead={lead} others={active.filter((o) => o.slug !== c.slug)} act={act.act} busy={act.busy} />
          ))}
        </ul>
      )}
      {retired.length > 0 && (
        <details className="team-more">
          <summary>{retired.length === 1 ? "1 retired concept" : `${retired.length} retired concepts`}</summary>
          <ul className="team-rows">
            {retired.map((c) => (
              <li key={c.slug} className="team-row is-quiet">
                <span className="row-main">{visible(c.label)}</span>
                <span className="row-meta">{c.replaced_by ? `merged into ${visible(c.replaced_by)}` : "retired"}</span>
                {lead && (
                  <span className="row-acts">
                    <button
                      type="button"
                      className="btn btn-ghost btn-sm"
                      disabled={act.busy}
                      aria-label={`Restore ${visible(c.label)}`}
                      onClick={(e) => act.act(e.nativeEvent, "ontology", `restore ${c.slug}`, "Restored.")}
                    >
                      Restore
                    </button>
                  </span>
                )}
              </li>
            ))}
          </ul>
        </details>
      )}
      {lead && (ontology.proposals.length > 0 || topics.length > 0) && (
        <section aria-labelledby="ont-proposals">
          <h3 id="ont-proposals" className="team-sub">
            Proposed
          </h3>
          <ul className="team-rows">
            {ontology.proposals.map((p) => (
              <li key={p.id} className="team-row">
                <span className="row-main">{visible(p.label)}</span>
                <span className="row-meta">
                  proposed by <PersonLink acct={p.author} />
                  {p.definition ? ` · ${visible(p.definition)}` : ""}
                  {/* T44-008: the author writes both fields; Approve makes the topic the concept, so the row names it. */}
                  {p.topic ? ` · Approve makes the topic ${visible(p.topic)} a concept` : ""}
                </span>
                <span className="row-acts">
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm"
                    disabled={act.busy || !/^\S+$/.test(p.id) || !/^[0-9a-f]{64}$/.test(p.hash)}
                    // T44-013: the row's id and the hash of what it shows; the engine refuses another proposal.
                    onClick={(e) => act.act(e.nativeEvent, "ontology", `accept ${p.id} ${p.hash}`, `${visible(p.topic ?? p.label)} is a concept.`)}
                  >
                    Approve
                  </button>
                  <button
                    type="button"
                    className="btn btn-ghost btn-sm"
                    disabled={act.busy}
                    onClick={(e) => act.act(e.nativeEvent, "ontology", `reject ${p.id}`, "Declined.")}
                  >
                    Decline
                  </button>
                </span>
              </li>
            ))}
            {topics.map((t) => (
              <li key={t.label} className="team-row">
                <span className="row-main">{visible(t.label)}</span>
                <span className="row-meta">a topic in {t.sessions === 1 ? "1 session" : `${t.sessions} sessions`}</span>
                <span className="row-acts">
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm"
                    disabled={act.busy || bad(t.label)}
                    onClick={(e) => act.act(e.nativeEvent, "ontology", `approve ${t.label}`, `${visible(t.label)} is a concept.`)}
                  >
                    Approve as concept
                  </button>
                </span>
              </li>
            ))}
          </ul>
        </section>
      )}
      <Propose act={act.act} busy={act.busy} lead={lead} />
    </div>
  );
}

function Concept({ c, lead, others, act, busy }: { c: ConceptRow; lead: boolean; others: ConceptRow[]; act: Act; busy: boolean }) {
  const [doing, setDoing] = useState<null | "rename" | "names" | "merge" | "retire">(null);
  const [label, setLabel] = useState(c.label);
  const [into, setInto] = useState(others[0]?.slug ?? "");
  const done = (ok: boolean) => ok && setDoing(null);
  return (
    <li className="team-row">
      <span className="row-main">
        <button type="button" className="team-person" onClick={() => showTeam("map", { node: `concept:${c.slug}` })}>
          {visible(c.label)}
        </button>
        {c.locked && <span className="chip">locked</span>}
      </span>
      <span className="row-meta">
        <span className="mono">{visible(c.slug)}</span> · {c.sessions === 1 ? "1 session" : `${c.sessions} sessions`}
        {c.aliases.length ? ` · also ${c.aliases.map((a) => visible(a)).join(", ")}` : ""}
        {c.definition ? ` · ${visible(c.definition)}` : ""}
      </span>
      {lead && (
        <span className="row-acts">
          <button
            type="button"
            className="btn btn-ghost btn-sm"
            aria-expanded={doing === "rename"}
            onClick={() => setDoing(doing === "rename" ? null : "rename")}
          >
            Rename
          </button>
          {c.aliases.length > 0 && (
            <button
              type="button"
              className="btn btn-ghost btn-sm"
              aria-expanded={doing === "names"}
              onClick={() => setDoing(doing === "names" ? null : "names")}
            >
              Other names
            </button>
          )}
          <button
            type="button"
            className="btn btn-ghost btn-sm"
            aria-expanded={doing === "merge"}
            disabled={!others.length}
            onClick={() => setDoing(doing === "merge" ? null : "merge")}
          >
            Merge
          </button>
          <button
            type="button"
            className="btn btn-ghost btn-sm"
            aria-expanded={doing === "retire"}
            onClick={() => setDoing(doing === "retire" ? null : "retire")}
          >
            Retire
          </button>
          <button
            type="button"
            className="btn btn-ghost btn-sm"
            disabled={busy}
            onClick={(e) => act(e.nativeEvent, "ontology", `${c.locked ? "unlock" : "lock"} ${c.slug}`, c.locked ? "Unlocked." : "Locked.")}
          >
            {c.locked ? "Unlock" : "Lock"}
          </button>
        </span>
      )}
      {doing === "rename" && (
        <form className="team-confirm" onSubmit={(e) => e.preventDefault()}>
          <label>
            New label <input className="field" value={label} maxLength={60} onChange={(e) => setLabel(e.target.value)} />
          </label>
          <button
            type="submit"
            onClick={(e) => {
              if (label.trim() && !bad(label)) done(act(e.nativeEvent, "ontology", `rename ${c.slug} ${label.trim()}`, "Renamed."));
            }}
            className="btn btn-secondary btn-sm"
            disabled={busy || !label.trim() || bad(label) || label.trim() === c.label}
          >
            Rename
          </button>
        </form>
      )}
      {doing === "names" && (
        <div className="team-confirm" role="group" aria-label={`Other names of ${visible(c.label)}`}>
          <span className="row-meta">A session, a card or a file that says one of these is linked to {visible(c.label)}.</span>
          {c.aliases.map((a) => (
            <button
              key={a}
              type="button"
              className="btn btn-secondary btn-sm"
              disabled={busy}
              onClick={(e) => done(act(e.nativeEvent, "ontology", `unalias ${c.slug} ${a}`, "Removed."))}
            >
              Remove {visible(a)}
            </button>
          ))}
        </div>
      )}
      {doing === "merge" && (
        <form className="team-confirm" onSubmit={(e) => e.preventDefault()}>
          <label>
            Merge {visible(c.label)} into{" "}
            <select value={into} onChange={(e) => setInto(e.target.value)}>
              {others.map((o) => (
                <option key={o.slug} value={o.slug}>
                  {visible(o.label)}
                </option>
              ))}
            </select>
          </label>
          <span className="row-meta">{visible(c.label)} is retired by it. You can restore it later.</span>
          <button
            type="submit"
            onClick={(e) => {
              if (into) done(act(e.nativeEvent, "ontology", `merge ${c.slug} into ${into}`, "Merged."));
            }}
            className="btn btn-danger btn-sm"
            disabled={busy}
          >
            Merge
          </button>
        </form>
      )}
      {doing === "retire" && (
        <form className="team-confirm" onSubmit={(e) => e.preventDefault()}>
          <span>Retire {visible(c.label)}? Sessions keep their links; it is no longer offered. You can restore it later.</span>
          <button
            type="submit"
            onClick={(e) => {
              done(act(e.nativeEvent, "ontology", `retire ${c.slug}`, "Retired."));
            }}
            className="btn btn-danger btn-sm"
            disabled={busy}
          >
            Retire
          </button>
        </form>
      )}
    </li>
  );
}

function Propose({ act, busy, lead }: { act: Act; busy: boolean; lead: boolean }) {
  const [label, setLabel] = useState("");
  const [definition, setDefinition] = useState("");
  const verb = lead ? "new" : "propose";
  const ok = label.trim() !== "" && !bad(label) && !bad(definition);
  return (
    <form className="dir-form" aria-labelledby="ont-new-head" onSubmit={(e) => e.preventDefault()}>
      <h3 id="ont-new-head" className="team-sub">
        {lead ? "New concept" : "Propose a concept"}
      </h3>
      <label className="dir-field">
        <span>Label</span>
        <input className="field" value={label} maxLength={60} onChange={(e) => setLabel(e.target.value)} />
      </label>
      <label className="dir-field">
        <span>Definition (optional)</span>
        <input className="field" value={definition} maxLength={300} onChange={(e) => setDefinition(e.target.value)} />
      </label>
      {(bad(label) || bad(definition)) && <p className="row-meta">A label or definition cannot contain “--” on its own.</p>}
      <div>
        <button
          type="submit"
          onClick={(e) => {
            if (ok) {
              act(
                e.nativeEvent,
                "ontology",
                `${verb} ${label.trim()}${definition.trim() ? ` -- ${definition.trim()}` : ""}`,
                lead ? "Concept added." : "Proposed. A lead decides.",
                // What was typed stays when the engine refuses (T93-004).
                (ok) => {
                  if (!ok) return;
                  setLabel("");
                  setDefinition("");
                },
              );
            }
          }}
          className="btn btn-secondary"
          disabled={busy || !ok}
        >
          {lead ? "Add concept" : "Propose"}
        </button>
      </div>
    </form>
  );
}
