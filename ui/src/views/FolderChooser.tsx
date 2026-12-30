// The folder chooser of a page in a browser (SIDEBAR.md §6.2, §8.4; the approved mock, ui-mock-3/sidebar.html). Nobody
// types a path: the person walks the folders of the machine Haecceity runs on, one level at a time (`folders/list`), and
// what they choose goes to the engine, which judges it again (`places/open`, `places/found`: R2). The app has the
// system's picker and never opens this. A folder's name is the disk's: hostile text, sent back as it came and shown
// through `visible()` (R22).
import "../pages/chats.css";
import "./chooser.css";
import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { Refusal } from "../dialogs/ChatSheets";
import { trustedOk } from "../dialogs/gesture";
import type { FolderRow, FoldersListResult, PlaceProject, PlacesListResult, PlacesOpenResult, PlacesRefusal } from "../gen";
import { Icon } from "../icons/Icon";
import { errorText, toast } from "../state/app";
import { connection, createStore, useStore } from "../state/store";
import { visible } from "../text/visible";
import { RpcError, type Requester } from "../wire/client";

export interface Choosing {
  /** Sends to the home engine, also after a reconnect: no other engine has these methods. */
  client: Requester;
  /** Its last `places/list`: the machine's name, what is on the list, the folders with chats. */
  places: PlacesListResult;
  /** `InitializeResult.folders.browse`; false: only the folders with chats. */
  browse: boolean;
  /** For a chat that moves: the folder stays off the list until the move. */
  move?: boolean;
  /** The project whose folder is gone: where is it now? */
  find?: PlaceProject;
  /** The engine took the folder; `path` has the disk's own characters. */
  done: (place: { id: string; name: string; path: string }) => void;
  /** Cancel and Esc go here (back to the move); without it the focus goes back to where it was. */
  cancel?: () => void;
}

const chooser = createStore<{ open: Choosing | null; n: number }>({ open: null, n: 0 });
let before: Element | null = null;

export function openChooser(open: Choosing): void {
  before = document.activeElement;
  chooser.setState({ open, n: chooser.getState().n + 1 });
}

function shut(focusBack: boolean): void {
  chooser.setState({ open: null });
  if (focusBack && before instanceof HTMLElement && before.isConnected) before.focus();
  before = null;
}

/** Mounted once by the App. */
export function FolderChooserHost() {
  const { open, n } = useStore(chooser, (s) => s);
  return open && <Chooser key={n} s={open} />;
}

const HOME = "~";
const MACHINE = "/";
const TYPING_MS = 40;
const NARROW = 560;

const W = {
  becomes: "It becomes a project: its chats stay together, and Haecceity reads its files into its map.",
  was: (path: string) => `It was at ${path}. Its chats go with it. Haecceity reads the folder again, and asks again about what you trusted there.`,
  known: "Folders with chats already",
  goIn: "Go into the folder you want. Your home folder itself is not a project.",
  mac: "macOS does not let Haecceity look in here. Allow it in System Settings › Privacy & Security › Files and Folders, or choose another folder.",
  account: "Your account on this machine may not look in here.",
  slow: (name: string) => `${name} does not answer. Try again, or choose another folder.`,
  gone: "That folder is not there any more.",
  listed: "That folder is a project of the list already.",
  cannot: (path: string) => `${path} cannot be opened.`,
};
const REFUSED: Partial<Record<PlacesRefusal, string>> = {
  home: "That is your home folder. Chats with no folder already work from it.",
  keys: "Haecceity does not open this folder: it holds keys.",
  protected: "Haecceity keeps its own files there: it cannot be a project.",
  gone: W.gone,
  listed: W.listed,
};

const reasonOf = (error: unknown) => (error instanceof RpcError ? (error.data as { reason?: PlacesRefusal } | undefined)?.reason : undefined);
const refusalOf = (error: unknown, path: string) => {
  const reason = reasonOf(error);
  return reason ? (REFUSED[reason] ?? W.cannot(visible(path))) : errorText(error);
};
/** The wire says `refused` and not by whom; the engine's project folder says which system it runs on. */
const lookRefused = () => (/^\/(Users|Volumes)\//.test(connection.getState().project?.root ?? "") ? W.mac : W.account);
const lastName = (path: string) => path.slice(path.lastIndexOf("/") + 1);
const chats = (n: number) => `${n.toLocaleString("en-US")} ${n === 1 ? "chat" : "chats"}`;
/** One form for the letters typed and the disk's: macOS may keep é as two characters. */
const plain = (text: string) => text.normalize("NFC").toLowerCase();

/** An answer as it is drawn; `why`: the sentence in the list's place. */
interface Listing {
  at: string;
  root: string;
  names: FolderRow[];
  more: number;
  many: boolean;
  why?: string;
  again?: boolean;
}
interface Row {
  path: string;
  label: string;
  right: string;
  listed: boolean;
  /** A folder with chats: a press opens it. Any other row is gone into. */
  opens?: boolean;
}

function Chooser({ s }: { s: Choosing }) {
  const { client, places, find } = s;
  const machine = visible(places.machine);
  const called = (path: string) => (path === MACHINE ? machine : path === HOME ? "Home" : visible(lastName(path)));
  const listed = (path: string) => places.projects.some((p) => p.path === path && p.id !== find?.id);

  const [root, setRoot] = useState(HOME);
  const above = (path: string) => (path === root || path === HOME ? MACHINE : path.slice(0, path.lastIndexOf("/")) || MACHINE);
  // A new object asks again, also for the same folder.
  const [asked, setAsked] = useState(() => ({ path: find ? above(find.path) : HOME }));
  const [base, setBase] = useState<Listing | null>(null);
  const [found, setFound] = useState<(Listing & { text: string }) | null>(null);
  const [q, setQ] = useState("");
  const [mark, setMark] = useState(-1);
  const [said, setSaid] = useState<string | null>(null);
  const [off, setOff] = useState(!s.browse);
  const busy = useRef(false);
  const climbing = useRef(!!find); // a gone folder starts at the nearest folder above it that is there
  const panel = useRef<HTMLDivElement>(null);
  const filter = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);

  const at = base?.at ?? asked.path;
  const ask = (path: string, text?: string) => client.request<FoldersListResult>("folders/list", { path, text });
  const drawn = (r: FoldersListResult): Listing => ({
    at: r.at,
    root: r.root,
    names: r.names,
    more: r.more ?? 0,
    many: r.many === true,
    why: r.why === "refused" ? lookRefused() : r.why === "slow" ? W.slow(called(r.at)) : r.why === "gone" ? W.gone : undefined,
    again: r.why === "slow",
  });
  const failed = (error: unknown, path: string): Listing => ({ at: path, root, names: [], more: 0, many: false, why: refusalOf(error, path), again: !reasonOf(error) });

  const walk = (path: string) => {
    setAsked({ path });
    setQ("");
    setMark(-1);
  };
  const go = (path: string) => {
    if (at === MACHINE) setRoot(path); // until the answer says so: what the machine lists is a root
    setSaid(null);
    walk(path);
  };

  useEffect(() => {
    if (off) return;
    let on = true;
    const { path } = asked;
    setBase(null);
    const up = (reason: string) => {
      if (path === MACHINE || !(reason === "gone" || climbing.current)) return false;
      if (!climbing.current) setSaid(W.gone);
      walk(above(path));
      return true;
    };
    ask(path).then(
      (r) => {
        if (!on) return;
        if (r.why === "off") return setOff(true);
        if (r.why === "gone" && up("gone")) return;
        climbing.current = false;
        setRoot(r.root);
        setBase(drawn(r));
      },
      (error) => {
        if (!on) return;
        const reason = reasonOf(error);
        if (reason === "off") return setOff(true);
        if (reason && up(reason)) return;
        climbing.current = false;
        setBase(failed(error, path));
      },
    );
    return () => {
      on = false;
    };
  }, [asked, off]);

  // A whole list is narrowed here; of a cut one the engine finds the others.
  const words = plain(q).split(/\s+/).filter(Boolean);
  const cut = !!base && (base.more > 0 || base.many);
  const asks = cut && words.length > 0;
  useEffect(() => {
    setFound(null);
    if (!asks) return;
    let on = true;
    const timer = setTimeout(() => {
      ask(at, q.trim()).then(
        (r) => on && (r.why === "off" ? setOff(true) : setFound({ ...drawn(r), text: q })),
        (error) => on && setFound({ ...failed(error, at), text: q }),
      );
    }, TYPING_MS);
    return () => {
      on = false;
      clearTimeout(timer);
    };
  }, [q, base]);

  const narrowed = asks && found?.text === q ? found : null;
  const waiting = !base || (asks && !narrowed);
  const shown = narrowed ?? base;
  const hit = (label: string) => words.every((w) => plain(label).includes(w));
  const offered = at === HOME && !find ? places.folders : [];
  const old: Row[] = offered.filter((f) => hit(f.name)).map((f) => ({ path: f.path, label: visible(f.name), right: `${visible(f.path)} · ${chats(f.chats)}`, listed: false, opens: true }));
  const names = narrowed ? narrowed.names : (base?.names ?? []).filter((r) => hit(r.path === HOME ? "Home" : r.name));
  const dirs: Row[] = names.map((r) => ({ path: r.path, label: r.path === HOME ? "Home" : visible(r.name), right: r.listed ? "in your list" : "", listed: !!r.listed && r.listed !== find?.id }));
  const rows = [...old, ...dirs];
  const active = Math.min(mark, rows.length - 1);
  const row = rows[active];
  const why = waiting ? undefined : shown?.why;

  /** What the button opens: the marked row, else the folder you are in. */
  const target = row?.path ?? at;
  const isListed = row?.listed || listed(target);
  const path = visible(target);
  const unfit = target === MACHINE || target === HOME ? W.goIn : !row && base?.why ? W.cannot(path) : find && isListed ? W.listed : null;
  const disabled = !!unfit || (!row && !base);
  const says =
    unfit ?? (disabled ? "" : find ? `Its chats go on in ${path}.` : s.move ? `The chat goes to ${path}.` : isListed ? `${path} is in your list already: this goes to it.` : `Opens ${path} as a project.`);
  const word = find ? "It is here" : s.move ? "Choose this folder" : "Open this folder";
  const enter = row ? (row.opens ? "opens it" : "goes in") : disabled || q ? null : word.toLowerCase();

  const cancel = () => {
    shut(!s.cancel);
    s.cancel?.();
  };
  const take = async (e: Event, path: string) => {
    if (busy.current || !trustedOk(e)) return;
    busy.current = true;
    setSaid(null);
    try {
      const id = find
        ? (await client.request("places/found", { id: find.id, path }), find.id)
        : (await client.request<PlacesOpenResult>("places/open", s.move ? { path, off: true } : { path })).id;
      if (chooser.getState().open !== s) return; // left while the engine looked
      shut(!!find);
      if (find) toast(`Its chats now work in ${visible(path)}.`);
      s.done({ id, name: lastName(path), path });
    } catch (error) {
      busy.current = false;
      const reason = reasonOf(error);
      if (reason === "off") return setOff(true);
      if (reason === "gone") walk(path === at ? above(at) : at);
      setSaid(refusalOf(error, path));
    }
  };
  const press = (e: Event, r: Row) => (r.opens ? void take(e, r.path) : go(r.path));

  // On a phone the field does not take the focus, so the keyboard does not cover the list.
  useEffect(() => {
    if (filter.current && innerWidth > NARROW) filter.current.focus();
    else if (!panel.current?.contains(document.activeElement)) panel.current?.querySelector("h2")?.focus();
  }, [asked, off]);
  useEffect(() => void list.current?.querySelector("[aria-selected=true]")?.scrollIntoView?.({ block: "nearest" }), [active, rows.length]);

  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      e.stopPropagation();
      cancel();
    } else if (e.key === "Tab") {
      const stops = [...panel.current!.querySelectorAll<HTMLElement>("button:not(:disabled), input")];
      const now = stops.indexOf(document.activeElement as HTMLElement);
      e.preventDefault();
      stops[(now + (e.shiftKey ? (now < 0 ? 0 : -1) : 1) + stops.length) % stops.length]!.focus();
    }
  };
  const onFieldKey = (e: KeyboardEvent) => {
    if (e.nativeEvent.isComposing) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const by = e.key === "ArrowDown" ? 1 : -1;
      if (rows.length) setMark(active < 0 ? (by > 0 ? 0 : rows.length - 1) : (active + by + rows.length) % rows.length);
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (e.repeat) return; // a held key would walk on by itself
      if (row) press(e.nativeEvent, row);
      else if (!q && !disabled) void take(e.nativeEvent, at);
    } else if (e.key === "Backspace" && !q && at !== MACHINE) {
      e.preventDefault();
      if (!e.repeat) go(above(at));
    }
  };

  const trail = at === MACHINE ? [MACHINE] : [MACHINE, at];
  if (at.startsWith(`${root}/`)) {
    let p = at.slice(0, at.lastIndexOf("/"));
    for (; p.length > root.length; p = p.slice(0, p.lastIndexOf("/"))) trail.splice(1, 0, p);
    trail.splice(1, 0, root);
  }

  const option = (r: Row, i: number) => (
    <div key={`${r.opens}${r.path}`} id={`sb-dir-${i}`} className="sb-dir" role="option" aria-selected={i === active} title={visible(r.path)} onClick={(e) => press(e.nativeEvent, r)}>
      <b>{r.label}</b>
      <span className="sb-of">{r.right}</span>
      {!r.opens && <Icon name="chevron-right" className="sb-in" />}
    </div>
  );
  const heading = (text: string) => (
    <div className="sb-dirs-h" role="presentation">
      {text}
    </div>
  );
  const more = !shown || waiting || !(shown.more || shown.many) ? null : `${shown.many ? "Many" : shown.more.toLocaleString("en-US")} more. Type some letters to find one.`;
  const none = waiting
    ? null
    : (why ??
      (!words.length
        ? "No folders in here."
        : shown?.many // not all of them were read
          ? `${called(at)} holds too many folders to look at all: none of those read has “${visible(q.trim())}” in its name.`
          : `No folder in ${called(at)} has “${visible(q.trim())}” in its name.`));

  return (
    <div className="ch-sheet" onMouseDown={(e) => e.target === e.currentTarget && cancel()} onKeyDown={onKey}>
      <div ref={panel} className="ch-dlg sb-choose" role="dialog" aria-modal="true" aria-labelledby="sb-choose-h">
        <h2 id="sb-choose-h" className="ch-dlg-h" tabIndex={-1}>
          {find ? `Where is ${visible(find.name)} now?` : "Open a folder"}
        </h2>
        <div className="ch-dlg-b">
          <p>{find ? W.was(visible(find.path)) : W.becomes}</p>
          {off ? (
            <>
              <p>{`On ${machine}, folders are opened in its terminal: start hae once in a folder, and it stands here.`}</p>
              {places.folders.length > 0 && (
                <>
                  <h3 className="ch-dlg-sub">{W.known}</h3>
                  <ul className="sb-pick" aria-label={W.known}>
                    {places.folders.map((f) => (
                      <li key={f.path}>
                        <button type="button" title={visible(f.path)} onClick={(e) => void take(e.nativeEvent, f.path)}>
                          <b>{visible(f.name)}</b>
                          <span className="sb-of">{`${visible(f.path)} · ${chats(f.chats)}`}</span>
                        </button>
                      </li>
                    ))}
                  </ul>
                </>
              )}
            </>
          ) : (
            <>
              <nav className="sb-crumbs" aria-label="Where you are">
                <ol>
                  {trail.map((p) => (
                    <li key={p}>
                      <button type="button" aria-current={p === at ? "location" : undefined} title={p === MACHINE ? "The machine Haecceity runs on" : visible(p)} onClick={() => go(p)}>
                        {p === MACHINE ? `On ${machine}` : called(p)}
                      </button>
                    </li>
                  ))}
                </ol>
              </nav>
              <input
                ref={filter}
                className="field"
                value={q}
                placeholder="Type some letters to narrow the list"
                aria-label={`Find a folder in ${called(at)}`}
                role="combobox"
                aria-expanded={rows.length > 0}
                aria-controls="sb-dirs"
                aria-autocomplete="list"
                aria-activedescendant={row ? `sb-dir-${active}` : undefined}
                spellCheck={false}
                autoComplete="off"
                onChange={(e) => {
                  setQ(e.target.value);
                  setMark(e.target.value.trim() ? 0 : -1);
                  setSaid(null);
                }}
                onKeyDown={onFieldKey}
              />
              {/* A press on a row keeps the focus in the field. */}
              <div key={at} ref={list} id="sb-dirs" className="sb-dirs" role="listbox" aria-label={`Folders in ${called(at)}`} hidden={!rows.length} onMouseDown={(e) => e.preventDefault()}>
                {old.length > 0 && (
                  <div role="group" aria-label={W.known}>
                    {heading(W.known)}
                    {old.map(option)}
                  </div>
                )}
                {dirs.length > 0 && (
                  <div role="group" aria-label={called(at)}>
                    {old.length > 0 && heading(called(at))}
                    {dirs.map((r, i) => option(r, old.length + i))}
                  </div>
                )}
                {rows.length > 0 && (why ?? more) && heading((why ?? more)!)}
              </div>
              <div className="sb-dirs sb-dirs-none" hidden={rows.length > 0}>
                <p role="status">
                  {rows.length > 0 ? null : waiting ? (
                    <>
                      <Icon name="loader-circle" className="icon-sm spin" /> {`Looking into ${called(at)}…`}
                    </>
                  ) : (
                    none
                  )}
                </p>
                {!waiting && shown?.again && (
                  <button type="button" className="btn btn-secondary btn-sm" onClick={() => go(at)}>
                    Try again
                  </button>
                )}
              </div>
              <p id="sb-says" className="sb-says">
                {says}
              </p>
              <p className="sb-keys" aria-hidden="true">
                {rows.length > 0 && (
                  <span>
                    <kbd>↑</kbd>
                    <kbd>↓</kbd> move
                  </span>
                )}
                {enter && (
                  <span>
                    <kbd>↵</kbd> {enter}
                  </span>
                )}
                {at !== MACHINE && !q && (
                  <span>
                    <kbd>⌫</kbd> one folder up
                  </span>
                )}
              </p>
            </>
          )}
          <Refusal text={said} />
        </div>
        <div className="ch-dlg-a">
          <button type="button" className="btn btn-ghost" onClick={cancel}>
            Cancel
          </button>
          <span className="grow" />
          {!off && (
            <button type="button" className="btn btn-primary" disabled={disabled} aria-describedby="sb-says" onClick={(e) => void take(e.nativeEvent, target)}>
              {word}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
