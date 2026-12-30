// The entry list and the sheet frame (map-SETTINGS §3 S), for the sections whose value is a list of entries: the list,
// one entry's sheet (each row saves by itself; Remove closes it only on its own answer, T135-002) and the form of a new
// entry (nothing is sent until Next, which sends the whole entry as one change). Every name and line is shown as text.
import { useEffect, type ReactNode } from "react";
import type { JsonValue, SettingRow } from "../../../gen";
import { useStore } from "../../../state/store";
import { visible } from "../../../text/visible";
import { Back, Heading } from "../catalog/Catalog";
import { blankRow, type Origin } from "../data";
import { OriginChip, Row, wordsFor, type ControlEnv } from "../Row";
import { change, notes } from "../save";
import { rowDomId, type RowDef } from "../sections";
import type { SettingsTab } from "../../../state/dialogs";
import { useDraft } from "../sheet";

/** A whole entry of a map as one change's row: the host checks it against what it served this window. */
export const wholeEntry = (map: string, id: string): SettingRow => blankRow([...map.split("."), id], `${map}.*`, { kind: "opaque" });

export interface Entry {
  id: string;
  /** What it is, in one line. */
  line: string;
  origin?: Origin;
  /** Absent for one that is not changed here (a project's, a plugin's). */
  onOpen?: () => void;
  /** At the right in place of Open: a switch, or Review for one that waits. */
  right?: ReactNode;
}

export function EntryList({ label, entries, empty, add, onAdd, blocked }: { label: string; entries: Entry[]; empty: string; add: string; onAdd: () => void; blocked: string | null }) {
  return (
    <>
      {entries.length ? (
        <ul className="ext-list" aria-label={label}>
          {entries.map((e) => (
            <li key={e.id}>
              <div>
                {e.onOpen ? (
                  <button type="button" className="st-link" onClick={e.onOpen}>
                    {visible(e.id)}
                  </button>
                ) : (
                  <b>{visible(e.id)}</b>
                )}{" "}
                {e.origin && e.origin !== "default" && <OriginChip origin={e.origin} />}
                <p className="d">{visible(e.line)}</p>
              </div>
              {e.right ??
                (e.onOpen && (
                  <button type="button" className="btn btn-secondary btn-sm" aria-label={`Open ${visible(e.id)}`} onClick={e.onOpen}>
                    Open
                  </button>
                ))}
            </li>
          ))}
        </ul>
      ) : (
        <p className="fine2">{empty}</p>
      )}
      <button type="button" className="btn btn-secondary btn-sm" disabled={!!blocked} title={blocked ?? undefined} onClick={onAdd}>
        {add}
      </button>
    </>
  );
}

export interface SheetRow {
  def: RowDef;
  host: SettingRow | undefined;
}

export function EntrySheet({ section, back, onBack, title, line, rows, more = [], remove, env, blocked }: { section: SettingsTab; back: string; onBack: () => void; title: string; line: string; rows: SheetRow[]; more?: SheetRow[]; remove?: { map: string; id: string }; env: ControlEnv; blocked: string | null }) {
  const removal = useRemoval(section, remove, env, onBack);
  const draw = ({ def, host }: SheetRow) => <Row key={def.id} id={rowDomId(section, def.id)} section={section} row={def} host={host} env={env} blocked={blocked} />;
  return (
    <>
      <Back word={back} onBack={onBack} />
      <Heading text={visible(title)} />
      <p className="lede">{visible(line)}</p>
      {rows.map(draw)}
      {more.length > 0 && (
        <details className="st-more">
          <summary>More</summary>
          {more.map(draw)}
        </details>
      )}
      {remove && <RemoveButton id={remove.id} removal={removal} blocked={blocked} />}
    </>
  );
}

/** Removes a whole entry, and leaves its sheet only on the answer to that (T135-002). Call it where it stays mounted:
 * the entry's rows are gone before the answer is drawn. */
export function useRemoval(section: SettingsTab, entry: { map: string; id: string } | undefined, env: ControlEnv, onBack: () => void) {
  const key = entry ? wholeEntry(entry.map, entry.id).key : "";
  const note = useStore(notes, (n) => n[key]);
  const [asked, setAsked] = useDraft("remove", "");
  useEffect(() => {
    if (asked === key && note?.kind === "saved") onBack();
  }, [note]);
  return {
    asked: !!key && asked === key,
    refused: asked === key && note?.kind === "refused" ? note.text : null,
    remove: (gesture: { isTrusted: boolean }) => {
      if (!entry) return;
      forget(key);
      setAsked(key);
      void change([{ row: wholeEntry(entry.map, entry.id) }], gesture, { from: section, words: wordsFor(env).words, label: () => entry.id });
    },
  };
}

/** The sheet's Remove, with the host's refusal above it, or why it cannot be pressed now (`why`). */
export function RemoveButton({ id, removal, blocked, why }: { id: string; removal: ReturnType<typeof useRemoval>; blocked: string | null; why?: string | null }) {
  return (
    <>
      {removal.refused && (
        <p className="page-error" role="alert">
          {visible(removal.refused)}
        </p>
      )}
      {why && <p className="fine2">{why}</p>}
      <div className="detail-actions">
        <button type="button" className="btn btn-secondary" disabled={!!blocked || !!why} title={blocked ?? why ?? undefined} onClick={(e) => removal.remove(e.nativeEvent)}>
          Remove {visible(id)}
        </button>
      </div>
    </>
  );
}

/** An earlier answer is not the answer to what is asked now. */
const forget = (key: string) =>
  notes.setState((all) => {
    const { [key]: _, ...rest } = all;
    return rest;
  });

/** What Next sends, or why it sends nothing. */
export type Asked = { map: string; id: string; value: JsonValue } | string;

export function NewEntry({ section, back, onBack, title, children, ask, onDone, env }: { section: SettingsTab; back: string; onBack: () => void; title: string; children: ReactNode; ask: () => Asked; onDone: () => void; env: ControlEnv }) {
  const [asked, setAsked] = useDraft("asked", "");
  const [problem, setProblem] = useDraft("problem", "");
  const note = useStore(notes, (n) => (asked ? n[asked] : undefined));
  useEffect(() => {
    if (note?.kind === "saved") onDone();
  }, [note]);
  // The button's own click (also the one a browser makes for Enter), never the form's submit event, which a script's
  // `requestSubmit()` makes as trusted as a person's.
  const next = (gesture: { isTrusted: boolean }) => {
    const a = ask();
    if (typeof a === "string") return setProblem(a);
    const row = wholeEntry(a.map, a.id);
    forget(row.key);
    setProblem("");
    setAsked(row.key);
    void change([{ row, value: a.value }], gesture, { from: section, words: wordsFor(env).words, label: () => a.id });
  };
  const refused = problem || (note?.kind === "refused" ? note.text : "");
  return (
    <form onSubmit={(e) => e.preventDefault()} noValidate>
      <Back word={back} onBack={onBack} />
      <Heading text={title} />
      {children}
      {refused && (
        <p className="page-error" role="alert">
          {visible(refused)}
        </p>
      )}
      <div className="detail-actions">
        <button type="button" className="btn btn-ghost" onClick={onBack}>
          Cancel
        </button>
        <span className="grow" />
        <button
          type="submit"
          className="btn btn-primary"
          onClick={(e) => {
            e.preventDefault();
            next(e.nativeEvent);
          }}
        >
          Next
        </button>
      </div>
    </form>
  );
}
