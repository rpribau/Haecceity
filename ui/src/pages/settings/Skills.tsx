// Settings › Skills and plugins, Language servers and hooks: the skills `/skills` lists (ready, or what it still
// needs: S1 `needs`), installed skills waiting for approval (trust items: decided in Review), and the hooks, language
// servers and plugins the loader saw (`/config` data `extensions`, with origin and trust state).
import type { TrustEntry } from "../../gen";
import { openPage } from "../../state/dialogs";
import { keyOf, trustView } from "../../state/trust";
import { visible } from "../../text/visible";
import type { ExtensionItem, SkillRow } from "./data";
import { OriginChip } from "./Row";

const review = (key: string) => {
  trustView.setState((v) => ({ ...v, open: key }));
  openPage("review");
};

function skillWord(s: SkillRow): [string, string] {
  if (s.status === "ready" || s.status.endsWith("approved")) return ["ok", "Ready"];
  return ["attn", s.needs ? `Not ready: needs ${s.needs}` : s.status];
}

export function Skills({ skills, waiting }: { skills: SkillRow[] | null; waiting: TrustEntry[] }) {
  return (
    <>
      {waiting.length > 0 && (
        <ul className="ext-list" aria-label="Installed skills">
          {waiting.map((e) => (
            <li key={keyOf(e)}>
              <div>
                <b>{visible(e.item.id)}</b> <span className="st attn">Waits for your approval</span>
                <p className="d mono">{e.item.kind === "skill" ? visible(e.item.source) : ""}</p>
              </div>
              <button type="button" className="btn btn-secondary btn-sm" onClick={() => review(keyOf(e))}>
                Review
              </button>
            </li>
          ))}
        </ul>
      )}
      {skills === null ? null : skills.length === 0 ? (
        <p className="fine2">No skills found (see https://github.com/rpribau/Haecceity/blob/main/docs/EXTENSIONS.md §5).</p>
      ) : (
        <ul className="ext-list" aria-label="Skills">
          {skills.map((s, i) => {
            const [tone, word] = skillWord(s);
            return (
              <li key={i}>
                <div>
                  <b>{visible(s.name)}</b> <span className={`st ${tone}`}>{visible(word)}</span>
                  <p className="d mono">{visible(s.path)}</p>
                </div>
              </li>
            );
          })}
        </ul>
      )}
    </>
  );
}

/** Hooks, language servers or plugins as the loader saw them; one waiting for approval links to Review. */
export function Extensions({ items, kind, label }: { items: ExtensionItem[]; kind: ExtensionItem["kind"]; label: string }) {
  const mine = items.filter((x) => x.kind === kind);
  if (!mine.length) return null;
  return (
    <ul className="ext-list" aria-label={label}>
      {mine.map((x, i) => {
        const waits = x.status === "needs approval";
        return (
          <li key={i}>
            <div>
              <b>{visible(x.name)}</b> <span className={`st ${waits ? "attn" : x.status === "ok" || x.status === "trusted" ? "ok" : ""}`}>{waits ? "Waits for your approval" : visible(x.status)}</span>{" "}
              <OriginChip origin={x.origin} path={x.path} />
              {x.plugin && <p className="d">from the plugin {visible(x.plugin)}</p>}
            </div>
            {waits && (
              <button type="button" className="btn btn-secondary btn-sm" onClick={() => review(`${kind}:${x.name}`)}>
                Review
              </button>
            )}
          </li>
        );
      })}
    </ul>
  );
}
