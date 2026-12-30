// Settings › Isolation (map-SETTINGS §3 N8, `[A4]`): the page only tightens. "Turn it on" when the isolation is off,
// "Move inside" for each thing started outside it; nothing here opens the wall. The host serves both rows as never
// changed and takes exactly these two directions.
import "./safety.css";
import type { JsonValue } from "../../../gen";
import { useStore } from "../../../state/store";
import { visible } from "../../../text/visible";
import { settingOf, settingsData } from "../data";
import { ORIGIN_WORDS } from "../origins";
import { show, wordsFor } from "../Row";
import type { RowControlProps } from "../sections";
import { saveShown } from "./save";

/** An older host has no `settings/*`: its `/config` value, to read. */
function Legacy({ name }: { name: string }) {
  const setting = useStore(settingsData, (s) => settingOf(s, name));
  return setting ? <span className="sval">{visible(show(name, setting.value))}</span> : null;
}

export function TurnOn({ row, host, env, blocked }: RowControlProps) {
  if (!host) return <Legacy name={row.key!} />;
  const off = host.value === "off";
  return (
    <span className="st-stack-r">
      <span className="st-q">{off ? "Off" : "On"}</span>
      {off && (
        <button type="button" className="btn btn-secondary btn-sm" disabled={!!blocked} title={blocked ?? undefined} onClick={(e) => void saveShown(host, "on", e.nativeEvent, row.label, wordsFor(env).words)}>
          Turn it on
        </button>
      )}
    </span>
  );
}

const strings = (v: JsonValue | null | undefined) => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : []);

export function MoveInside({ row, host, env, blocked }: RowControlProps) {
  if (!host) return <Legacy name={row.key!} />;
  const used = strings(host.value);
  const mine = strings(host.mine ?? host.default);
  if (!used.length) return <span className="st-q">Nothing. Everything the agent starts is inside the isolation.</span>;
  return (
    <ul className="st-items" aria-label={row.label}>
      {used.map((name) => (
        <li key={name} className="st-item">
          <span className="st-item-v mono">{visible(name)}</span>
          {mine.includes(name) ? (
            <button
              type="button"
              className="btn btn-secondary btn-sm"
              aria-label={`Move inside: ${visible(name)}`}
              disabled={!!blocked}
              title={blocked ?? undefined}
              onClick={(e) => void saveShown(host, mine.filter((x) => x !== name), e.nativeEvent, row.label, wordsFor(env).words)}
            >
              Move inside
            </button>
          ) : (
            <span className="origin">{ORIGIN_WORDS[host.origin]}</span>
          )}
        </li>
      ))}
    </ul>
  );
}
