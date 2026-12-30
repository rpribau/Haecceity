// Settings › Permissions: your rules and the rules of an agent (map-SETTINGS §3 N4). The person's own rules are added,
// moved and removed here; a project's and Haecceity's own are listed as they are. Each write is the whole value, one
// `change` of save.ts, which the host classes and confirms. Every name and pattern is text of a file: drawn through
// `visible`, sent back as it was read.
import "./safety.css";
import { useEffect, useRef, useState } from "react";
import type { JsonValue, SettingRow } from "../../../gen";
import { useStore } from "../../../state/store";
import { visible } from "../../../text/visible";
import { absentRow, settingsData, type RuleRow } from "../data";
import { Rules } from "../Permissions";
import { OriginChip, Row } from "../Row";
import { notes } from "../save";
import { rowDomId, type RowControlProps, type RowDef } from "../sections";
import { useDraft } from "../sheet";
import { addRule, COMMON, DOES, moveRule, readRules, ruleWords, sameRule, toolWords, writeRules, type Action, type Rule } from "./rules";
import { saveShown } from "./save";

const YOURS: RowDef = { id: "permission", label: "Your rules", meaning: "Read after the mode; the last rule that matches wins. A project's rules can only add asks and refusals.", key: "permission" };
const AGENTS: RowDef = { id: "agent.permission", label: "Rules of an agent", meaning: "Read after your rules, for this agent only.", key: "agent.*.permission" };

const EXAMPLES: Record<string, string> = { bash: "git push *", edit: "src/*", read: "*.pem", webfetch: "https://example.com/*" };
/** A server's tool as a rule names it (`hae_mcp::tool_name`). */
const serverName = (s: string) => s.replace(/[^a-zA-Z0-9_-]/g, "_");

interface Draft {
  tool: string;
  server: string;
  name: string;
  pattern: string;
  /** The rule asked for: the pattern is cleared once it is in the list. */
  sent: Rule | null;
}

function AddRule({ row, rules, blocked, onAdd }: { row: SettingRow; rules: Rule[]; blocked: string | null; onAdd: (next: Rule[], e: { isTrusted: boolean }) => void }) {
  const servers = useStore(settingsData, (s) => s.mcp) ?? [];
  // Kept past the host's confirmation, which takes the editor's place. The fields read their own state: the page's
  // stores tell React a frame late, which moves the caret of a field bound to one.
  const [kept, keep] = useDraft<Draft>(`rule:${row.key}`, { tool: "bash", server: "", name: "", pattern: "", sent: null });
  const [draft, setDraft] = useState(kept);
  const set = (p: Partial<Draft>) => {
    setDraft({ ...draft, ...p });
    keep({ ...draft, ...p });
  };
  const listed = JSON.stringify(rules);
  useEffect(() => {
    const sent = draft.sent;
    if (sent && rules.some((r) => sameRule(r, sent) && r.action === sent.action)) set({ pattern: "", sent: null });
  }, [listed]);
  const refuse = (text: string) => notes.setState((n) => ({ ...n, [row.key]: { kind: "refused", text } }));
  const add = (action: Action, e: { isTrusted: boolean }) => {
    const permission = draft.tool === "server" ? draft.server : draft.tool === "other" ? draft.name.trim() : draft.tool;
    if (!permission) return refuse(draft.tool === "server" ? "Choose the server's tool." : "Type the tool's name.");
    const rule = { permission, pattern: draft.pattern.trim() || "*", action };
    const next = addRule(rules, rule);
    if (typeof next === "string") return refuse(next);
    set({ sent: rule });
    onAdd(next, e);
  };
  const off = { disabled: !!blocked, title: blocked ?? undefined };
  const withTools = servers.filter((s) => s.tools.length);
  return (
    <fieldset className="st-addrule">
      <legend>Add a rule</legend>
      <label>
        <span>Tool</span>
        <select className="select" value={draft.tool} {...off} onChange={(e) => set({ tool: e.target.value })}>
          {COMMON.map((t) => (
            <option key={t} value={t}>
              {toolWords(t)}
            </option>
          ))}
          {withTools.length > 0 && <option value="server">A server's tool…</option>}
          <option value="other">Another tool, by name…</option>
        </select>
      </label>
      {draft.tool === "server" && (
        <label>
          <span>The server's tool</span>
          <select className="select" value={draft.server} {...off} onChange={(e) => set({ server: e.target.value })}>
            <option value="">Choose…</option>
            {withTools.map((s) => (
              <optgroup key={s.server} label={visible(s.server)}>
                <option value={`${serverName(s.server)}_*`}>{`Every tool of ${visible(s.server)}`}</option>
                {s.tools.map((t) => (
                  <option key={t} value={t}>
                    {visible(t)}
                  </option>
                ))}
              </optgroup>
            ))}
          </select>
        </label>
      )}
      {draft.tool === "other" && (
        <label>
          <span>Its name</span>
          <input className="field mono st-text" value={draft.name} spellCheck={false} autoComplete="off" {...off} onChange={(e) => set({ name: e.target.value })} />
        </label>
      )}
      <label>
        <span>What matches (empty: everything)</span>
        <input className="field mono st-text" value={draft.pattern} placeholder={EXAMPLES[draft.tool]} spellCheck={false} autoComplete="off" {...off} onChange={(e) => set({ pattern: e.target.value })} />
      </label>
      <span className="st-add">
        <button type="button" className="btn btn-secondary btn-sm" {...off} onClick={(e) => add("ask", e.nativeEvent)}>
          {DOES.ask}
        </button>
        <button type="button" className="btn btn-secondary btn-sm" {...off} onClick={(e) => add("deny", e.nativeEvent)}>
          {DOES.deny}
        </button>
        <button type="button" className="btn btn-ghost btn-sm" {...off} onClick={(e) => add("allow", e.nativeEvent)}>
          {DOES.allow}…
        </button>
      </span>
    </fieldset>
  );
}

/** Under the row: your rules with their buttons, what else is in force, and "Add a rule". */
function Editor({ host, row, blocked }: RowControlProps) {
  const permissions = useStore(settingsData, (s) => s.permissions);
  const box = useRef<HTMLDivElement>(null);
  const [said, setSaid] = useState("");
  const agent = host && host.path.length === 3 ? host.path[1]! : null;
  const inForce: RuleRow[] = (agent === null ? permissions?.rules : permissions?.agent === agent ? permissions.agentRules : undefined) ?? [];
  // A host with no `settings/*`: what is in force, to read.
  if (!host) return <Rules rules={inForce} label={row.label} />;
  const never = host.class === "never";
  const held = (never ? host.value : (host.mine ?? host.default)) as JsonValue | undefined;
  const rules = readRules(held);
  const others = inForce.filter((r) => r.origin !== "user");
  const save = (next: Rule[], e: { isTrusted: boolean }) => {
    const value = writeRules(next, held);
    if (value === null) {
      notes.setState((n) => ({ ...n, [host.key]: { kind: "refused", text: "A tool's rules stay together in your settings, each said once. Nothing was saved." } }));
      return Promise.resolve("refused" as const);
    }
    return saveShown(host, value, e, row.label, (r, v) => (v === r.this_chat ? "the rules it started with" : "the list with this project's limits"));
  };
  /** Back to where the person was, once the new list is drawn. */
  const focus = (...selectors: string[]) =>
    setTimeout(() => {
      for (const s of selectors) {
        const el = box.current?.querySelector<HTMLButtonElement>(s);
        if (el && !el.disabled) return el.focus();
      }
    }, 0);
  const move = async (i: number, by: -1 | 1, e: { isTrusted: boolean }) => {
    const [rule, past] = [rules![i]!, rules![i + by]!];
    const next = moveRule(rules!, i, by);
    if ((await save(next, e)) !== "saved") return;
    const way = by < 0 ? "up" : "down";
    setSaid(rule.permission === past.permission ? `${ruleWords(rule)} moved ${way}.` : `The rules of “${toolWords(rule.permission)}” moved ${way}, past those of “${toolWords(past.permission)}”.`);
    const at = `[data-at="${next.findIndex((r) => sameRule(r, rule))}"]`;
    focus(`${at} [data-do="${way}"]`, `${at} button:not(:disabled)`);
  };
  const remove = async (i: number, e: { isTrusted: boolean }) => {
    const next = rules!.filter((_, j) => j !== i);
    if ((await save(next, e)) === "saved") focus(`[data-at="${Math.min(i, next.length - 1)}"] [data-do="remove"]`, ".st-addrule select");
  };
  return (
    <div className="st-rules" ref={box}>
      {rules === null ? (
        <p className="fine2">This value has parts this page does not edit.</p>
      ) : !rules.length ? (
        <p className="fine2">None of yours: the mode decides.</p>
      ) : (
        <table className="rules" aria-label={row.label}>
          <caption>In the order they apply. The last one that matches wins.</caption>
          <thead>
            <tr>
              <th scope="col">Tool</th>
              <th scope="col">What</th>
              <th scope="col">Does</th>
              <th scope="col">From</th>
              <th scope="col">
                <span className="visually-hidden">Change</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {rules.map((r, i) => {
              const name = visible(ruleWords(r));
              return (
                <tr key={`${r.permission}\u0000${r.pattern}`} data-at={i}>
                  <td>{visible(toolWords(r.permission))}</td>
                  <td className={r.pattern === "*" ? undefined : "mono"}>{r.pattern === "*" ? "everything" : visible(r.pattern)}</td>
                  <td className={`act-${r.action}`}>{DOES[r.action]}</td>
                  <td>
                    <OriginChip origin="user" />
                  </td>
                  <td className="st-rulebtns">
                    {!never && (
                      <>
                        <button type="button" className="icon-btn icon-btn-sm st-arrow" data-do="up" aria-label={`Move up: ${name}`} title="Move up" disabled={i === 0 || !!blocked} onClick={(e) => void move(i, -1, e.nativeEvent)}>
                          ↑
                        </button>
                        <button type="button" className="icon-btn icon-btn-sm st-arrow" data-do="down" aria-label={`Move down: ${name}`} title="Move down" disabled={i === rules.length - 1 || !!blocked} onClick={(e) => void move(i, 1, e.nativeEvent)}>
                          ↓
                        </button>
                        <button type="button" className="btn btn-ghost btn-sm" data-do="remove" aria-label={`Remove: ${name}`} disabled={!!blocked} title={blocked ?? undefined} onClick={(e) => void remove(i, e.nativeEvent)}>
                          Remove
                        </button>
                      </>
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
      <p className="visually-hidden" aria-live="polite">
        {visible(said)}
      </p>
      {others.length > 0 && (
        <>
          <h3 className="sub3">Also in force</h3>
          <Rules rules={others} label={`${row.label}: from elsewhere`} />
        </>
      )}
      {agent === null && permissions && permissions.floor.length > 0 && (
        <details className="st-more">
          <summary>Haecceity's own rules</summary>
          <Rules rules={permissions.floor.map((rule) => ({ rule, project: false, origin: null, path: null }))} label="Haecceity's own rules" />
        </details>
      )}
      {rules !== null && !never && (
        <>
          <AddRule key={host.key} row={host} rules={rules} blocked={blocked} onAdd={(next, e) => void save(next, e)} />
          <p className="fine2">A change here writes your whole list again: notes written between these rules in your settings are not kept.</p>
        </>
      )}
    </div>
  );
}

function RulesRow({ section, def, host, env, blocked }: Omit<RowControlProps, "row"> & { def: RowDef }) {
  // A project's rules are listed under the row as they are, so the row speaks of yours only: its value in words is a
  // list of tool names, which the row's "this project sets" and "this chat still uses" lines cannot say.
  let mine = host;
  if (host) {
    const { this_chat: _, ...rest } = host;
    mine = { ...rest, origin: host.mine === undefined || host.mine === null ? "default" : "user" };
  }
  return <Row id={`${rowDomId(section, def.id)}-row`} section={section} row={{ ...def, below: Editor }} host={mine} env={env} blocked={blocked} value={<></>} />;
}

export function YourRules({ section, env, blocked }: RowControlProps) {
  const host = useStore(settingsData, (s) => s.host?.rows.find((r) => r.key === "permission"));
  return <RulesRow section={section} def={YOURS} host={host} env={env} blocked={blocked} />;
}

export function AgentRules({ section, env, blocked }: RowControlProps) {
  const data = useStore(settingsData, (s) => s);
  const [chosen, setChosen] = useDraft("rules-agent", "");
  // `plan` is a mode, not an agent whose rules are read.
  const written = (data.host?.rows ?? []).filter((r) => r.pattern === AGENTS.key).map((r) => r.path[1]!);
  const names = [...new Set([...env.agents.map((a) => a.name), ...written, ...(chosen ? [chosen] : [])])].filter((n) => n !== "plan").sort();
  const current = [chosen, data.permissions?.agent ?? ""].find((n) => names.includes(n)) ?? names[0];
  const host = current === undefined ? undefined : absentRow(data, "agent", current, "permission");
  if (!host) return null;
  return (
    <>
      <label className="st-agentpick">
        <span>Rules of which agent</span>
        <select className="select" value={current} onChange={(e) => setChosen(e.target.value)}>
          {names.map((n) => (
            <option key={n} value={n}>
              {visible(n)}
            </option>
          ))}
        </select>
      </label>
      <RulesRow key={current} section={section} def={AGENTS} host={host} env={env} blocked={blocked} />
    </>
  );
}
