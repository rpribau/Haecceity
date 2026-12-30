// One control per kind of setting (SETTINGS-UI.md §8.2 `SettingKind`, §19.4), drawn from the host's row: a switch, a
// choice, a number with its unit and range (and its 0 word, [A9]), text, long text, a model, a list of models, an
// agent, a list, yes-no-or-automatic, names and values, a program. A kind with no control here (rules, a nested value) shows its value in words; names with secret values are listed, never edited. Each control reports a change with the
// event that caused it; `save.ts` checks that the event is a person's. Every value from the host is shown as text.
import { useCallback, useRef, useState, type FocusEvent, type KeyboardEvent, type ReactNode } from "react";
import type { AgentInfo, JsonValue, ModelChoice, SettingKind, SettingRow } from "../../../gen";
import { findModel, modelName, nameOf, providerName } from "../../../state/models";
import { visible } from "../../../text/visible";
import type { RowDef } from "../sections";
import { ORIGIN_WORDS } from "../origins";
import { SCALE, unitWord, valueWords } from "../words";
import { Pairs, Words } from "./maps";

export interface ControlEnv {
  models: ModelChoice[];
  agents: AgentInfo[];
}

export interface ControlProps {
  row: SettingRow;
  def: RowDef;
  env: ControlEnv;
  /** Why nothing can be saved now (a file state, the connection); the control is disabled with it as its title. */
  blocked: string | null;
  /** A new value (`undefined`: back to the default), with the event that asked for it. */
  onChange: (value: JsonValue | undefined, event: { isTrusted: boolean }) => void;
  /** A value outside the control's range, refused here with nothing sent. */
  onRefuse: (text: string) => void;
}

type Of<K extends SettingKind["kind"]> = Extract<SettingKind, { kind: K }>;

const n = (v: number) => v.toLocaleString("en-US");

/** Arrow keys move along a radio group (WAI-ARIA radio pattern); the choice is made by Enter, Space or a click. */
export function arrows(e: KeyboardEvent<HTMLButtonElement>) {
  if (!["ArrowRight", "ArrowLeft", "ArrowDown", "ArrowUp"].includes(e.key)) return;
  e.preventDefault();
  const all = [...(e.currentTarget.parentElement?.querySelectorAll<HTMLButtonElement>("[role=radio]") ?? [])];
  const at = all.indexOf(e.currentTarget);
  const step = e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : all.length - 1;
  all[(at + step) % all.length]?.focus();
}

/** A field saves when the person leaves it only if the person changed it (T85-007, P4: the blur a script causes is a
 * trusted event). Leaving for the row's own Reset saves nothing: Reset writes. */
function useLeave(restore: () => void, onRefuse: (text: string) => void) {
  const typed = useRef(false);
  // T89-014: a script's `execCommand` makes a trusted `input` too. A person's edit has a trusted `beforeinput`
  // (typing, paste, drop, dictation), or comes while their key or pointer is down (a number's arrows do not).
  const hand = useRef(false);
  const watch = useCallback((el: HTMLInputElement | null) => {
    if (!el) return;
    const lift = () => (hand.current = false);
    const down = (e: Event) => {
      if (!e.isTrusted) return;
      hand.current = true;
      if (e.type === "pointerdown") window.addEventListener("pointerup", lift, { once: true, capture: true });
      else setTimeout(lift, 0);
    };
    const types = ["beforeinput", "keydown", "pointerdown"];
    for (const t of types) el.addEventListener(t, down);
    return () => types.forEach((t) => el.removeEventListener(t, down));
  }, []);
  return {
    watch,
    changed: (e: { nativeEvent: { isTrusted: boolean } }) => (typed.current = e.nativeEvent.isTrusted && hand.current),
    leave(e: FocusEvent<HTMLElement>, unchanged: boolean, commit: (e: { isTrusted: boolean }) => void) {
      if (unchanged) return;
      const to = e.relatedTarget as HTMLElement | null;
      if (to?.dataset.reset !== undefined && to.closest("[data-row]") === e.target.closest("[data-row]")) return restore();
      if (typed.current) return commit(e.nativeEvent);
      restore();
      onRefuse("Not saved: only a click or a key of yours changes a setting.");
    },
  };
}

function Switch({ row, def, blocked, onChange }: ControlProps) {
  const on = row.value === true || row.value === "on" || row.value === "turn_end";
  const next = row.kind.kind === "choice" ? (row.kind.values.find((v) => (on ? v === "off" : v !== "off")) ?? !on) : !on;
  return (
    <button type="button" role="switch" className="switch" aria-checked={on} aria-label={def.label} disabled={!!blocked} title={blocked ?? undefined} onClick={(e) => onChange(next, e.nativeEvent)}>
      <span />
    </button>
  );
}

/** The yes-or-no rows that may also be unset, "Automatic": the model's own or the agent's (§3 N1). */
const TRI = new Set(["models.*.parallel_tool_calls", "models.*.preserve_reasoning_in_history", "models.*.think_tags", "models.*.images", "agent.*.enable_thinking", "agent.*.parallel_tool_calls", "agent.*.instructions"]);

function Tri({ row, def, blocked, onChange }: ControlProps) {
  const current = row.value === true ? "on" : row.value === false ? "off" : "auto";
  const words = { auto: def.none ?? "Automatic", on: "On", off: "Off" };
  return (
    <div className="seg st-seg" role="radiogroup" aria-label={def.label}>
      {(["auto", "on", "off"] as const).map((v) => (
        <button key={v} type="button" role="radio" aria-checked={v === current} tabIndex={v === current ? 0 : -1} disabled={!!blocked} title={blocked ?? undefined} onKeyDown={arrows} onClick={(e) => v !== current && onChange(v === "auto" ? undefined : v === "on", e.nativeEvent)}>
          {words[v]}
        </button>
      ))}
    </div>
  );
}

function Choice({ row, def, blocked, onChange }: ControlProps) {
  const values = (row.kind as Of<"choice">).values;
  const current = typeof row.value === "string" ? row.value : (values.find((v) => valueWords(row, v, def) === def.none) ?? values[0]);
  const word = (v: string) => valueWords(row, v, def);
  const line = (v: string) => (Array.isArray(def.choices?.[v]) ? (def.choices![v] as [string, string])[1] : null);
  const lines = values.some((v) => line(v));
  if (row.pattern === "models.*.reasoning") {
    return (
      <select className="select" aria-label={def.label} value={typeof row.value === "string" ? row.value : ""} disabled={!!blocked} title={blocked ?? undefined} onChange={(e) => onChange(e.target.value || undefined, e.nativeEvent)}>
        <option value="">{def.none ?? "Automatic"}</option>
        {values.map((v) => (
          <option key={v} value={v}>
            {word(v)}
          </option>
        ))}
      </select>
    );
  }
  if (values.length > 6) {
    return (
      <select className="select" aria-label={def.label} value={current} disabled={!!blocked} title={blocked ?? undefined} onChange={(e) => onChange(e.target.value, e.nativeEvent)}>
        {values.map((v) => (
          <option key={v} value={v}>
            {word(v)}
          </option>
        ))}
      </select>
    );
  }
  return (
    <div className={lines ? "st-choices" : "seg st-seg"} role="radiogroup" aria-label={def.label}>
      {values.map((v) => (
        <button key={v} type="button" role="radio" className={lines ? "st-choice" : undefined} aria-checked={v === current} tabIndex={v === current ? 0 : -1} disabled={!!blocked} title={blocked ?? undefined} onKeyDown={arrows} onClick={(e) => v !== current && onChange(v, e.nativeEvent)}>
          {lines ? (
            <>
              <span className="st-radio" aria-hidden="true" />
              <span>
                <b>{word(v)}</b>
                {line(v) && <span className="st-line">{line(v)}</span>}
              </span>
            </>
          ) : (
            word(v)
          )}
        </button>
      ))}
    </div>
  );
}

function NumberControl({ row, def, blocked, onChange, onRefuse }: ControlProps) {
  const kind = row.kind as Of<"int"> | Of<"float">;
  const int = kind.kind === "int";
  const scale = int ? (SCALE[kind.unit] ?? 1) : 1;
  const unit = int ? unitWord(kind.unit, 2) : "";
  const min = int && kind.zero ? Math.max(kind.min, 1) : kind.min;
  const [lo, hi] = [min / scale, kind.max / scale];
  const zero = int && kind.zero ? (def.zero ?? (kind.zero === "no_limit" ? "No limit" : "Off")) : null;
  const isZero = zero !== null && row.value === 0;
  const shown = typeof row.value === "number" && !isZero ? String(row.value / scale) : "";
  const [text, setText] = useState(shown);
  const [was, setWas] = useState(shown);
  if (shown !== was) {
    setWas(shown);
    setText(shown);
  }
  const commit = (e: { isTrusted: boolean }) => {
    const raw = text.trim();
    if (raw === shown) return;
    if (raw === "") return onChange(undefined, e); // empty is back to the default (D6)
    const x = Number(raw);
    if (!Number.isFinite(x) || x < lo || x > hi || (int && !Number.isInteger(x * scale))) {
      setText(shown);
      return onRefuse(`${def.label} takes ${n(lo)} to ${n(hi)}${unit ? ` ${unit}` : ""}${zero ? `, or ${zero}` : ""}. Nothing was saved.`);
    }
    onChange(int ? Math.round(x * scale) : x, e);
  };
  const { watch, changed, leave } = useLeave(() => setText(shown), onRefuse);
  const field = (
    <input
      ref={watch}
      className="field st-num"
      type="number"
      inputMode={int ? "numeric" : "decimal"}
      min={lo}
      max={hi}
      step={int ? 1 : 0.1}
      value={isZero ? "" : text}
      placeholder={row.value === null || row.value === undefined ? (def.none ?? "") : ""}
      disabled={!!blocked || isZero}
      title={blocked ?? undefined}
      aria-label={`${def.label}${unit ? `, in ${unit}` : ""}`}
      onChange={(e) => (changed(e), setText(e.target.value))}
      onBlur={(e) => leave(e, text.trim() === shown, commit)}
      onKeyDown={(e) => e.key === "Enter" && commit(e.nativeEvent)}
    />
  );
  return (
    <span className="st-numwrap">
      {zero && (
        <div className="seg" role="radiogroup" aria-label={def.label}>
          <button type="button" role="radio" aria-checked={isZero} tabIndex={isZero ? 0 : -1} disabled={!!blocked} onKeyDown={arrows} onClick={(e) => !isZero && onChange(0, e.nativeEvent)}>
            {zero}
          </button>
          <button type="button" role="radio" aria-checked={!isZero} tabIndex={isZero ? -1 : 0} disabled={!!blocked} onKeyDown={arrows} onClick={(e) => isZero && onChange(typeof row.default === "number" && row.default !== 0 ? row.default : Math.max(kind.min, 1), e.nativeEvent)}>
            {def.zero ? "After" : "At most"}
          </button>
        </div>
      )}
      {field}
      {unit && <span className="st-unit">{unit}</span>}
      {!zero && <span className="st-range">{`${n(lo)} to ${n(hi)}`}</span>}
    </span>
  );
}

function TextControl({ row, def, blocked, onChange, onRefuse }: ControlProps) {
  const long = row.kind.kind === "long_text";
  const shown = typeof row.value === "string" ? row.value : "";
  const [text, setText] = useState(shown);
  const [was, setWas] = useState(shown);
  if (shown !== was) {
    setWas(shown);
    setText(shown);
  }
  const max = "max" in row.kind ? row.kind.max : undefined;
  const commit = (e: { isTrusted: boolean }) => {
    const v = long ? text : text.trim();
    if (v !== shown) onChange(v === "" ? undefined : v, e);
  };
  const { watch, changed, leave } = useLeave(() => setText(shown), onRefuse);
  if (long) {
    return (
      <div className="st-stack">
        <textarea className="field st-long" rows={4} maxLength={max} value={text} disabled={!!blocked} title={blocked ?? undefined} aria-label={def.label} onChange={(e) => setText(e.target.value)} />
        <button type="button" className="btn btn-secondary btn-sm" disabled={!!blocked || text === shown} onClick={(e) => commit(e.nativeEvent)}>
          Save
        </button>
      </div>
    );
  }
  return (
    <input
      ref={watch}
      className="field st-text"
      value={text}
      maxLength={max}
      placeholder={def.none ?? def.example ?? ""}
      spellCheck={false}
      autoComplete="off"
      disabled={!!blocked}
      title={blocked ?? undefined}
      aria-label={def.label}
      onChange={(e) => (changed(e), setText(e.target.value))}
      onBlur={(e) => leave(e, text.trim() === shown, commit)}
      onKeyDown={(e) => e.key === "Enter" && commit(e.nativeEvent)}
    />
  );
}

/** Models as `<option>`s under one `<optgroup>` per provider, named as people read them (UIB1). */
function ModelOptions({ models }: { models: ModelChoice[] }) {
  const groups: [string, ModelChoice[]][] = [];
  for (const m of models) {
    const last = groups[groups.length - 1];
    if (last && last[1][0]!.provider === m.provider) last[1].push(m);
    else groups.push([m.provider, [m]]);
  }
  return groups.map(([provider, rows]) => (
    <optgroup key={provider} label={providerName(provider)}>
      {rows.map((m) => (
        <option key={m.id} value={m.id}>
          {modelName(m)}
        </option>
      ))}
    </optgroup>
  ));
}

function ModelControl({ row, def, env, blocked, onChange }: ControlProps) {
  const current = typeof row.value === "string" ? row.value : "";
  const listed = current && findModel(env.models, current);
  return (
    <select className="select" aria-label={def.label} value={listed ? listed.id : current} disabled={!!blocked} title={blocked ?? undefined} onChange={(e) => onChange(e.target.value === "" ? null : e.target.value, e.nativeEvent)}>
      {(row.kind as Of<"model">).nullable && <option value="">{def.none ?? "The chat's model"}</option>}
      {current && !listed && <option value={current}>{visible(current)}</option>}
      <ModelOptions models={env.models} />
    </select>
  );
}

function AgentControl({ row, def, env, blocked, onChange }: ControlProps) {
  const current = typeof row.value === "string" ? row.value : "";
  const names = env.agents.filter((a) => a.name !== "plan" || current === "plan").map((a) => a.name);
  return (
    <select className="select" aria-label={def.label} value={current} disabled={!!blocked} title={blocked ?? undefined} onChange={(e) => onChange(e.target.value === "" ? null : e.target.value, e.nativeEvent)}>
      <option value="">{def.none ?? "Build"}</option>
      {current && !names.includes(current) && <option value={current}>{visible(current)}</option>}
      {names.map((a) => (
        <option key={a} value={a}>
          {visible(a)}
        </option>
      ))}
    </select>
  );
}

const swap = (l: string[], a: number, b: number) => {
  const c = [...l];
  [c[a], c[b]] = [c[b]!, c[a]!];
  return c;
};

/** A list of names or patterns with Remove and Add; a list of models is ordered (↑ ↓) and adds from the models. */
function ListControl({ row, def, env, blocked, onChange, onRefuse }: ControlProps) {
  const strings = (v: JsonValue | null | undefined) => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : []);
  // The person's own entries are edited; what a project (or a launch) adds is shown and stays theirs (F3).
  const list = strings(row.mine ?? row.default);
  const others = strings(row.value).filter((x) => !list.includes(x));
  const models = row.kind.kind === "models";
  const max = (row.kind as Of<"list"> | Of<"models">).max;
  const itemMax = row.kind.kind === "list" ? row.kind.item_max : 512;
  const [text, setText] = useState("");
  const word = (x: string) => visible(models ? nameOf(env.models, x) : x);
  const add = (v: string, e: { isTrusted: boolean }) => {
    const x = v.trim();
    if (!x) return;
    if (list.includes(x) || others.includes(x)) return onRefuse(`${word(x)} is in the list already.`);
    if (x.length > itemMax) return onRefuse(`${def.label} takes entries of at most ${n(itemMax)} characters. Nothing was saved.`);
    setText("");
    onChange([...list, x], e);
  };
  const rest = models ? env.models.filter((m) => ![...list, ...others].some((id) => findModel([m], id))) : [];
  return (
    <div className="st-list">
      {list.length ? (
        <ol className={`st-items${models ? " ordered" : ""}`} aria-label={def.label}>
          {list.map((x, i) => (
            <li key={x} className="st-item">
              {models && <span className="st-n">{i + 1}</span>}
              <span className={`st-item-v${models ? "" : " mono"}`} title={visible(x)}>
                {word(x)}
              </span>
              {models && (
                <>
                  <button type="button" className="icon-btn icon-btn-sm st-arrow" aria-label={`Move ${word(x)} up`} title="Move up" disabled={i === 0 || !!blocked} onClick={(e) => onChange(swap(list, i, i - 1), e.nativeEvent)}>
                    ↑
                  </button>
                  <button type="button" className="icon-btn icon-btn-sm st-arrow" aria-label={`Move ${word(x)} down`} title="Move down" disabled={i === list.length - 1 || !!blocked} onClick={(e) => onChange(swap(list, i, i + 1), e.nativeEvent)}>
                    ↓
                  </button>
                </>
              )}
              <button type="button" className="btn btn-ghost btn-sm" aria-label={`Remove ${word(x)}`} disabled={!!blocked} onClick={(e) => onChange(list.filter((_, j) => j !== i), e.nativeEvent)}>
                Remove
              </button>
            </li>
          ))}
        </ol>
      ) : (
        !others.length && <p className="st-none">{def.none ?? "None"}</p>
      )}
      {others.length > 0 && (
        <ul className="st-items" aria-label={`${def.label}, not yours`}>
          {others.map((x) => (
            <li key={x} className="st-item">
              <span className={`st-item-v${models ? "" : " mono"}`} title={visible(x)}>
                {word(x)}
              </span>
              <span className="origin project">{ORIGIN_WORDS[row.origin]}</span>
            </li>
          ))}
        </ul>
      )}
      {list.length < max &&
        (models ? (
          rest.length > 0 && (
            <select className="select" aria-label={`Add to ${def.label}`} value="" disabled={!!blocked} title={blocked ?? undefined} onChange={(e) => e.target.value && add(e.target.value, e.nativeEvent)}>
              <option value="">Add…</option>
              <ModelOptions models={rest} />
            </select>
          )
        ) : (
          <span className="st-add">
            <input className="field st-text mono" value={text} placeholder={def.example} spellCheck={false} autoComplete="off" aria-label={`Add to ${def.label}`} disabled={!!blocked} onChange={(e) => setText(e.target.value)} onKeyDown={(e) => e.key === "Enter" && add(text, e.nativeEvent)} />
            <button type="button" className="btn btn-secondary btn-sm" disabled={!!blocked || !text.trim()} onClick={(e) => add(text, e.nativeEvent)}>
              Add
            </button>
          </span>
        ))}
    </div>
  );
}

/** The value in words, for a kind with no control here, a row not in the page yet, or one this page never changes. */
export function Fact({ row, def, env }: Pick<ControlProps, "row" | "def" | "env">): ReactNode {
  const v = row.value;
  const nested = row.kind.kind === "opaque" && v !== null && typeof v === "object";
  if (row.kind.kind === "secret_map" && Array.isArray(v) && v.length) {
    const unset = "unset" in row ? (row.unset ?? []) : [];
    return (
      <ul className="st-items" aria-label={def.label}>
        {v.map((name) => (
          <li key={String(name)} className="st-item">
            <span className="st-item-v mono">{visible(String(name))}</span>
            <span className="origin">{unset.includes(String(name)) ? "Not set" : "Set"}</span>
          </li>
        ))}
      </ul>
    );
  }
  return <span className="sval">{nested ? "This value has parts this page does not edit." : valueWords(row, v, def, env.models)}</span>;
}

/** Origins whose value is not the person's: editing what is drawn from them would copy it into their file. */
const NOT_YOURS = new Set(["project", "hae_config", "hae_config_content", "command_line"]);

/** The row a field starts from: the person's own value, else the built-in one where someone else sets it (F3). What
 * is used is said under the row. */
export function yours(row: SettingRow): SettingRow {
  const value = row.mine !== undefined ? row.mine : NOT_YOURS.has(row.origin) ? row.default : row.value;
  return { ...row, value };
}

/** The control of a row by its kind. A list and a map read the person's own entries themselves; a program already set
 * is only shown. */
export function Control(given: ControlProps): ReactNode {
  const whole = ["list", "models", "map", "words"].includes(given.row.kind.kind);
  const props = whole ? given : { ...given, row: yours(given.row) };
  switch (props.row.kind.kind) {
    case "bool":
      return TRI.has(props.row.pattern) ? <Tri {...props} /> : <Switch {...props} />;
    case "choice": {
      const v = props.row.kind.values;
      return v.length === 2 && v.includes("off") && (v.includes("on") || v.includes("turn_end")) ? <Switch {...props} /> : <Choice {...props} />;
    }
    case "int":
    case "float":
      return <NumberControl {...props} />;
    case "text":
    case "long_text":
    case "path":
      return <TextControl {...props} />;
    case "model":
      return <ModelControl {...props} />;
    case "agent":
      return <AgentControl {...props} />;
    case "models":
    case "list":
      return <ListControl {...props} />;
    case "map":
      return <Pairs {...props} />;
    case "words":
      return <Words {...props} />;
    default:
      return <Fact {...props} />;
  }
}
