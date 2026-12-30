// Names and values (§3 N2) and a program with its arguments (N3): the two values that are written whole, so each has one
// Save. Extra fields of a model, a provider's settings, helpers per provider; a language server's program.
import { useState } from "react";
import type { JsonValue } from "../../../gen";
import { providerName } from "../../../state/models";
import { visible } from "../../../text/visible";
import { ProgramFields } from "./program";
import type { ControlProps } from "./index";

type Pair = { name: string; text: string };

const NUMBER = /^-?(\d+|\d*\.\d+)([eE][+-]?\d+)?$/;

/** What a typed value is: true and false, a number, else text; quotes keep it text. */
export function readValue(text: string): string | number | boolean {
  if (text === "true" || text === "false") return text === "true";
  if (NUMBER.test(text) && Number.isFinite(Number(text))) return Number(text);
  return text.length > 1 && text.startsWith('"') && text.endsWith('"') ? text.slice(1, -1) : text;
}

const shownText = (v: JsonValue) => (typeof v === "string" && (v.startsWith('"') || readValue(v) !== v) ? `"${v}"` : String(v));
const kindWord = (text: string) => (text === "" ? "" : { boolean: "yes or no", number: "a number", string: "text" }[typeof readValue(text) as "boolean" | "number" | "string"]);

/** A value the page cannot send back: a nested part, a file or a variable named, or one the host hid. */
const sealed = (v: JsonValue) => typeof v === "object" || (typeof v === "string" && /\{(env|file):|\[hidden\]/.test(v));

const pairsOf = (v: JsonValue | undefined | null): Pair[] => Object.entries((v ?? {}) as Record<string, JsonValue>).map(([name, x]) => ({ name, text: shownText(x) }));

/** `subagents.parallel_by_provider`: names are providers, values a whole number. */
const NUMBERS: Record<string, [number, number]> = { "subagents.parallel_by_provider": [1, 8] };

export function Pairs({ row, def, env, blocked, onChange, onRefuse }: ControlProps) {
  const held = (row.mine ?? row.default ?? {}) as Record<string, JsonValue>;
  const served = JSON.stringify(held);
  const [rows, setRows] = useState(() => pairsOf(held));
  const [was, setWas] = useState(served);
  if (served !== was) {
    setWas(served);
    setRows(pairsOf(held));
  }
  const max = row.kind.kind === "map" ? row.kind.max : 32;
  const range = NUMBERS[row.pattern];
  if (Object.values(held).some(sealed)) return <span className="sval">This value has parts this page does not edit.</span>;
  const changed = JSON.stringify(rows) !== JSON.stringify(pairsOf(held));
  const set = (i: number, p: Partial<Pair>) => setRows(rows.map((r, j) => (j === i ? { ...r, ...p } : r)));
  const add = () => rows.length < max && setRows([...rows, { name: "", text: "" }]);
  const save = (e: { isTrusted: boolean }) => {
    const out: Record<string, JsonValue> = {};
    for (const [i, r] of rows.entries()) {
      const name = r.name.trim();
      if (!name) return onRefuse(`Line ${i + 1} has no name. Nothing was saved.`);
      if (name in out) return onRefuse(`${visible(name)} is there twice. Nothing was saved.`);
      const value = readValue(r.text);
      if (range && (typeof value !== "number" || !Number.isInteger(value) || value < range[0] || value > range[1])) return onRefuse(`${def.label} takes ${range[0]} to ${range[1]}. Nothing was saved.`);
      out[name] = value;
    }
    onChange(rows.length ? out : undefined, e);
  };
  const names = range ? [...new Set([...env.models.map((m) => m.provider), ...Object.keys(held)])].sort() : null;
  return (
    <div className="st-list st-pairs">
      {rows.length === 0 && <p className="st-none">{def.none ?? "None"}</p>}
      {rows.map((r, i) => (
        <span key={i} className="st-pair">
          {names ? (
            <select className="select" aria-label={`Name ${i + 1}`} value={r.name} disabled={!!blocked} onChange={(e) => set(i, { name: e.target.value })}>
              <option value="">Choose…</option>
              {names.map((n) => (
                <option key={n} value={n}>
                  {providerName(n)}
                </option>
              ))}
            </select>
          ) : (
            <input className="field mono st-text" aria-label={`Name ${i + 1}`} value={r.name} spellCheck={false} autoComplete="off" disabled={!!blocked} onChange={(e) => set(i, { name: e.target.value })} />
          )}
          <input
            className="field mono st-text"
            aria-label={`Value ${i + 1}`}
            value={r.text}
            inputMode={range ? "numeric" : undefined}
            spellCheck={false}
            autoComplete="off"
            disabled={!!blocked}
            onChange={(e) => set(i, { text: e.target.value })}
            onKeyDown={(e) => e.key === "Enter" && i === rows.length - 1 && add()}
          />
          {!range && <span className="st-range">{kindWord(r.text)}</span>}
          <button type="button" className="btn btn-ghost btn-sm" aria-label={`Remove ${visible(r.name) || `line ${i + 1}`}`} disabled={!!blocked} onClick={() => setRows(rows.filter((_, j) => j !== i))}>
            Remove
          </button>
        </span>
      ))}
      {changed && <p className="st-none">Not saved yet</p>}
      <span className="st-add">
        <button type="button" className="btn btn-ghost btn-sm" disabled={!!blocked || rows.length >= max} onClick={add}>
          Add
        </button>
        <button type="button" className="btn btn-secondary btn-sm" disabled={!!blocked || !changed} onClick={(e) => save(e.nativeEvent)}>
          Save
        </button>
      </span>
    </div>
  );
}

export function Words({ row, def, blocked, onChange, onRefuse }: ControlProps) {
  const held = Array.isArray(row.value) ? row.value.filter((v): v is string => typeof v === "string") : [];
  const [program, setProgram] = useState("");
  const [args, setArgs] = useState<string[]>([]);
  // Set once: the host never changes a server's program in place (its invariant).
  if (held.length) {
    return (
      <div className="st-list">
        <span className="sval mono">{visible(held.join(" "))}</span>
        <p className="st-none">A server's address or program is not changed in place: remove it and add it again.</p>
      </div>
    );
  }
  return (
    <div className="st-list">
      <ProgramFields id={`words-${row.key}`} label={def.label} program={program} setProgram={setProgram} args={args} setArgs={setArgs} disabled={!!blocked} />
      <button
        type="button"
        className="btn btn-secondary btn-sm"
        disabled={!!blocked || !program.trim()}
        onClick={(e) => (program.trim() ? onChange([program.trim(), ...args.map((a) => a.trim()).filter(Boolean)], e.nativeEvent) : onRefuse("Type the program's name, or where it is."))}
      >
        Save
      </button>
    </div>
  );
}
