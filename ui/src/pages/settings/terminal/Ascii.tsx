// Terminal › Plain characters (SETTINGS-UI.md §9.7, the approved mock): Automatic · Always · Never on the generic
// choice. The setting is a switch that may be absent (`tui.ascii`: absent is Automatic, the terminal decides), so
// Automatic removes the key, Always writes true, Never false. Owner: ST6r.
import type { JsonValue, SettingRow } from "../../../gen";
import { Control, Fact } from "../controls";
import { wordsFor } from "../Row";
import { change, notes } from "../save";
import type { RowControlProps } from "../sections";

const OF = (v: JsonValue): "auto" | "always" | "never" => (v === true ? "always" : v === false ? "never" : "auto");
const TO = { auto: undefined, always: true, never: false } as const;

export function Ascii({ section, row, host, env, blocked }: RowControlProps) {
  if (!host) return null;
  if (host.kind.kind !== "bool" || host.class === "never" || host.origin === "imported" || host.origin === "plugin") return <Fact row={host} def={row} env={env} />;
  const shown: SettingRow = { ...host, kind: { kind: "choice", values: ["auto", "always", "never"] }, value: OF(host.value), default: OF(host.default), ...(host.mine === undefined ? {} : { mine: OF(host.mine) }) };
  const onChange = (v: JsonValue | undefined, e: { isTrusted: boolean }) => {
    const value = TO[v as keyof typeof TO];
    if (value === undefined && (host.mine === undefined || host.mine === null)) return; // already Automatic
    void change([{ row: host, ...(value === undefined ? {} : { value }) }], e, { from: section, ...wordsFor(env), reset: value === undefined });
  };
  const refuse = (text: string) => notes.setState((n) => ({ ...n, [host.key]: { kind: "refused", text } }));
  return <Control row={shown} def={row} env={env} blocked={blocked} onChange={onChange} onRefuse={refuse} />;
}
