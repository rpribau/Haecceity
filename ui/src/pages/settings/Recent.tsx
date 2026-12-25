// Settings › Overview › Recent changes and "Since you last looked" (SETTINGS-UI.md §6.5, `[A8]`, §19.2): the host's log
// as text, newest first: when, the setting, before → after, where from, Undo. An entry the host says cannot be undone
// (a secret, a scrubbed value, a key that changed again) says so; an undo of a looser value asks first (`[A12]`: the
// host answers a confirmation). "Keep it" is `settings/seen`: it quiets this page only.
import { useState, type MouseEvent } from "react";
import type { SettingsLogEntry, SettingsSurface } from "../../gen";
import type { SettingsTab } from "../../state/dialogs";
import { useStore } from "../../state/store";
import { visible } from "../../text/visible";
import { settingsData } from "./data";
import { keepIt, undo, type Labeller, type Worder } from "./save";
import { labelOf } from "./sections";

const FROM: Record<SettingsSurface, string> = { web: "this page", tui: "the terminal", cli: "a command" };
const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/** In a sentence: "today at 09:12", "on Tuesday at 14:02", "on 21 Dec at 14:02". */
export function whenSaid(ms: number, now = Date.now()): string {
  const [day, time] = [when(ms, now).replace(/ \d\d:\d\d$/, ""), when(ms, now).slice(-5)];
  return day === "Today" || day === "Yesterday" ? `${day.toLowerCase()} at ${time}` : `on ${day} at ${time}`;
}

/** "Today 09:12", "Yesterday 17:40", "Tuesday 14:02", "21 Dec 14:02". */
export function when(ms: number, now = Date.now()): string {
  const d = new Date(ms);
  const time = d.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
  const day = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const ago = Math.round((day(new Date(now)) - day(d)) / 86_400_000);
  if (ago === 0) return `Today ${time}`;
  if (ago === 1) return `Yesterday ${time}`;
  if (ago > 1 && ago < 7) return `${DAYS[d.getDay()]} ${time}`;
  return `${d.toLocaleDateString("en-GB", { day: "numeric", month: "short" })} ${time}`;
}

type Ctx = { label: Labeller; words: Worder };

/** One change of an entry in words: its setting's label, before → after. */
function changeWords(e: SettingsLogEntry, ctx: Ctx): { label: string; values: string } {
  const rows = settingsData.getState().host?.rows ?? [];
  const parts = e.changes.map((c) => {
    const row = rows.find((r) => r.key === c.key);
    const label = row ? ctx.label(row) : labelOf(c.key, c.key);
    // `null` is "the file held none": the built-in value, as the row shows it.
    const say = (v: unknown) => (c.hidden ? (v === null ? "Not set" : "Set") : row ? ctx.words(row, (v ?? row.default) as never) : v === null ? "None" : typeof v === "string" ? visible(v) : Array.isArray(v) ? visible(v.join(" ")) : "a value");
    return { label, values: `${say(c.old)} → ${say(c.new)}` };
  });
  return { label: [...new Set(parts.map((p) => p.label))].join(", "), values: parts.map((p) => p.values).join("; ") };
}

export function Since({ entries, ctx }: { entries: SettingsLogEntry[]; ctx: Ctx }) {
  const [said, setSaid] = useState<string | null>(null);
  if (!entries.length) return said ? <p className="save-note" role="status">{said}</p> : null;
  const keep = (e: MouseEvent<HTMLButtonElement>) => void keepIt(entries.map((x) => x.id), e.nativeEvent).then(setSaid);
  return (
    <div className="st-since" role="status">
      <p>
        <b>Since you last looked: </b>
        {entries.map((e, i) => {
          const c = changeWords(e, ctx);
          return <span key={e.id}>{`${i ? " " : ""}${c.label} was changed (${c.values}) ${whenSaid(e.at_ms)}, from ${FROM[e.surface]}.`}</span>;
        })}
      </p>
      <div className="st-since-acts">
        {entries.length === 1 && entries[0]!.can_undo && (
          <button type="button" className="btn btn-secondary btn-sm" onClick={(e) => void undo(entries[0]!.id, e.nativeEvent, { ...ctx, from: "overview" }).then(setSaid)}>
            Undo
          </button>
        )}
        <button type="button" className="btn btn-ghost btn-sm" onClick={keep}>
          Keep it
        </button>
      </div>
    </div>
  );
}

export function Recent({ ctx, from }: { ctx: Ctx; from: SettingsTab }) {
  const recent = useStore(settingsData, (s) => s.host?.recent ?? []);
  const [all, setAll] = useState(false);
  const [said, setSaid] = useState<string | null>(null);
  const undone = new Set(recent.flatMap((e) => (e.undoes != null ? [e.undoes] : [])));
  const list = all ? recent : recent.slice(0, 5);
  return (
    <section aria-labelledby="recent-h">
      <h3 id="recent-h">Recent changes</h3>
      {list.length === 0 ? (
        <p className="empty-line">No change yet. Every change to your settings, from this page, the terminal or a command, is listed here.</p>
      ) : (
        <table className="rules st-log">
          <thead>
            <tr>
              <th scope="col">When</th>
              <th scope="col">Setting</th>
              <th scope="col">Before → after</th>
              <th scope="col">From</th>
              <th scope="col">
                <span className="visually-hidden">Undo</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {list.map((e) => {
              const c = changeWords(e, ctx);
              return (
                <tr key={e.id}>
                  <td className="st-q">{when(e.at_ms)}</td>
                  <td>
                    {c.label}
                    {e.weakening && <span className="st attn">less careful</span>}
                  </td>
                  <td>{c.values}</td>
                  <td className="st-q">{FROM[e.surface]}</td>
                  <td className="st-acts">
                    {undone.has(e.id) ? (
                      <span className="st-q">Undone</span>
                    ) : e.undoes != null ? (
                      <span className="st-q">An undo</span>
                    ) : !e.can_undo ? (
                      <span className="st-q">Cannot be undone</span>
                    ) : (
                      <button type="button" className="btn btn-ghost btn-sm" aria-label={`Undo ${c.label}`} onClick={(ev) => void undo(e.id, ev.nativeEvent, { ...ctx, from }).then(setSaid)}>
                        Undo
                      </button>
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
      {said && (
        <p className="save-note" role="status">
          {said}
        </p>
      )}
      {recent.length > 5 && (
        <div className="detail-actions">
          <button type="button" className="btn btn-ghost btn-sm" aria-expanded={all} onClick={() => setAll(!all)}>
            {all ? "Show fewer" : "Show all"}
          </button>
        </div>
      )}
    </section>
  );
}
