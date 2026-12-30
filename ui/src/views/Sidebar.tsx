// The sidebar (UI-DESIGN-2 §4.1). With one place: the project, New chat, Go to anything ⌘K, Knowledge, Review (only
// while something waits), the chats by day with their state, Settings at the foot. With several (SIDEBAR.md §5.3, §8.1,
// the approved mock ui-mock-3/sidebar.html): Go to anything and the two controls, each project with its chats, the
// chats with no folder apart, and the places at the foot. At ≤ 860 px it is a sheet from the header's menu button; Esc
// or a tap outside closes it.
import "./sidebar.css";
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import { openPlaceSheet } from "../dialogs/PlaceSheets";
import type { PlaceChat, PlaceEdit, PlaceProject, SessionSummary } from "../gen";
import { Icon, type IconName } from "../icons/Icon";
import { app, errorText, groupSessions, teamUpdates, toast, type AppState } from "../state/app";
import { openPage, pages } from "../state/dialogs";
import { HOME, places, projectOf, stateOfChat, type PlaceId, type PlacesState } from "../state/places";
import { trustWaiting, type SlotState } from "../state/slot";
import { slot as slotStore, useStore } from "../state/store";
import { controller } from "../start";
import { visible } from "../text/visible";
import { inApp } from "../wire/app";
import { openPalette, PALETTE_KEY } from "./Palette";
import { UpdateLine } from "./Update";
import { refreshTeam, showTeam } from "../pages/team/state";

/** What a row needs of a chat, from either list. */
type RowChat = Pick<SessionSummary, "id" | "title"> & { first_prompt?: string | null };

export function sessionLabel(s: RowChat): string {
  return visible(s.title || s.first_prompt || s.id).slice(0, 80);
}

export type ChatState = "waiting" | "running" | "failed";

/** The words a chat's state dot stands for (read by screen readers, shown as its title). */
export const CHAT_STATE_WORDS: Record<ChatState, string> = { waiting: "waits for you", running: "running", failed: "failed" };

/** The open chat's state, from what the slot already holds: an ask waiting, a turn running, or a turn that ended in
 * an error. The other chats' states are in the places store (`stateOfChat`). */
export function chatState(s: SlotState): ChatState | null {
  if (s.pending.length > 0) return "waiting";
  if (s.busy) return "running";
  const last = s.blocks[s.blocks.length - 1];
  return last?.kind === "notice" && last.tone === "error" ? "failed" : null;
}

export function StateDot({ state }: { state: ChatState | null }) {
  if (!state) return null;
  return (
    <>
      <span className={`state-dot state-${state}`} title={CHAT_STATE_WORDS[state]} aria-hidden="true" />
      <span className="visually-hidden">, {CHAT_STATE_WORDS[state]}</span>
    </>
  );
}

const closeSheet = () => app.getState().panel === "sessions" && app.setState({ panel: null });

// ---------------------------------------------------------------- the places' words and acts, also for Go to anything

export const NO_FOLDER = "No folder";

/** Two folders of one name: each says the folder it stands in. */
function beside(list: PlaceProject[], p: PlaceProject): string | null {
  return list.some((q) => q !== p && q.name === p.name) ? `in ${visible(p.path.split("/").at(-2) || "/")}` : null;
}

/** A place by its name, told from another of the same name. */
export function placeName(s: PlacesState, id: PlaceId): string {
  const p = projectOf(s, id);
  return p ? [visible(p.name), beside(s.list!.projects, p)].filter(Boolean).join(" ") : NO_FOLDER;
}

/** A new chat was asked for: the box to write in takes the focus once it is there. */
let toWrite = false;

export function chatIn(place: PlaceId): void {
  closeSheet();
  openPage(null);
  toWrite = true;
  void controller?.newChat(place);
}

export function chatOf(id: string): void {
  closeSheet();
  openPage(null);
  toWrite = false;
  void controller?.openChat(id);
}

export function openFolder(): void {
  closeSheet();
  toWrite = true;
  controller?.openFolder();
}

/** The app has the system's picker; a page has its own chooser only where its engine says so. */
export const canOpenFolder = (s: PlacesState): boolean => inApp || s.folders !== null;

/** Whether it was done; if not, a toast has said why. */
async function edit(place: PlaceId, op: PlaceEdit): Promise<boolean> {
  try {
    await controller!.editPlace(place, op);
    return true;
  } catch (error) {
    toast(errorText(error), "error");
    return false;
  }
}

/** Off the list, with Undo. Its chat on screen makes room for a new one with no folder first: its engine ends. */
async function takeOff(p: PlaceProject, act: () => Promise<boolean>): Promise<void> {
  const s = places.getState();
  const { sessionId } = slotStore.getState();
  const inIt = s.shown === p.id;
  const said = s.list?.chats.some((c) => c.id === sessionId);
  if (inIt) await controller!.newChat(HOME);
  if (places.getState().shown === p.id) return; // it did not open, and a toast said why
  const left = slotStore.getState().sessionId;
  const back = () => {
    if (!inIt || slotStore.getState().sessionId !== left) return; // the person went on to another chat
    void (said ? controller!.openChat(sessionId) : controller!.newChat(p.id));
  };
  if (!(await act())) return back();
  toast(`${visible(p.name)} is off the list. Its folder and its chats are kept.`, "info", false, () => void edit(p.id, "back").then((ok) => ok && back()));
}

// ---------------------------------------------------------------- the sidebar

const NEEDS_PROJECT = "A project has this. Open a folder, or a chat of a project.";
/** How many chats of a project, and with no folder, stand there at first; and how many each press adds. */
const [FEW, FEW_LOOSE, STEP] = [5, 3, 20];
const busyState = (s: ChatState | null) => s === "waiting" || s === "running";

export function Sidebar({ ready, project }: { ready: boolean; project?: string }) {
  const { sessions, panel, commands, attach } = useStore(app, (s: AppState) => s);
  const teamChanged = useStore(teamUpdates, (s) => s.last);
  const hasTeamCommand = commands.some((c) => c.name === "team");
  // Team is always a place where the build has `/team` (V0.3.1 §12.2 item 1: with no team it is the start page);
  // `/team` once connected, again on each `team_updated`.
  useEffect(() => {
    if (ready && hasTeamCommand) void refreshTeam();
  }, [ready, hasTeamCommand, teamChanged]);
  const page = useStore(pages, (s) => s.page);
  const review = useStore(slotStore, trustWaiting);
  const current = useStore(slotStore, (s) => s.sessionId);
  const slotId = useStore(slotStore, (s) => s.slot);
  const title = useStore(slotStore, (s) => s.title);
  const state = useStore(slotStore, chatState);
  const where = useStore(places, (s) => s);
  const { many, list, noFolder, shown, live, elsewhere } = where;
  // The place on screen can have stopped: the others and the list do not need it.
  const up = many ? live[HOME]?.state === "awake" : ready;

  /** The open menu: of a chat (`chat:<id>`) or a project (`place:<id>`), beside its button. */
  const [menu, setMenu] = useState<{ of: string; button: HTMLElement } | null>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [more, setMore] = useState<Record<PlaceId, number>>({});
  // Not in the list, which holds projects: it is open again after a reload.
  const [looseFolded, setLooseFolded] = useState(false);
  const head = useRef<HTMLDivElement>(null);
  /** Moving a project in the list takes the focus from its button, and taking it off takes the button. */
  const refocus = useRef<HTMLElement | null>(null);
  useEffect(() => {
    const to = refocus.current;
    refocus.current = null;
    if (to && document.activeElement === document.body) (to.isConnected ? to : head.current?.querySelector("button"))?.focus();
  }, [list]);
  useEffect(() => {
    if (!toWrite) return;
    toWrite = false;
    document.querySelector<HTMLElement>('form[aria-label="Composer"] textarea')?.focus();
  }, [slotId]);

  const go = (to: () => void) => () => {
    closeSheet();
    to();
  };
  // A row is a link to `?session=<id>`, so a middle click or ⌘-click opens the chat in a new tab; a plain click opens
  // it here.
  const open = (id: string) => (e: MouseEvent) => {
    // The app has no tabs, and loading the page again would stop what runs.
    if (inApp) e.preventDefault();
    else if (e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
    e.preventDefault();
    if (many) return chatOf(id);
    closeSheet();
    openPage(null);
    if (id !== current) void controller?.op({ type: "load_session", id });
  };
  const menuOf = (of: string) => (e: MouseEvent<HTMLElement>) => setMenu(menu?.of === of ? null : { of, button: e.currentTarget });
  const row = (s: RowChat, st: ChatState | null, away = false) => (
    <ChatRow
      key={s.id}
      // The open chat's title is the slot's: a rename shows at once, before the list is read again.
      chat={s.id === current && title ? { ...s, title } : s}
      state={st}
      here={s.id === current && page === "chat"}
      away={away}
      // Offered where the host takes a person's writes (`attach` in `initialize` and `places/list` have the same gate).
      may={many || !!attach}
      ready={up}
      menu={menu?.of === `chat:${s.id}`}
      onMenu={menuOf(`chat:${s.id}`)}
      editing={renaming === s.id}
      onEdit={(on) => setRenaming(on ? s.id : null)}
      onOpen={open(s.id)}
    />
  );

  /** Knowledge, Team and Review: of the project on screen. */
  const inProject = many ? projectOf(where, shown) : undefined;
  const off = noFolder || inProject?.gone;
  const placeRow = (name: "knowledge" | "team" | "review", icon: IconName, word: string, to: () => void, after?: ReactNode) => (
    <button
      type="button"
      className="side-row"
      disabled={name !== "review" && off}
      title={name !== "review" && noFolder ? NEEDS_PROJECT : undefined}
      aria-current={page === name ? "page" : undefined}
      onClick={go(to)}
    >
      <Icon name={icon} />
      {word}
      {after}
    </button>
  );
  const whose = inProject && <span className="sb-of">{visible(inProject.name)}</span>;
  const placeRows = (
    <>
      {placeRow("knowledge", "git-fork", "Knowledge", () => openPage("knowledge"), whose)}
      {(hasTeamCommand || (many && noFolder)) &&
        placeRow(
          "team",
          "layout-grid",
          "Team",
          () => {
            showTeam("map");
            openPage("team");
          },
          whose,
        )}
      {review > 0 &&
        placeRow(
          "review",
          "shield-check",
          "Review",
          () => openPage("review"),
          <span className="side-count">
            {review}
            <span className="visually-hidden"> waiting</span>
          </span>,
        )}
    </>
  );
  const goTo = (
    <button type="button" className="side-row" aria-haspopup="dialog" aria-keyshortcuts="Meta+K Control+K" onClick={go(() => openPalette())}>
      <Icon name="search" />
      Go to anything
      <kbd className="side-key">{PALETTE_KEY}</kbd>
    </button>
  );
  const foot = (
    <div className="sidebar-foot">
      {many && placeRows}
      <UpdateLine ready={many ? up : ready} onAsk={closeSheet} />
      <button type="button" className="side-row" aria-current={page === "settings" ? "page" : undefined} onClick={go(() => openPage("settings"))}>
        <Icon name="settings" />
        Settings
      </button>
    </div>
  );

  // ── The menus. The focus is back on the button before an item acts: what it opens gives it back there ──
  const shutMenu = () => {
    menu?.button.focus();
    setMenu(null);
  };
  const scrolled = () => {
    menu?.button.focus({ preventScroll: true });
    setMenu(null);
  };
  const item = (word: string, act: () => void, more: { off?: string | null; key?: string } = {}) => (
    <button
      type="button"
      className="side-row"
      role="menuitem"
      disabled={!up || !!more.off}
      onClick={() => {
        shutMenu();
        act();
      }}
    >
      <span>
        {word}
        {more.off && <span className="sb-why">{more.off}</span>}
      </span>
      {more.key && <kbd className="side-key">{more.key}</kbd>}
    </button>
  );
  const menuNow = () => {
    if (!menu) return null;
    const { button } = menu;
    const [kind, id] = [menu.of.slice(0, 5), menu.of.slice(menu.of.indexOf(":") + 1)];
    if (kind === "chat:") {
      const c: RowChat | undefined = (many ? list?.chats : sessions)?.find((c) => c.id === id);
      if (!c) return null;
      const chat = id === current && title ? { ...c, title } : c;
      const place = (c as PlaceChat).place ?? HOME;
      const busy = busyState(id === current ? state : stateOfChat(where, place, id)) ? "Stop it first" : null;
      const sheet = (kind: "move" | "forget") => () => {
        closeSheet();
        openPlaceSheet({ kind, chat: id, title: chat.title || chat.first_prompt || id, back: () => button.focus() });
      };
      return (
        <SideMenu label={`More about “${sessionLabel(chat)}”`} narrow={!many} button={button} onClose={setMenu} onRename={() => setRenaming(id)}>
          {item("Rename", () => setRenaming(id), { key: "F2" })}
          {many && place === HOME && item("Move to a project…", sheet("move"), { off: busy })}
          {many && item("Forget this chat…", sheet("forget"), { off: busy })}
        </SideMenu>
      );
    }
    const p = projectOf(where, id);
    if (!p || !list) return null;
    const at = list.projects.indexOf(p);
    // The chat on screen is known sooner than its engine's list says.
    const works = (shown === id && busyState(state)) || Object.entries(live[id]?.chats ?? {}).some(([c, st]) => c !== current && busyState(st));
    const change = (op: PlaceEdit) => async () => {
      refocus.current = button;
      const ok = await edit(id, op);
      if (!ok) refocus.current = null;
      return ok;
    };
    return (
      <SideMenu label={`More about ${visible(p.name)}`} path={visible(p.path)} button={button} onClose={setMenu}>
        {p.gone ? canOpenFolder(where) && item("Find the folder…", go(() => controller?.findFolder(id))) : item("New chat here", () => chatIn(id))}
        {list.chats.some((c) => c.place === id) && item("Find a chat…", go(() => openPalette(id)))}
        {at > 0 && item("Move up", change("up"))}
        {at < list.projects.length - 1 && item("Move down", change("down"))}
        <hr />
        {item("Take off the list", () => void takeOff(p, change("off")), { off: works ? "Stop its chats first" : null })}
      </SideMenu>
    );
  };

  /** One heading and its chats. `p` absent: the chats with no folder. */
  const group = (chats: PlaceChat[], p?: PlaceProject) => {
    const id = p?.id ?? HOME;
    const label = p ? visible(p.name) : NO_FOLDER;
    const folded = p ? !!p.folded : looseFolded;
    const stateOf = (c: PlaceChat) => (c.id === current ? state : stateOfChat(where, id, c.id));
    let n = more[id] || (p ? FEW : FEW_LOOSE);
    if (chats.length === n + 1) n++; // "1 more" takes the room of the one
    // The open chat, and one that waits or runs, are never behind "more".
    const rows = folded ? [] : chats.filter((c, i) => i < n || c.id === current || busyState(stateOf(c)));
    const rest = chats.length - rows.length;
    const inside = folded ? (["waiting", "running", "failed"] as const).find((st) => chats.some((c) => stateOf(c) === st)) : undefined;
    const here = folded && page === "chat" && shown === id && (!!p || chats.some((c) => c.id === current));
    const hint = p && (p.gone ? "folder not found" : live[id]?.state === "stopped" ? "stopped" : beside(list!.projects, p));
    const fold = () => {
      setMore({ ...more, [id]: 0 });
      if (p) void edit(id, folded ? "unfold" : "fold");
      else setLooseFolded(!folded);
    };
    return (
      <section key={id} className={`sb-group${p ? "" : " sb-loose"}${p?.gone ? " sb-missing" : ""}${folded ? " sb-folded" : ""}`} aria-label={hint ? `${label}, ${hint}` : label} onScroll={scrolled}>
        <div className="sb-title">
          <h2>
            <button type="button" className={`sb-name${here ? " sb-here" : ""}`} aria-expanded={!folded} aria-current={here || undefined} title={p ? visible(p.path) : "Chats that work from your home folder"} disabled={!up} onClick={fold}>
              <span>{label}</span>
              {!p && (
                <span className="sb-tilde" aria-hidden="true">
                  ~
                </span>
              )}
              {hint && <span className="sb-beside">{hint}</span>}
              <Icon name="chevron-down" className="chev" />
              <StateDot state={inside ?? null} />
            </button>
          </h2>
          <div className="sb-acts">
            {!p?.gone && <Small icon="plus" label={p ? `New chat in ${label}` : "New chat with no folder"} disabled={!up} onClick={() => chatIn(id)} />}
            {p && <Small icon="ellipsis" label={`More about ${label}`} title="More" aria-haspopup="menu" aria-expanded={menu?.of === `place:${id}`} onClick={menuOf(`place:${id}`)} />}
          </div>
        </div>
        {!folded && (chats.length ? <ul className="session-list">{rows.map((c) => row(c, stateOf(c), elsewhere.includes(c.id)))}</ul> : <p className="sb-none">No chat yet</p>)}
        {!folded && rest > 0 && (
          <div className="sb-more">
            <button
              type="button"
              className="side-row"
              onClick={(e) => {
                // With the last of them the button goes: the focus stays where the new rows begin.
                if (rest <= STEP + 1) e.currentTarget.closest("section")?.querySelector<HTMLElement>("li:last-child a")?.focus();
                setMore({ ...more, [id]: n + STEP });
              }}
            >
              {rest.toLocaleString("en-US")} more
            </button>
            {(rest > 10 || !!more[id]) && <Small icon="search" label={`Find a chat of ${label}`} aria-haspopup="dialog" onClick={go(() => openPalette(id))} />}
          </div>
        )}
      </section>
    );
  };

  const nav = (children: ReactNode) => (
    <nav className={`sidebar${panel === "sessions" ? " sheet-open" : ""}`} aria-label="Chats and places">
      {children}
      {menuNow()}
    </nav>
  );

  if (many && list) {
    const by = new Map<PlaceId, PlaceChat[]>();
    for (const c of list.chats) {
      const id = c.place ?? HOME;
      by.get(id)?.push(c) ?? by.set(id, [c]);
    }
    const mayOpen = canOpenFolder(where);
    return nav(
      <>
        <div className="sb-head" ref={head}>
          {goTo}
          {mayOpen && <Small icon="folder-open" label="Open a folder…" title="Open a folder: it becomes a project" aria-haspopup="dialog" disabled={!up} onClick={openFolder} />}
          <Small icon="plus" label="New chat" title="New chat, with no folder" disabled={!up} onClick={() => chatIn(HOME)} />
        </div>
        <div className="session-scroll" role="region" aria-label="Chats" onScroll={scrolled}>
          {list.projects.map((p) => group(by.get(p.id) ?? [], p))}
          {list.projects.length === 0 && (
            <div className="sb-first">
              <p>A folder you open is a project, and its chats stay together here.</p>
              {mayOpen && (
                <button type="button" className="btn btn-secondary btn-sm" aria-haspopup="dialog" disabled={!up} onClick={openFolder}>
                  Open a folder…
                </button>
              )}
            </div>
          )}
          {by.has(HOME) && group(by.get(HOME)!)}
        </div>
        {foot}
      </>,
    );
  }

  const groups = groupSessions(sessions, Date.now());
  return nav(
    <>
      <div className="sidebar-head">
        <span className="project-name">{project ? visible(project) : "Haecceity"}</span>
        {ready && (
          <span className="project-where" title={inApp ? undefined : "Connected to hae serve on this machine"}>
            local
          </span>
        )}
      </div>
      <button
        type="button"
        className="side-row"
        disabled={!ready}
        onClick={go(() => {
          openPage(null);
          void controller?.newChat();
        })}
      >
        <Icon name="square-pen" />
        New chat
      </button>
      {goTo}
      {placeRows}
      <div className="session-scroll" role="region" aria-label="Chats" onScroll={scrolled}>
        {groups.length === 0 && ready && <p className="sidebar-empty">Saved chats {noFolder ? "with no folder" : "of this project"} appear here.</p>}
        {groups.map((g) => (
          <section key={g.label} aria-label={g.label}>
            <h2 className="sidebar-group">{g.label}</h2>
            <ul className="session-list">{g.items.map((s) => row(s, s.id === current ? state : null))}</ul>
          </section>
        ))}
      </div>
      {foot}
    </>,
  );
}

/** A small button that shows only an icon. */
function Small({ icon, label, title = label, ...rest }: { icon: IconName; label: string } & React.ComponentProps<"button">) {
  return (
    <button type="button" className="icon-btn icon-btn-sm" aria-label={label} title={title} {...rest}>
      <Icon name={icon} />
    </button>
  );
}

/** The menu of a chat or a project, beside its button and over the whole sidebar: up when there is no room below.
 * Arrows move, Esc and Tab give the focus back. */
function SideMenu({ label, path, narrow, button, children, onClose, onRename }: { label: string; path?: string; narrow?: boolean; button: HTMLElement; children: ReactNode; onClose: (to: null) => void; onRename?: () => void }) {
  const self = useRef<HTMLDivElement>(null);
  const items = () => [...self.current!.querySelectorAll<HTMLElement>("[role=menuitem]:not(:disabled)")];
  useLayoutEffect(() => {
    if (!button.isConnected) return onClose(null);
    const el = self.current!;
    const [a, b] = [button.getBoundingClientRect(), el.parentElement!.getBoundingClientRect()];
    const under = a.bottom - b.top + 2;
    el.style.top = `${under + el.offsetHeight > b.height - 8 ? Math.max(8, a.top - b.top - el.offsetHeight - 2) : under}px`;
    el.style.left = `${Math.max(8, a.right - b.left - el.offsetWidth)}px`;
  });
  useEffect(() => {
    items()[0]?.focus();
    const out = (e: Event) => !self.current?.contains(e.target as Node) && !button.contains(e.target as Node) && onClose(null);
    document.addEventListener("pointerdown", out);
    return () => document.removeEventListener("pointerdown", out);
  }, [button, onClose]);
  const onKey = (e: KeyboardEvent) => {
    const all = items();
    const at = all.indexOf(document.activeElement as HTMLElement);
    const to = { ArrowDown: at + 1, ArrowUp: at < 0 ? -1 : at - 1, Home: 0, End: -1 }[e.key];
    if (to !== undefined) all.at(to % all.length)?.focus();
    else if (e.key === "Escape" || e.key === "Tab" || (e.key === "F2" && onRename)) {
      button.focus();
      onClose(null);
      if (e.key === "F2") onRename!();
    } else return;
    e.preventDefault();
    e.stopPropagation();
  };
  return (
    <div ref={self} className={`popover sb-menu${narrow ? " sb-menu-narrow" : ""}`} role="menu" aria-label={label} onKeyDown={onKey}>
      {path && (
        <p className="sb-path" role="presentation">
          {path}
        </p>
      )}
      {children}
    </div>
  );
}

const TITLE_CHARS = 100;
const cut = (text: string) => [...text].slice(0, TITLE_CHARS).join("");
/** As the host cleans it (`clean_title`): one line, no control characters. */
const clean = (text: string) => cut(text.replace(/\s+/g, " ").trim().replace(/\p{Cc}/gu, ""));
const EMPTY = "/rename needs a title: /rename <title>";

/** A chat's row: a link that opens it, and its menu with **Rename** (F2 on the row; V0.3.2-PART-B.md §4.2, the approved
 * mock ui-mock-3/partb.html `rename-*`, as planned). */
function ChatRow({ chat, state, here, away, may, ready, menu, onMenu, editing, onEdit, onOpen }: {
  chat: RowChat;
  state: ChatState | null;
  here: boolean;
  /** Another window of the app shows it. */
  away: boolean;
  may: boolean;
  ready: boolean;
  menu: boolean;
  onMenu: (e: MouseEvent<HTMLElement>) => void;
  editing: boolean;
  onEdit: (on: boolean) => void;
  onOpen: (e: MouseEvent) => void;
}) {
  const more = useRef<HTMLButtonElement>(null);
  const was = useRef(false);
  useEffect(() => {
    if (!editing && was.current && document.activeElement === document.body) more.current?.focus();
    was.current = editing;
  }, [editing]);
  if (editing) return <Rename chat={chat} ready={ready} onLeave={() => onEdit(false)} />;
  const label = sessionLabel(chat);
  const onKey = (e: KeyboardEvent) => {
    if (!may || !ready || e.key !== "F2") return;
    e.preventDefault();
    onEdit(true);
  };
  return (
    <li className={may ? "chat-row" : undefined} onKeyDown={onKey}>
      <a
        className="side-row session-row"
        href={`?session=${encodeURIComponent(chat.id)}`}
        aria-current={here ? "page" : undefined}
        aria-keyshortcuts={may ? "F2" : undefined}
        title={away ? "Open in your other window" : undefined}
        onClick={onOpen}
        onAuxClick={(e) => inApp && e.preventDefault()}
      >
        <span className="session-title">{label}</span>
        {away && (
          <>
            <Icon name="app-window" className="sb-mark" />
            <span className="visually-hidden">, open in your other window</span>
          </>
        )}
        <StateDot state={state} />
      </a>
      {may && (
        <button ref={more} type="button" className="icon-btn icon-btn-sm" aria-label={`More about “${label}”`} title="More" aria-haspopup="menu" aria-expanded={menu} onClick={onMenu}>
          <Icon name="ellipsis" />
        </button>
      )}
    </li>
  );
}

/** A chat's title as a field: Enter keeps it, Esc leaves. */
function Rename({ chat, ready, onLeave }: { chat: RowChat; ready: boolean; onLeave: () => void }) {
  const [name, setName] = useState(() => cut(chat.title || chat.first_prompt || ""));
  const [why, setWhy] = useState<string | null>(null);
  const [sent, setSent] = useState(false);
  const field = useRef<HTMLInputElement>(null);
  const whyId = `rename-why-${chat.id}`;
  useEffect(() => field.current?.select(), []);
  const keep = async () => {
    if (sent || !ready || !controller) return;
    const title = clean(name);
    if (!title) return setWhy(EMPTY);
    if (title === chat.title) return onLeave();
    setSent(true);
    try {
      await controller.renameChat(chat.id, title);
      onLeave();
    } catch (error) {
      setWhy(errorText(error));
    } finally {
      setSent(false);
    }
  };
  return (
    <li className="chat-rename">
      <input
        ref={field}
        className="field"
        autoFocus
        aria-label="The chat's name"
        aria-invalid={!!why}
        aria-describedby={whyId}
        value={name}
        readOnly={sent}
        onChange={(e) => {
          setName(cut(e.target.value));
          setWhy(null);
        }}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing) return;
          if (e.key === "Enter") {
            e.preventDefault();
            void keep();
          } else if (e.key === "Escape") {
            // Neither the sheet nor the place behind it closes.
            e.preventDefault();
            e.stopPropagation();
            onLeave();
          }
        }}
      />
      {why ? (
        <p id={whyId} className="chat-rename-bad" role="alert">
          {visible(why)}
        </p>
      ) : (
        <p id={whyId} className="chat-rename-keys">
          <kbd>↵</kbd> keeps it · <kbd>Esc</kbd> leaves it
        </p>
      )}
      <div className="chat-rename-two">
        <button type="button" className="btn btn-secondary btn-sm" disabled={!ready || sent} onClick={() => void keep()}>
          Keep
        </button>
        <button type="button" className="btn btn-ghost btn-sm" onClick={onLeave}>
          Cancel
        </button>
      </div>
    </li>
  );
}
