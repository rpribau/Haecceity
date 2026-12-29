// The finder of the + menu (ATTACH-STEER-IMAGES.md §5.1, §12.4; the approved mock): one field over the project's files
// and folders, answered by the engine (`/attach find`). A file keeps it open for the next one; a folder closes it and
// shows what the agent starts with. A path outside the project is typed, and is one row. Names are hostile text.
import { useEffect, useRef, useState } from "react";
import { openPop, type Chip } from "../state/attach";
import { commandInTurn } from "../state/app";
import { sizeWords } from "../render/Picture";
import { controller } from "../start";
import { slot } from "../state/store";
import { visible } from "../text/visible";
import { addFile, addFolder, baseName, removeChip, SAY } from "./attach";
import { AttPop, BackToMenu } from "./PlusMenu";

interface Found {
  entries: { path: string; dir?: boolean; files?: number; bytes?: number }[];
  looking?: boolean;
  /** The project's root when the chat works in a folder of it: what the entries are relative to. */
  root?: string | null;
}
interface Row {
  path: string;
  dir: boolean;
  files?: number;
  bytes?: number;
  outside?: boolean;
}

const TYPING_MS = 40;
const LOOKING_MS = 300;
const typedPath = (q: string) => /^(~|\/|\.\.(\/|$))/.test(q);

/** The last name of a path in ink, the typed part of it underlined; a long path loses its start, never its name. */
function PathName({ path, dir, typed }: { path: string; dir: boolean; typed: string }) {
  const name = baseName(path);
  const at = typed ? name.toLowerCase().indexOf(typed.toLowerCase()) : -1;
  return (
    <span className="att-path" title={visible(path)}>
      <bdi>
        {visible(path.replace(/\/+$/, "").slice(0, -name.length))}
        <b>
          {at < 0 ? (
            visible(name)
          ) : (
            <>
              {visible(name.slice(0, at))}
              <u>{visible(name.slice(at, at + typed.length))}</u>
              {visible(name.slice(at + typed.length))}
            </>
          )}
          {dir && "/"}
        </b>
      </bdi>
    </span>
  );
}

export function Finder({ only, first, chips, pickFiles, done }: { only: "all" | "folder"; first: string; chips: Chip[]; pickFiles: () => void; done: () => void }) {
  const [q, setQ] = useState(first);
  const [found, setFound] = useState<Found | null>(null);
  const [at, setAt] = useState(0);
  const list = useRef<HTMLUListElement>(null);
  const typed = q.trim();
  const byPath = typedPath(typed);

  useEffect(() => {
    if (byPath) return;
    let on = true;
    let timer: ReturnType<typeof setTimeout>;
    const ask = async () => {
      try {
        const reply = controller && (await commandInTurn(controller, "attach", `find ${only === "folder" ? "--folders " : ""}${typed} --json`));
        if (!on) return;
        const data = reply && !reply.is_error ? (reply.data as unknown as Found | null) : null;
        setFound({ entries: data?.entries ?? [], looking: data?.looking, root: data?.root });
        if (data?.looking) timer = setTimeout(() => void ask(), LOOKING_MS);
      } catch {
        if (on) setFound({ entries: [] });
      }
    };
    timer = setTimeout(() => void ask(), TYPING_MS);
    return () => {
      on = false;
      clearTimeout(timer);
    };
  }, [typed, only, byPath]);

  const dirTyped = only === "folder" || typed.endsWith("/") || /^(~|\.\.)$/.test(typed);
  const rows: Row[] = byPath ? [{ path: typed, dir: dirTyped, outside: true }] : (found?.entries ?? []).map((e) => ({ ...e, dir: e.dir === true }));
  const active = Math.min(at, rows.length - 1);
  // Entries are named from the project's root; the tools and the message name them from the chat's folder.
  const refOf = (r: Row) => (r.outside || !found?.root ? r.path : `${found.root}/${r.path}`);
  const held = (r: Row) => chips.find((c) => c.from === "path" && c.ref === refOf(r));

  const take = (r: Row) => {
    const chip = held(r);
    if (chip) return removeChip(slot.getState().sessionId, chip);
    if (!r.dir) {
      if (!addFile(refOf(r), r.bytes)) done();
      return;
    }
    const key = addFolder(refOf(r), r.files, r.outside);
    done();
    if (key) openPop({ kind: "card", chip: key });
  };

  useEffect(() => void list.current?.querySelector("[aria-selected=true]")?.scrollIntoView?.({ block: "nearest" }), [active]);

  const label = only === "folder" ? SAY.findFolder : SAY.find;
  return (
    <AttPop label={only === "folder" ? "Attach a folder" : "Attach files"}>
      <div className="picker-search att-find">
        <BackToMenu />
        <input
          value={q}
          placeholder={label}
          aria-label={label}
          role="combobox"
          aria-expanded="true"
          aria-controls="att-hits"
          aria-autocomplete="list"
          aria-activedescendant={rows.length ? `att-hit-${active}` : undefined}
          spellCheck={false}
          autoComplete="off"
          onChange={(e) => {
            setQ(e.target.value);
            setAt(0);
          }}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing) return;
            if (e.key === "ArrowDown" || e.key === "ArrowUp") {
              e.preventDefault();
              if (rows.length) setAt((active + (e.key === "ArrowDown" ? 1 : rows.length - 1)) % rows.length);
            } else if (e.key === "Enter") {
              e.preventDefault(); // the composer is a form: Enter here must not send the message
              if (rows[active]) take(rows[active]);
            } else if (e.key === "Backspace" && !q) {
              e.preventDefault();
              openPop({ kind: "menu" });
            }
          }}
        />
      </div>
      <ul className="att-hits" id="att-hits" ref={list} role="listbox" aria-label="Files and folders">
        {!typed && rows.length > 0 && only === "all" && (
          <li className="menu-label" role="presentation">
            Used lately
          </li>
        )}
        {rows.map((r, i) => (
          <li
            key={`${r.path}${r.dir}`}
            id={`att-hit-${i}`}
            role="option"
            aria-selected={i === active}
            className={held(r) ? "att-hit att-in" : "att-hit"}
            onMouseDown={(e) => e.preventDefault()} // keep the focus in the field
            onClick={() => take(r)}
          >
            <PathName path={r.path} dir={r.dir} typed={byPath ? "" : typed} />
            <span className="att-2nd">
              {held(r) ? "attached" : r.outside ? (r.dir ? SAY.outsideFolder : SAY.outsideFile) : r.dir ? `${(r.files ?? 0).toLocaleString("en-US")} ${r.files === 1 ? "file" : "files"}` : r.bytes === undefined ? "" : sizeWords(r.bytes)}
            </span>
          </li>
        ))}
        {!rows.length && (
          <li className="att-why" role="presentation">
            {!found || found.looking ? SAY.looking : SAY.none}
          </li>
        )}
      </ul>
      <div className="popover-foot att-foot">
        {only === "folder" ? (
          <span>{byPath ? "" : "The agent starts with what Haecceity already knows of it"}</span>
        ) : (
          <button type="button" className="link" onClick={pickFiles}>
            {SAY.computer}
          </button>
        )}
        <span className="hide-narrow" aria-hidden="true">
          <kbd className="key">↵</kbd> attach <kbd className="key">Esc</kbd> close
        </span>
      </div>
    </AttPop>
  );
}
