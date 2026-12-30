// The sidebar (UI-DESIGN-2 §4.1): the project, New chat, Go to anything ⌘K, Knowledge, Review (only while something
// waits), the chats by day with their state, Settings at the foot. At ≤ 860 px it is a sheet from the header's menu
// button; Esc or a tap outside closes it.
import { useEffect, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import type { SessionSummary } from "../gen";
import { Icon } from "../icons/Icon";
import { app, errorText, groupSessions, teamUpdates, type AppState } from "../state/app";
import { openPage, pages } from "../state/dialogs";
import { trustWaiting, type SlotState } from "../state/slot";
import { slot as slotStore, useStore } from "../state/store";
import { controller } from "../start";
import { visible } from "../text/visible";
import { inApp } from "../wire/app";
import { openPalette, PALETTE_KEY } from "./Palette";
import { UpdateLine } from "./Update";
import { refreshTeam, showTeam } from "../pages/team/state";

export function sessionLabel(s: SessionSummary): string {
  return visible(s.title || s.first_prompt || s.id).slice(0, 80);
}

export type ChatState = "waiting" | "running" | "failed";

/** The words a chat's state dot stands for (read by screen readers, shown as its title). */
export const CHAT_STATE_WORDS: Record<ChatState, string> = { waiting: "waits for you", running: "running", failed: "failed" };

/** The open chat's state, from what the slot already holds: an ask waiting, a turn running, or a turn that ended in
 * an error. Other chats' states are not on the wire (`session/list` has none), so their rows show none. */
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

export function Sidebar({ ready, project }: { ready: boolean; project?: string }) {
  const { sessions, panel, commands, attach } = useStore(app, (s: AppState) => s);
  const teamChanged = useStore(teamUpdates, (s) => s.last);
  const hasTeamCommand = commands.some((c) => c.name === "team");
  // Team is always a place where the build has `/team` (V0.3.1 §12.2 item 1: with no team it is the start page);
  // `/team` once connected, again on each `team_updated`.
  useEffect(() => {
    if (ready && hasTeamCommand) void refreshTeam();
  }, [ready, hasTeamCommand, teamChanged]);
  const place = useStore(pages, (s) => s.page);
  const review = useStore(slotStore, trustWaiting);
  const current = useStore(slotStore, (s) => s.sessionId);
  const title = useStore(slotStore, (s) => s.title);
  const state = useStore(slotStore, chatState);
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
    closeSheet();
    openPage(null);
    if (id !== current) void controller?.op({ type: "load_session", id });
  };
  const groups = groupSessions(sessions, Date.now());
  return (
    <nav className={`sidebar${panel === "sessions" ? " sheet-open" : ""}`} aria-label="Chats and places">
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
      <button type="button" className="side-row" aria-haspopup="dialog" aria-keyshortcuts="Meta+K Control+K" onClick={go(openPalette)}>
        <Icon name="search" />
        Go to anything
        <kbd className="side-key">{PALETTE_KEY}</kbd>
      </button>
      <button type="button" className="side-row" aria-current={place === "knowledge" ? "page" : undefined} onClick={go(() => openPage("knowledge"))}>
        <Icon name="git-fork" />
        Knowledge
      </button>
      {hasTeamCommand && (
        <button
          type="button"
          className="side-row"
          aria-current={place === "team" ? "page" : undefined}
          onClick={go(() => {
            showTeam("map");
            openPage("team");
          })}
        >
          <Icon name="layout-grid" />
          Team
        </button>
      )}
      {review > 0 && (
        <button type="button" className="side-row" aria-current={place === "review" ? "page" : undefined} onClick={go(() => openPage("review"))}>
          <Icon name="shield-check" />
          Review
          <span className="side-count">
            {review}
            <span className="visually-hidden"> waiting</span>
          </span>
        </button>
      )}
      <div className="session-scroll" role="region" aria-label="Chats">
        {groups.length === 0 && ready && <p className="sidebar-empty">Saved chats of this project appear here.</p>}
        {groups.map((g) => (
          <section key={g.label} aria-label={g.label}>
            <h2 className="sidebar-group">{g.label}</h2>
            <ul className="session-list">
              {g.items.map((s) => {
                const mine = s.id === current;
                return (
                  <ChatRow
                    key={s.id}
                    // The open chat's title is the slot's: a rename shows at once, before the list is read again.
                    chat={mine && title ? { ...s, title } : s}
                    state={mine ? state : null}
                    here={mine && place === "chat"}
                    // Offered where the host takes a person's writes (`attach` in `initialize` has the same gate).
                    may={!!attach}
                    ready={ready}
                    onOpen={open(s.id)}
                  />
                );
              })}
            </ul>
          </section>
        ))}
      </div>
      <div className="sidebar-foot">
        <UpdateLine ready={ready} onAsk={closeSheet} />
        <button type="button" className="side-row" aria-current={place === "settings" ? "page" : undefined} onClick={go(() => openPage("settings"))}>
          <Icon name="settings" />
          Settings
        </button>
      </div>
    </nav>
  );
}

const TITLE_CHARS = 100;
const cut = (text: string) => [...text].slice(0, TITLE_CHARS).join("");
/** As the host cleans it (`clean_title`): one line, no control characters. */
const clean = (text: string) => cut(text.replace(/\s+/g, " ").trim().replace(/\p{Cc}/gu, ""));
const EMPTY = "/rename needs a title: /rename <title>";

/** A chat's row: a link that opens it, and its menu with **Rename** (F2 on the row; V0.3.2-PART-B.md §4.2, the approved
 * mock ui-mock-3/partb.html `rename-*`, as planned). The title is then a field: Enter keeps it, Esc leaves. */
function ChatRow({ chat, state, here, may, ready, onOpen }: { chat: SessionSummary; state: ChatState | null; here: boolean; may: boolean; ready: boolean; onOpen: (e: MouseEvent) => void }) {
  const [menu, setMenu] = useState(false);
  const [name, setName] = useState<string | null>(null);
  const [why, setWhy] = useState<string | null>(null);
  const [sent, setSent] = useState(false);
  const row = useRef<HTMLLIElement>(null);
  const more = useRef<HTMLButtonElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const editing = name !== null;
  const was = useRef(false);
  const label = sessionLabel(chat);
  const whyId = `rename-why-${chat.id}`;
  useEffect(() => {
    if (editing) field.current?.select();
    else if (was.current && document.activeElement === document.body) more.current?.focus();
    was.current = editing;
  }, [editing]);
  useEffect(() => {
    if (!menu) return;
    row.current?.querySelector<HTMLElement>("[role=menuitem]")?.focus();
    const out = (e: Event) => !row.current?.contains(e.target as Node) && setMenu(false);
    document.addEventListener("pointerdown", out);
    return () => document.removeEventListener("pointerdown", out);
  }, [menu]);
  const start = () => {
    setMenu(false);
    setWhy(null);
    setName(cut(chat.title || chat.first_prompt || ""));
  };
  const leave = () => setName(null);
  const keep = async () => {
    if (sent || name === null || !ready || !controller) return;
    const title = clean(name);
    if (!title) return setWhy(EMPTY);
    if (title === chat.title) return leave();
    setSent(true);
    try {
      await controller.renameChat(chat.id, title);
      leave();
    } catch (error) {
      setWhy(errorText(error));
    } finally {
      setSent(false);
    }
  };
  if (editing) {
    return (
      <li ref={row} className="chat-rename">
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
              leave();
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
          <button type="button" className="btn btn-ghost btn-sm" onClick={leave}>
            Cancel
          </button>
        </div>
      </li>
    );
  }
  const onKey = (e: KeyboardEvent) => {
    if (!may) return;
    if (e.key === "F2" && ready) {
      e.preventDefault();
      start();
    } else if (menu && (e.key === "Escape" || e.key === "Tab")) {
      e.preventDefault();
      e.stopPropagation();
      setMenu(false);
      more.current?.focus();
    }
  };
  return (
    <li ref={row} className={may ? "chat-row" : undefined} onKeyDown={onKey}>
      <a className="side-row session-row" href={`?session=${encodeURIComponent(chat.id)}`} aria-current={here ? "page" : undefined} aria-keyshortcuts={may ? "F2" : undefined} onClick={onOpen} onAuxClick={(e) => inApp && e.preventDefault()}>
        <span className="session-title">{label}</span>
        <StateDot state={state} />
      </a>
      {may && (
        <button
          ref={more}
          type="button"
          className="icon-btn icon-btn-sm"
          aria-label={`More about “${label}”`}
          title="More"
          aria-haspopup="menu"
          aria-expanded={menu}
          onClick={() => setMenu(!menu)}
        >
          <Icon name="ellipsis" />
        </button>
      )}
      {menu && (
        <div className="popover chat-menu" role="menu" aria-label={`More about “${label}”`}>
          <button type="button" className="side-row" role="menuitem" disabled={!ready} onClick={start}>
            Rename
            <kbd className="side-key">F2</kbd>
          </button>
        </div>
      )}
    </li>
  );
}
