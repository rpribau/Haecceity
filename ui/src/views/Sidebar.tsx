// The sidebar (UI-DESIGN-2 §4.1): the project, New chat, Go to anything ⌘K, Knowledge, Review (only while something
// waits), the chats by day with their state, Settings at the foot. At ≤ 860 px it is a sheet from the header's menu
// button; Esc or a tap outside closes it.
import { useEffect, type MouseEvent } from "react";
import type { SessionSummary } from "../gen";
import { Icon } from "../icons/Icon";
import { app, groupSessions, teamUpdates, type AppState } from "../state/app";
import { openPage, pages } from "../state/dialogs";
import { trustWaiting, type SlotState } from "../state/slot";
import { slot as slotStore, useStore } from "../state/store";
import { controller } from "../start";
import { visible } from "../text/visible";
import { openPalette, PALETTE_KEY } from "./Palette";
import { refreshTeam, showTeam, team } from "../pages/team/state";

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
  const { sessions, panel, commands } = useStore(app, (s: AppState) => s);
  const teamName = useStore(team, (s) => s.status?.team?.name ?? null);
  const teamChanged = useStore(teamUpdates, (s) => s.last);
  const hasTeamCommand = commands.some((c) => c.name === "team");
  // Team is a place only while a team is configured (KNOWLEDGE-CORE-2 §10.3): `/team` once connected, again on each
  // `team_updated`.
  useEffect(() => {
    if (ready && hasTeamCommand) void refreshTeam();
  }, [ready, hasTeamCommand, teamChanged]);
  const view = useStore(slotStore, (s) => s);
  const place = useStore(pages, (s) => s.page);
  const review = trustWaiting(view);
  const current = view.sessionId;
  const state = chatState(view);
  const go = (to: () => void) => () => {
    closeSheet();
    to();
  };
  // A row is a link to `?session=<id>`, so a middle click or ⌘-click opens the chat in a new tab; a plain click opens
  // it here.
  const open = (id: string) => (e: MouseEvent) => {
    if (e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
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
          <span className="project-where" title="Connected to hae serve on this machine">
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
      {teamName !== null && (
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
                  <li key={s.id}>
                    <a
                      className="side-row session-row"
                      href={`?session=${encodeURIComponent(s.id)}`}
                      aria-current={mine && place === "chat" ? "page" : undefined}
                      onClick={open(s.id)}
                    >
                      {/* The open chat's title is the slot's: a rename shows at once, before the list is read again. */}
                      <span className="session-title">{mine && view.title ? visible(view.title).slice(0, 80) : sessionLabel(s)}</span>
                      {mine && <StateDot state={state} />}
                    </a>
                  </li>
                );
              })}
            </ul>
          </section>
        ))}
      </div>
      <div className="sidebar-foot">
        <button type="button" className="side-row" aria-current={place === "settings" ? "page" : undefined} onClick={go(() => openPage("settings"))}>
          <Icon name="settings" />
          Settings
        </button>
      </div>
    </nav>
  );
}
