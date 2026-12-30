// Settings › Skills and plugins: the skills `/skills` lists (ready, or what it still needs: S1 `needs`) and the
// installed skills waiting for approval (trust items: decided in Review). Installing one is skills/Install.tsx.
// SK5: "Reload skills" runs `/skills reload`: a skill installed in a terminal or edited on disk is seen by this chat
// without a restart (the page cannot see those happen, so it does not reload by itself); it approves nothing.
import { useRef, useState } from "react";
import type { JsonValue, SkillInstallPlan, TrustEntry } from "../../gen";
import { trustedOk } from "../../dialogs/gesture";
import { commandFor } from "../../state/app";
import { refusalText } from "../../state/dialogs";
import { controller } from "../../start";
import { keyOf } from "../../state/trust";
import { useStore } from "../../state/store";
import { RpcError, skillInstall } from "../../wire/client";
import { Gated } from "../Review";
import { visible, visibleLines } from "../../text/visible";
import { Back, Heading } from "./catalog/Catalog";
import { useAddGate } from "./catalog/Recipe";
import { useTyped } from "./code/entries";
import { review, ReviewButton } from "./code/review";
import { loadSettings, settingsData, type SkillRow } from "./data";
import { OriginChip, wordsFor } from "./Row";
import { change } from "./save";
import type { RowControlProps } from "./sections";
import { closeSheet, openSheet, type SheetProps } from "./sheet";

function skillWord(s: SkillRow): [string, string] {
  if (s.status === "ready" || s.status.endsWith("approved")) return ["ok", "Ready"];
  return ["attn", s.needs ? `Not ready: needs ${s.needs}` : s.status];
}

function Reload({ onChanged }: { onChanged: () => void }) {
  const [reply, setReply] = useState<{ text: string; error: boolean } | null>(null);
  const run = () => {
    if (!controller) return;
    commandFor(controller, "skills", "reload").then(
      (r) => {
        setReply({ text: r.text, error: r.is_error });
        if (!r.is_error) onChanged();
      },
      (e) => setReply({ text: refusalText(e), error: true }),
    );
  };
  return (
    <div className="ext-reload">
      <button type="button" className="btn btn-secondary btn-sm" onClick={(e) => trustedOk(e.nativeEvent) && run()}>
        Reload skills
      </button>
      {reply && (
        <pre className={`row-pre run-reply${reply.error ? " swarn" : ""}`} role="status">
          {visibleLines(reply.text)}
        </pre>
      )}
    </div>
  );
}

export function Skills({ skills, waiting, onChanged }: { skills: SkillRow[] | null; waiting: TrustEntry[]; onChanged: () => void }) {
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
      <Reload onChanged={onChanged} />
    </>
  );
}

/** The row's right side is empty: what it draws is under it. */
export const Under = () => null;

const names = (v: JsonValue | null | undefined) => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : []);

/** Skills and plugins › Plugins turned off (§3 N6): each installed plugin with its switch. Off adds the name to your
 * list, on removes it (which asks). One a project turned off is shown and stays off. */
export function PluginSwitches({ host, env, blocked }: RowControlProps) {
  const items = useStore(settingsData, (s) => s.config?.extensions);
  if (!host) return null;
  const plugins = (items ?? []).filter((x) => x.kind === "plugin");
  const mine = names(host.mine);
  const off = names(host.value);
  const save = (next: string[], gesture: { isTrusted: boolean }) => void change([{ row: host, ...(next.length ? { value: next } : {}) }], gesture, { from: "skills", ...wordsFor(env) });
  const missing = mine.filter((n) => !plugins.some((x) => x.name === n));
  if (!plugins.length && !missing.length) return <p className="fine2">No plugins found.</p>;
  return (
    <ul className="ext-list" aria-label="Plugins">
      {plugins.map((x) => {
        const theirs = off.includes(x.name) && !mine.includes(x.name);
        const waiting = x.status === "needs approval";
        return (
          <li key={x.name}>
            <div>
              <b>{visible(x.name)}</b> <OriginChip origin={x.origin} />
              {waiting && <span className="st attn">Waits for your approval</span>}
              {theirs && <p className="d">Turned off by this project.</p>}
            </div>
            {waiting ? (
              <ReviewButton name={x.name} to={`plugin:${x.name}`} />
            ) : (
              <button
                type="button"
                role="switch"
                className="switch"
                aria-checked={!off.includes(x.name)}
                aria-label={`Use the plugin ${visible(x.name)}`}
                disabled={!!blocked || theirs}
                title={blocked ?? undefined}
                onClick={(e) => save(mine.includes(x.name) ? mine.filter((n) => n !== x.name) : [...mine, x.name], e.nativeEvent)}
              >
                <span />
              </button>
            )}
          </li>
        );
      })}
      {missing.map((n) => (
        <li key={n}>
          <div>
            <b>{visible(n)}</b> <span className="st">Not installed now</span>
          </div>
          <button type="button" className="btn btn-ghost btn-sm" aria-label={`Remove ${visible(n)}`} disabled={!!blocked} onClick={(e) => save(mine.filter((x) => x !== n), e.nativeEvent)}>
            Remove
          </button>
        </li>
      ))}
    </ul>
  );
}

/** The "Install a skill" row's button: opens the sheet in place of the section's body. */
export function InstallSkill({ blocked }: RowControlProps) {
  return (
    <button type="button" className="btn btn-secondary btn-sm" disabled={!!blocked} title={blocked ?? undefined} onClick={() => openSheet("skills", InstallSheet)}>
      Install a skill
    </button>
  );
}

const hostWords = (e: unknown) => (e instanceof RpcError ? e.message.replace(/^settings: /, "") : refusalText(e));

/** `hae skills install` from the page: where it is, then what the check found and the files, then Install (gated as
 * Review's approve is). Installing approves nothing: the skill then waits in Review. */
function InstallSheet({ blocked }: SheetProps) {
  const [source, setSource] = useTyped("source", "");
  const [plan, setPlan] = useState<SkillInstallPlan | null>(null);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState("");
  const asked = useRef(0); // only the answer to what is asked now lands (T128-001)
  const end = useRef<HTMLParagraphElement>(null);
  const gate = useAddGate(plan?.hash ?? "", end, plan);

  const ask = async (hash: string | undefined) => {
    const c = controller?.client;
    if (!c) return setProblem("This page is not connected to Haecceity.");
    const n = ++asked.current;
    setBusy(true);
    setProblem("");
    try {
      const r = await skillInstall(c, { source: source.trim(), ...(hash ? { hash } : {}) });
      if (n !== asked.current) return;
      setPlan(r.plan ?? null);
      if (r.installed) {
        setDone(r.installed);
        // The open chat reads its skills again, so this one shows in Review; a reload approves nothing (SK5).
        await commandFor(controller!, "skills", "reload").catch(() => {});
        void loadSettings(controller!);
      }
    } catch (e) {
      if (n === asked.current) setProblem(hostWords(e));
    } finally {
      if (n === asked.current) setBusy(false);
    }
  };
  const edit = (v: string) => {
    asked.current++;
    setSource(v);
    setPlan(null);
    setBusy(false);
    setProblem("");
  };
  return (
    <>
      <Back word="Skills and plugins" onBack={closeSheet} />
      <Heading text="Install a skill" />
      {done ? (
        <>
          <p className="panel-note" role="status">
            Installed {visible(done)}. It is not used until you approve it in Review.
          </p>
          <div className="detail-actions">
            <button type="button" className="btn btn-ghost" onClick={closeSheet}>
              Done
            </button>
            <span className="grow" />
            <button type="button" className="btn btn-primary" onClick={() => review(`skill:${done}`)}>
              Review it
            </button>
          </div>
        </>
      ) : (
        <>
          <p className="lede">It is fetched and checked first; you then see what it holds.</p>
          <div className="st-field">
            <label htmlFor="skill-source">Where it is</label>
            <input
              id="skill-source"
              className="field st-text mono"
              value={source}
              spellCheck={false}
              autoComplete="off"
              aria-describedby="skill-source-hint"
              onChange={(e) => edit(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && !busy && !blocked && source.trim() && trustedOk(e.nativeEvent) && void ask(undefined)}
            />
            <span className="fine2" id="skill-source-hint">
              A folder's whole path, owner/repo/path on GitHub, official/…, skills-sh/…, or the https address of a SKILL.md.
            </span>
          </div>
          <button type="button" className="btn btn-secondary btn-sm" disabled={!!blocked || busy || !source.trim()} onClick={(e) => trustedOk(e.nativeEvent) && void ask(undefined)}>
            {busy && !plan ? "Looking…" : "Look"}
          </button>
          {problem && (
            <p className="page-error" role="alert">
              {visible(problem)}
            </p>
          )}
          {plan && (
            <>
              <h3>{visible(plan.name)}</h3>
              <p className="d">From {visible(plan.from)}</p>
              <h3>Its files</h3>
              <ul className="st-items" aria-label="Its files">
                {plan.files.map((f, i) => (
                  <li key={i} className="st-item">
                    <span className="st-item-v mono">{visible(f)}</span>
                  </li>
                ))}
              </ul>
              <h3>What the check found</h3>
              {plan.findings.length ? (
                <ul className="st-means">
                  {plan.findings.map((f, i) => (
                    <li key={i}>{visible(f)}</li>
                  ))}
                </ul>
              ) : (
                <p className="fine2">Nothing.</p>
              )}
              <p className="fine2">The check is a help for your decision, not a proof that the skill is safe.</p>
              {plan.refused && (
                <p className="page-error" role="alert">
                  The check found something dangerous, so it is not installed.
                </p>
              )}
              <p className="end-rule" ref={end}>
                End of what it holds
              </p>
              {!plan.refused && (
                <>
                  <div className="detail-actions">
                    <button type="button" className="btn btn-ghost" onClick={closeSheet}>
                      Cancel
                    </button>
                    <span className="grow" />
                    <Gated gate={gate} className="btn btn-primary" describedBy="skill-why" blocked={!!blocked || busy} onAct={() => void ask(plan.hash)}>
                      Install {visible(plan.name)}
                    </Gated>
                  </div>
                  <p className="reason cat-reason" id="skill-why" role="status">
                    {gate.reason()?.replace("to approve", "to continue") ?? ""}
                  </p>
                </>
              )}
            </>
          )}
        </>
      )}
    </>
  );
}
