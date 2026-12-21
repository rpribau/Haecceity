// The outcome of a turn (UI-DESIGN-2 §6.5): the verdict word on its tint and the harness's one-line summary, then,
// collapsed, "Evidence and what it touched" with only the facts that exist, and the links into the map (filled by W6).
// Replaces 0.2's verdict chip and Evidence drawer: the evidence is in place.
import type { CallRef, Evidence, ExitStatus } from "../gen";
import { Icon } from "../icons/Icon";
import { openNode } from "../state/dialogs";
import { visible } from "../text/visible";
import type { MapLink, OutcomeProps } from "../views/places";

/** The verdict word, its tone (the colour repeats the word), and what it means (the tooltip: the glossary moved here). */
export const EVIDENCE: Record<Evidence, { word: string; tone: string; means: string }> = {
  no_change: { word: "No change", tone: "quiet", means: "Nothing was edited." },
  unchecked: { word: "Unchecked", tone: "warn", means: "Something changed and nothing ran after it." },
  failing: { word: "Failing", tone: "danger", means: "The last run failed." },
  checked: { word: "Checked", tone: "ok", means: "A command that exercises the change ran after the last edit and passed." },
  verified: { word: "Verified", tone: "ok", means: "Checked, and the project's own check passed too." },
};

function exit(e: ExitStatus | null): string | null {
  if (e === null) return null;
  if (typeof e === "string") return e.replace(/_/g, " ");
  return "code" in e ? `exit ${e.code}` : `signal ${e.signal}`;
}

function call(c: CallRef | null): string | null {
  if (!c) return null;
  return [c.program ?? c.path, exit(c.exit)].filter(Boolean).join(" · ") || `step ${c.step}`;
}

const words = (list: string[]) => list.map((w) => w.replace(/_/g, " ")).join(", ");

/** "41 s", "1 min 41 s". */
export function duration(ms: number): string {
  const s = Math.round(ms / 1000);
  return s < 60 ? `${s} s` : `${Math.floor(s / 60)} min${s % 60 ? ` ${s % 60} s` : ""}`;
}

function Links({ links }: { links: MapLink[] }) {
  return links.map((l) => (
    <button key={l.key} type="button" className="chip-link" onClick={() => openNode(l.key)}>
      <span className={`dot from-${l.origin}`} aria-hidden="true" />
      {visible(l.label)}
    </button>
  ));
}

export function Outcome({ verdict, inMap, learned }: OutcomeProps) {
  const { word, tone, means } = EVIDENCE[verdict.evidence] ?? { word: verdict.evidence, tone: "quiet", means: "" };
  const changed = verdict.changed_files;
  const rows: [string, string | null][] = [
    ["Changed", changed === 0 ? "nothing" : `${changed} ${changed === 1 ? "file" : "files"}${verdict.last_change?.path ? `, last ${verdict.last_change.path}` : ""}`],
    ["Last run", call(verdict.last_run)],
    ["Checked by", verdict.check ? [verdict.check.source, exit(verdict.check.exit), duration(verdict.check.duration_ms)].filter(Boolean).join(" · ") : null],
    ["Flags", verdict.flags.length ? words(verdict.flags) : null],
    ["Flagged paths", verdict.flagged_paths.length ? verdict.flagged_paths.join(", ") : null],
    ["Gaps", verdict.gaps.length ? words(verdict.gaps) : null],
    ["Looked at", verdict.looked_at?.length ? verdict.looked_at.join(", ") : null],
    ["Outside calls", verdict.outside_calls?.length ? verdict.outside_calls.join(", ") : null],
    ["Time", verdict.wall_ms ? duration(verdict.wall_ms) : null],
  ];
  return (
    <div className="outcome-wrap">
      <p className="outcome">
        <span className={`verdict verdict-${tone}`} title={means}>
          {tone === "quiet" ? (
            <span aria-hidden="true">–</span>
          ) : (
            <Icon name={tone === "ok" ? "check" : tone === "danger" ? "x" : "circle-exclamation-point"} className="icon-sm" />
          )}
          {word}
          {means && <span className="visually-hidden">: {means}</span>}
        </span>
        <span className="why">{visible(verdict.summary)}</span>
      </p>
      <details className="outcome-evidence">
        <summary className="act">
          <Icon name="chevron-right" className="icon-sm chev" />
          <span className="verb">Evidence and what it touched</span>
        </summary>
        <dl className="outcome-facts">
          {rows
            .filter((r): r is [string, string] => r[1] !== null)
            .map(([term, value]) => (
              <div key={term} className="outcome-fact">
                <dt>{term}</dt>
                <dd>{visible(value)}</dd>
              </div>
            ))}
          {inMap.length > 0 && (
            <div className="outcome-fact">
              <dt>In the map</dt>
              <dd>
                <Links links={inMap} />
              </dd>
            </div>
          )}
          {learned.length > 0 && (
            <div className="outcome-fact">
              <dt>Learned</dt>
              <dd>
                <Links links={learned} />
                <span className="learned-note">named by the model from this turn; review or reject in the map</span>
              </dd>
            </div>
          )}
        </dl>
      </details>
    </div>
  );
}
