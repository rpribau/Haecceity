// One row anatomy for every setting (UI-DESIGN-2 §5.3.3): the label and one line of meaning; on the right the
// control or the value; under it the config key, the origin chip and, for what the page cannot change, the exact
// change with Copy. Every value is config or project text: shown through `visible`, never as markup.
import { useState, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import type { ModelChoice, AgentInfo, PermissionMode } from "../../gen";
import { toast } from "../../state/app";
import { findModel, modelName, nameOf, providerName } from "../../state/models";
import { visible } from "../../text/visible";
import type { Origin, Setting } from "./data";
import { saveSetting, snippetOf, type Json, type SaveResult } from "./save";
import { USER_CONFIG, type RowDef } from "./sections";

/** The chip's word for each origin, and its tooltip when the server names no file. */
const ORIGIN_WORDS: Record<Origin, [string, string]> = {
  default: ["Default", "Built into Haecceity"],
  user: ["Your config", USER_CONFIG],
  mcp_list: ["Your MCP list", "~/.config/hae/mcp.json (written by hae mcp add)"],
  hae_config: ["HAE_CONFIG", "The file named by HAE_CONFIG"],
  plugin: ["Plugin", "A plugin's config"],
  imported: ["Imported", "An MCP file of another tool in this project"],
  project: ["Project", "This project's config (a project may only restrict)"],
  hae_config_content: ["Environment", "HAE_CONFIG_CONTENT"],
  command_line: ["Command line", "How hae serve was started"],
};
const PAGE_ORIGIN = {
  chat: ["This chat", "This chat's own; new chats start from your config"],
  browser: ["This browser", "Kept in this browser only"],
  profile: ["Model profile", "Haecceity's measured profile for this model"],
  command_line: ["Command line", "How hae serve was started"],
} as const;
export type PageOrigin = keyof typeof PAGE_ORIGIN;

const TONE: Partial<Record<Origin, string>> = { user: "mine", mcp_list: "mine", project: "project", imported: "project" };

/** The origin chip: one word; the tooltip (and the accessible name) names the file. */
export function OriginChip({ origin, path }: { origin: Origin | PageOrigin; path?: string | null }) {
  const page = origin in PAGE_ORIGIN && !(origin in ORIGIN_WORDS);
  const [word, where] = page ? PAGE_ORIGIN[origin as PageOrigin] : ORIGIN_WORDS[origin as Origin];
  const tone = page ? (origin === "chat" || origin === "browser" ? "local" : "") : (TONE[origin as Origin] ?? "");
  const file = path ? visible(path) : where;
  return (
    <span className={`origin ${tone}`} title={file}>
      {word}
      <span className="visually-hidden">: {file}</span>
    </span>
  );
}

const NULL_WORDS: Record<string, string> = {
  model: "the provider's default",
  default_agent: "build",
  "tui.permission_mode": "Manual",
  "knowledge.model.model": "the session's model",
  "compaction.reserved_tokens": "the model's output cap",
  "provider.requests_per_minute": "no limit",
};

const n = (v: number) => v.toLocaleString("en-US");

function unit(key: string, v: number): string {
  if (key.endsWith("_ms")) return v % 1000 === 0 ? `${n(v / 1000)} s` : `${n(v)} ms`;
  if (key.endsWith("bytes")) return v >= 1048576 && v % 1048576 === 0 ? `${n(v / 1048576)} MB` : v >= 1024 && v % 1024 === 0 ? `${n(v / 1024)} KB` : `${n(v)} bytes`;
  if (key.includes("tokens")) return `${n(v)} tokens`;
  if (key.endsWith("chars")) return `${n(v)} characters`;
  if (key.endsWith("max_lines")) return `${n(v)} lines`;
  if (key.endsWith("max_files")) return `${n(v)} files`;
  if (key.endsWith("max_nodes")) return `${n(v)} nodes`;
  return n(v);
}

/** A config value in words, as the row shows it (never a secret: the server sends none). */
export function show(key: string, v: unknown): string {
  if (v === null || v === undefined) return NULL_WORDS[key] ?? "none";
  if (typeof v === "boolean") return v ? "On" : "Off";
  if (typeof v === "number") return unit(key, v);
  if (typeof v === "string") {
    if (key === "tui.permission_mode") return MODE_NAMES[v as PermissionMode] ?? v;
    if (key === "knowledge.model.mode") return v === "off" ? "Off" : "On";
    return v;
  }
  if (Array.isArray(v)) return v.length ? v.map((x) => (typeof x === "string" ? x : JSON.stringify(x))).join(", ") : "none";
  const o = v as Record<string, unknown>;
  if (typeof o.set === "boolean") return o.set ? "Set" : "Not set";
  return Object.keys(o).join(", ") || "none";
}

/** The exact change, with Copy. */
export function How({ word, text, file, open }: { word: string; text: string; file: string | null; open?: boolean }) {
  const copy = () => {
    void navigator.clipboard?.writeText(text).then(
      () => toast(file ? `Copied. Paste it into ${file}.` : "Copied."),
      () => toast("Copy did not work: select the text instead."),
    );
  };
  return (
    <details className="how" open={open || undefined}>
      <summary>{word}</summary>
      <code className="how-text">{visible(text)}</code>
      <button type="button" className="btn btn-ghost btn-sm" onClick={copy}>
        Copy
      </button>
      {file && <span className="how-file">in {visible(file)}</span>}
    </details>
  );
}

/** Models as `<option>`s under one `<optgroup>` per provider, named as people read them (UIB1). `current`, when an
 * alias of a row, takes that row's place so the select shows it. */
function ModelOptions({ models, current }: { models: ModelChoice[]; current?: string }) {
  const groups: [string, ModelChoice[]][] = [];
  for (const m of models) {
    const last = groups[groups.length - 1];
    if (last && last[1][0]!.provider === m.provider) last[1].push(m);
    else groups.push([m.provider, [m]]);
  }
  return groups.map(([provider, rows]) => (
    <optgroup key={provider} label={providerName(provider)}>
      {rows.map((m) => (
        <option key={m.id} value={current && m.id !== current && findModel([m], current) ? current : m.id}>
          {modelName(m)}
        </option>
      ))}
    </optgroup>
  ));
}

/** What the row's control needs from the page. */
export interface ControlEnv {
  models: ModelChoice[];
  agents: AgentInfo[];
  userFile: string;
}

/** The modes as names, capitalised (Design §10). */
export const MODE_NAMES: Record<PermissionMode, string> = { manual: "Manual", "accept-edits": "Accept edits", auto: "Auto", plan: "Plan", yolo: "YOLO" };
const MODES = (["manual", "accept-edits", "auto", "plan"] as const).map((m): [PermissionMode, string] => [m, MODE_NAMES[m]]);

/** S2's control for an allowlisted row. It shows the effective value; a change goes through `saveSetting` only on
 * a trusted gesture, and until the server can write, the control stays on the effective value (nothing was saved). */
function Control({ row, value, env, onResult }: { row: RowDef; value: unknown; env: ControlEnv; onResult: (r: SaveResult) => void }) {
  const save = (next: Json, e: { isTrusted: boolean }) => void saveSetting(row.save!, next, e, env.userFile).then(onResult);
  const label = row.label;
  switch (row.control) {
    case "toggle": {
      const on = row.save === "knowledge.model.mode" ? value !== "off" : value === true;
      const next: Json = row.save === "knowledge.model.mode" ? (on ? "off" : "turn_end") : !on;
      return (
        <button type="button" role="switch" className="switch" aria-checked={on} aria-label={label} onClick={(e: MouseEvent) => save(next, e.nativeEvent)}>
          <span />
        </button>
      );
    }
    case "modes": {
      const current = (value as PermissionMode | null) ?? "manual";
      const move = (e: KeyboardEvent<HTMLButtonElement>) => {
        if (e.key !== "ArrowRight" && e.key !== "ArrowLeft") return;
        e.preventDefault();
        const all = [...(e.currentTarget.parentElement?.querySelectorAll<HTMLButtonElement>("[role=radio]") ?? [])];
        const at = all.indexOf(e.currentTarget);
        all[(at + (e.key === "ArrowRight" ? 1 : all.length - 1)) % all.length]?.focus();
      };
      return (
        <div className="seg" role="radiogroup" aria-label={label}>
          {MODES.map(([mode, word]) => (
            <button key={mode} type="button" role="radio" aria-checked={mode === current} tabIndex={mode === current ? 0 : -1} onKeyDown={move} onClick={(e) => mode !== current && save(mode, e.nativeEvent)}>
              {word}
            </button>
          ))}
        </div>
      );
    }
    case "fallbacks":
    case "favorites": {
      // Fallbacks (at most 8) and favourites (at most 64) are the same list of model names (UIB1).
      const [noun, max] = row.control === "favorites" ? ["favourite", 64] : ["fallback", 8];
      const list = Array.isArray(value) ? value.filter((v): v is string => typeof v === "string") : [];
      const rest = env.models.filter((m) => !list.some((id) => findModel([m], id)));
      return (
        <div className="fallbacks">
          {list.map((m, i) => (
            <span key={m} className="fallback" title={visible(m)}>
              {nameOf(env.models, m)}
              <button type="button" className="btn btn-ghost btn-sm" aria-label={`Remove the ${noun} ${nameOf(env.models, m)}`} onClick={(e) => save(list.filter((_, j) => j !== i), e.nativeEvent)}>
                Remove
              </button>
            </span>
          ))}
          {rest.length > 0 && list.length < max && (
            <select className="select" aria-label={`Add a ${noun} model`} value="" onChange={(e) => e.target.value && save([...list, e.target.value], e.nativeEvent)}>
              <option value="">Add a {noun}…</option>
              <ModelOptions models={rest} />
            </select>
          )}
        </div>
      );
    }
    default: {
      const current = typeof value === "string" ? value : "";
      const empty: [string, string][] = row.control === "select-naming" ? [["", "the session's model"]] : row.control === "select-model" ? [["", "the default model"]] : [["", "build (the default)"]];
      const agents = row.control === "select-agent";
      const options: [string, string][] = [...empty, ...(agents ? env.agents.filter((a) => a.name !== "plan").map((a): [string, string] => [a.name, a.name]) : [])];
      // A model the list names by an alias (`claude-subscription/sonnet`) is shown on its own row's name.
      const listed = agents ? options.some(([v]) => v === current) : !!findModel(env.models, current);
      if (current && !listed) options.unshift([current, current]);
      return (
        <select className="select" aria-label={label} value={current} onChange={(e) => save(e.target.value === "" ? null : e.target.value, e.nativeEvent)}>
          {options.map(([v, word]) => (
            <option key={v} value={v}>
              {visible(word)}
            </option>
          ))}
          {!agents && <ModelOptions models={env.models} current={current} />}
        </select>
      );
    }
  }
}

export interface RowProps {
  section: string;
  /** After a save: read `/config` again (the origin becomes your config). */
  onSaved?: () => void;
  row: RowDef;
  /** The settings of `row.keys`, in order (missing when the server sent none). */
  settings: (Setting | undefined)[];
  env: ControlEnv;
  /** The right side when the row is not a key's value (a button, a computed value). */
  value?: ReactNode;
  /** Under the row: a table or a list. */
  extra?: ReactNode;
  /** A consequence the person must see (who receives the turn text). */
  important?: ReactNode;
  /** A problem with this value ("openrouter has no key"). */
  warn?: string | null;
  /** The row the palette or the search landed on. */
  flash?: boolean;
  id: string;
}

const CHANGE_WORDS: Record<string, string> = { save: "Or in the file", file: "Change in a file", command: "Change from a terminal" };

export function Row({ section, row, settings, env, value, extra, important, warn, flash, id, onSaved }: RowProps) {
  const [result, setResult] = useState<SaveResult | null>(null);
  const done = (r: SaveResult) => {
    setResult(r);
    if (r.saved) onSaved?.();
  };
  const undo = (e: MouseEvent<HTMLButtonElement>) => {
    if (result?.saved) void saveSetting(result.key, result.old, e.nativeEvent, env.userFile).then(done);
  };
  const known = settings.filter((s): s is Setting => s !== undefined);
  const effective = known.map((s) => show(s.key, s.value)).join(" · ");
  // The origin: the first key a layer set, else the default; unknown when the server sent none of the keys.
  const from = known.find((s) => s.origin !== "default") ?? known[0];
  const needsKeys = (row.keys?.length ?? 0) > 0;
  const how =
    row.change === "command"
      ? row.how
      : row.change === "file" || row.change === "save"
        ? known.length && known.every((s) => s.value !== null)
          ? snippetOf(known.map((s) => [s.key, s.value]))
          : row.how ?? (row.keys ? snippetOf(row.keys.map((k) => [k, null])) : undefined)
        : undefined;
  const fileOf = from?.origin === "project" && from.path ? `${env.userFile} (this value is from ${from.path})` : env.userFile;
  const right =
    row.save && row.control && known[0] ? (
      <Control row={row} value={known[0].value} env={env} onResult={done} />
    ) : (
      value ?? (needsKeys ? <span className="sval">{known.length ? visible(effective) : "not shown by this server"}</span> : null)
    );
  return (
    <div className={`srow${row.soon ? " soon" : ""}${flash ? " flash" : ""}`} id={id} data-row={row.id} data-section={section} tabIndex={-1}>
      <div className="sl">
        <b>{row.label}</b>
        {row.meaning && <p>{row.meaning}</p>}
        {important && <p className="imp">{important}</p>}
        {warn && <p className="swarn">{visible(warn)}</p>}
      </div>
      <div className="sc">
        {right}
      </div>
      <div className="sm">
        {row.keys?.length ? <code>{row.keys.join(" · ")}</code> : row.covers?.length && !row.block ? <code>{row.covers.join(" · ")}</code> : null}
        {row.pageOrigin ? (
          <OriginChip origin={row.pageOrigin} />
        ) : from ? (
          <OriginChip origin={from.origin} path={from.path} />
        ) : needsKeys ? (
          <span className="origin">from your config files (see Config files)</span>
        ) : null}
        {known.some((s) => s.thisChat !== undefined) && (
          <span className="this-chat">
            This chat still uses {visible(known.map((s) => show(s.key, s.thisChat !== undefined ? s.thisChat : s.value)).join(" · "))}
          </span>
        )}
        {row.soon && <span className="soon-tag">arrives with the web engine</span>}
        {how && <How word={result && !result.saved ? "In the file" : CHANGE_WORDS[row.change]!} text={result && !result.saved ? result.snippet : how} file={row.change === "command" ? null : row.soon ? env.userFile : fileOf} open={result !== null && !result.saved} />}
      </div>
      {result && (
        <p className={result.saved ? "save-note" : "save-note swarn"} role="status">
          {visible(result.text)}
          {result.saved && (
            <button type="button" className="btn btn-ghost btn-sm" onClick={undo}>
              Undo
            </button>
          )}
        </p>
      )}
      {extra}
    </div>
  );
}
