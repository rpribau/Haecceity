// Web › Where it searches (SETTINGS-UI.md §9.4 "Sources", with [A15]): every source of the registry, a switch each,
// drawn by the generic switch. The list is `/web sources` (the core escapes each string); a source your settings already
// name has the host's row; any other is a new entry of the map `web.sources`, written with the `absent` mark the host
// takes for a new entry (ST2). A source that needs a key says so; its key is not typed here ([A15], step 1b). Owner: ST6r.
import { useEffect, useState } from "react";
import type { JsonValue, SettingRow } from "../../../gen";
import { commandFor } from "../../../state/app";
import { useStore } from "../../../state/store";
import { controller } from "../../../start";
import { visible } from "../../../text/visible";
import { Control } from "../controls";
import { settingsData } from "../data";
import { wordsFor } from "../Row";
import { change, notes, undo } from "../save";
import type { RowControlProps } from "../sections";
import "./sources.css";

export interface Source {
  id: string;
  title: string;
  enabled: boolean;
  state: string;
}

/** `/web sources`'s data: each entry with a string id; anything else is dropped. */
export function parseSources(data: unknown): Source[] {
  const list = (data as { sources?: unknown } | null)?.sources;
  if (!Array.isArray(list)) return [];
  return list.flatMap((s) => {
    const o = (s ?? {}) as Record<string, unknown>;
    if (typeof o.id !== "string" || !o.id) return [];
    return [{ id: o.id, title: typeof o.title === "string" && o.title ? o.title : o.id, enabled: o.enabled !== false, state: typeof o.state === "string" ? o.state : "ok" }];
  });
}

/** The state in the person's words: never a variable's name ("needs a key: GITHUB_TOKEN is not set"). */
export function stateWords(state: string): string | null {
  if (state === "ok") return null;
  return state.startsWith("needs a key") ? "Needs a key" : "Not usable now";
}

/** The row a source's switch writes: the host's when your settings name it, else a new entry of the map. */
export function sourceRow(rows: SettingRow[], maps: { key: string; page: boolean; fields: { name: string; class: SettingRow["class"] }[] }[], s: Source): SettingRow | null {
  const key = `web.sources.${s.id}.enabled`;
  const own = rows.find((r) => r.key === key);
  // A source is on unless something turns it off: the built-in value of a source's switch is On (the table's defaults
  // name no source, so the host serves none for it).
  if (own) return own.value === null || own.default === null ? { ...own, value: own.value ?? s.enabled, default: own.default ?? true } : own;
  const map = maps.find((m) => m.key === "web.sources");
  const field = map?.fields.find((f) => f.name === "enabled");
  if (!map?.page || !field) return null;
  return { key, path: ["web", "sources", s.id, "enabled"], pattern: "web.sources.*.enabled", kind: { kind: "bool" }, class: field.class, applies: "next_start", value: s.enabled, default: true, h: "absent", origin: "default", project: "restrict", page: true };
}

export function Sources({ section, row, env, blocked }: RowControlProps) {
  const [list, setList] = useState<Source[] | null>(null);
  const [failed, setFailed] = useState(false);
  const host = useStore(settingsData, (s) => s.host);
  const all = useStore(notes, (n) => n);
  useEffect(() => {
    if (!controller) return setFailed(true);
    let live = true;
    commandFor(controller, "web", "sources").then(
      (r) => live && (r.is_error ? setFailed(true) : setList(parseSources(r.data))),
      () => live && setFailed(true),
    );
    return () => {
      live = false;
    };
  }, []);
  if (failed) return <span className="sval">The list of sources did not load.</span>;
  if (!list) return <span className="sval">Reading the sources…</span>;
  if (!list.length) return <span className="sval">None</span>;
  const words = wordsFor(env);
  const set = (r: SettingRow, value: JsonValue | undefined, e: { isTrusted: boolean }) => void change([{ row: r, ...(value === undefined ? {} : { value }) }], e, { from: section, ...words });
  const refuse = (key: string) => (text: string) => notes.setState((n) => ({ ...n, [key]: { kind: "refused", text } }));
  return (
    <ul className="st-mini st-sources" aria-label={row.label}>
      {list.map((s) => {
        const r = host && sourceRow(host.rows, host.maps, s);
        const state = stateWords(s.state);
        const note = all[`web.sources.${s.id}.enabled`];
        return (
          <li key={s.id}>
            <span>
              {visible(s.title)}
              {state && <span className="st-q"> · {state}</span>}
            </span>
            {r ? <Control row={r} def={{ ...row, label: visible(s.title) }} env={env} blocked={blocked} onChange={(v, e) => set(r, v, e)} onRefuse={refuse(r.key)} /> : <span className="sval">{s.enabled ? "On" : "Off"}</span>}
            {note && (
              <p className={note.kind === "saved" ? "save-note" : "save-note swarn"} role="status">
                {note.text}
                {note.entry !== undefined && (
                  <button type="button" className="btn btn-ghost btn-sm" onClick={(e) => void undo(note.entry!, e.nativeEvent, { from: section, ...words })}>
                    Undo
                  </button>
                )}
              </p>
            )}
          </li>
        );
      })}
    </ul>
  );
}
