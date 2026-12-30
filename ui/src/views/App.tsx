// The shell of design 2 (UI-DESIGN-2 §4.1, §5): the sidebar and one place at a time (Chat, Knowledge, Review,
// Settings); no rail, no status bar. The chat stays mounted while another place is open, so its scroll and draft
// survive. Landmarks of UI.md §6.8, F6 / Shift+F6 between regions (D12), ⌘K / Ctrl+K for the palette, and one polite
// live region that says when a turn ends or the mode changes (never the streamed text).
import "../theme.css";
import "../base.css";
import "./layout.css";
import "../render/render.css";
import "./controls.css";
import { memo, useEffect, useRef, useState } from "react";
import { app, commandFor, MODE_WORDS, OFFERED, type AppState } from "../state/app";
import { settingsData } from "../pages/settings/data";
import { places } from "../state/places";
import { emptyChat, onlyWords, trustWaiting } from "../state/slot";
import { connection, slot, useStore, type ConnectionState } from "../state/store";
import { visible } from "../text/visible";
import { controller } from "../start";
import { Composer, KeyHints } from "./Composer";
import { Connection, ShellUnread } from "./Connection";
import { Header, PlaceHeader } from "./Header";
import { CardHost } from "../dialogs/Cards";
import { Pairing, Updated } from "../dialogs/FirstRun";
import { openPage, pages, type Page } from "../state/dialogs";
import { Icon } from "../icons/Icon";
import { palette } from "./Palette";
import { Knowledge, Palette as PaletteView, Review, Settings, Team } from "./places";
import { Setup } from "../pages/setup/Setup";
import { AgentPicker, ModeMenu, ModelPicker } from "./Pickers";
import { Sidebar } from "./Sidebar";
import { StatusStack } from "./StatusStack";
import { Toasts } from "./Toasts";
import { Transcript } from "./Transcript";
import { ChatSheetHost } from "../dialogs/ChatSheets";
import { PlaceSheetHost } from "../dialogs/PlaceSheets";
import { Dock, useNarrow } from "../terminal/Dock";
import { CornerButton } from "../terminal/Tabs";
import { TermSheetHost } from "../terminal/Sheets";
import { focusTerminal, hide, terminals, toggle } from "../terminal/state";
import type { Combo } from "../terminal/frame";
import { viewer } from "../render/Picture";
import { ViewerHost } from "./Viewer";
import { FolderChooserHost } from "./FolderChooser";
import { inApp } from "../wire/app";

// Drawn again when something of theirs changes, not at every word of an answer.
const Side = memo(Sidebar);
const Status = memo(StatusStack);
const Editor = memo(Composer);

const WAITING: Record<ConnectionState["status"], string> = {
  unpaired: "Not paired.",
  pairing: "Pairing…",
  connecting: "Connecting…",
  ready: "",
  reconnecting: "Reconnecting…",
  closed: "Disconnected.",
  stopped: "", // the line above says it
  outdated: "",
};

/** What the map holds, for the empty chat's one sentence (`/knowledge`, read once per new chat; null when the store
 * is off or empty). */
function useKnown(ready: boolean, empty: boolean, session: string): { nodes: number; files: number; sessions: number } | null {
  const [known, setKnown] = useState<{ nodes: number; files: number; sessions: number } | null>(null);
  const asked = useRef("");
  useEffect(() => {
    if (!ready || !empty || !session || asked.current === session || !controller) return;
    asked.current = session;
    commandFor(controller, "knowledge")
      .then((reply) => {
        const map = (reply.data as { map?: Record<string, unknown> } | null | undefined)?.map;
        const n = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? v : 0);
        setKnown(!reply.is_error && map && n(map.nodes) > 0 ? { nodes: n(map.nodes), files: n(map.files), sessions: n(map.sessions) } : null);
      })
      .catch(() => setKnown(null));
  }, [ready, empty, session]);
  return known;
}

const count = (n: number, one: string, many = `${one}s`) => `${n.toLocaleString("en-US")} ${n === 1 ? one : many}`;

function Stage({ state, waiting, known }: { state: ConnectionState; waiting: number; known: ReturnType<typeof useKnown> }) {
  if (state.status === "ready") {
    return (
      <div className="empty-state empty-ready">
        <ShellUnread />
        <h2 className="hero">{state.project ? visible(state.project.name) : "This project"}</h2>
        {known && (
          <p className="known">
            Haecceity knows{" "}
            <a
              href="#knowledge"
              className="link"
              onClick={(e) => {
                e.preventDefault();
                openPage("knowledge");
              }}
            >
              {count(known.nodes, "thing")} in this project
            </a>
            : {count(known.files, "file")} and {count(known.sessions, "past session")}.
          </p>
        )}
        {waiting > 0 && (
          <div className="after">
            <h3>Waiting for you</h3>
            <button type="button" className="side-row" onClick={() => openPage("review")}>
              <span className="state-dot state-waiting" aria-hidden="true" />
              <span className="grow">
                {waiting} project {waiting === 1 ? "item has" : "items have"} not run yet
              </span>
              <span className="after-where">review</span>
            </button>
          </div>
        )}
      </div>
    );
  }
  if (state.status === "unpaired") return <Pairing message={state.message} />;
  if (state.end) return null; // the line above the chat says it
  return (
    <div className="empty-state">
      <p className="working">
        <Icon name="loader-circle" className="spin" />
        <span>{state.message ?? WAITING[state.status]}</span>
      </p>
    </div>
  );
}

/** F6 regions in order: the sidebar, the open place (transcript, the open ask or card question inside it, status
 * stack, composer), the terminals under it. */
const REGIONS = [
  'nav[aria-label="Chats and places"]',
  'main[aria-label="Transcript"]',
  "section.ask",
  'section[aria-label="Status"]',
  'form[aria-label="Composer"] textarea',
  "#tm-pane",
  "main.place",
];

function moveRegion(back: boolean) {
  const nodes = REGIONS.map((q) => document.querySelector<HTMLElement>(q)).filter(
    (n): n is HTMLElement => n !== null && n.offsetParent !== null && !n.closest("[inert]"),
  );
  if (!nodes.length) return;
  // The innermost region holding the focus (the ask sits inside the transcript).
  let at = -1;
  nodes.forEach((node, i) => {
    if (node.contains(document.activeElement)) at = i;
  });
  const n = nodes.length;
  const next = at < 0 ? nodes[back ? n - 1 : 0]! : nodes[(at + (back ? n - 1 : 1)) % n]!;
  if (next.id === "tm-pane") return focusTerminal(true);
  if (!next.hasAttribute("tabindex") && !/^(TEXTAREA|INPUT|BUTTON|A)$/.test(next.tagName)) next.tabIndex = -1;
  next.focus();
}

const PLACE_TITLE: Record<Exclude<Page, "chat">, string> = { knowledge: "Knowledge", team: "Team", review: "Review", settings: "Settings", setup: "Set-up" };

/** Review, Settings or Knowledge: its title and the package's view (places.ts). Esc goes back to the chat unless
 * the view used it (the explorer goes back a level first). */
function Place({ page }: { page: Exclude<Page, "chat"> }) {
  const open = useStore(pages, (s) => s);
  // Read while rendering, before the view's own effects can move the focus inside.
  const [opener] = useState(() => document.activeElement);
  const self = useRef<HTMLElement>(null);
  useEffect(() => {
    // A person opened it: the focus moves into it (unless its view already placed it), so Esc and Tab act here.
    if (!self.current?.contains(document.activeElement)) self.current?.focus({ preventScroll: true });
    return () => (opener as HTMLElement | null)?.focus?.();
  }, [opener]);
  return (
    <main
      ref={self}
      tabIndex={-1}
      className="place"
      aria-label={PLACE_TITLE[page]}
      onKeyDown={(e) => e.key === "Escape" && !e.defaultPrevented && openPage(null)}
    >
      <PlaceHeader title={PLACE_TITLE[page]} />
      {inApp && <Connection />}
      <div className="place-body">
        <div className="place-inner">
          {page === "review" && <Review />}
          {page === "settings" && open.tab && <Settings tab={open.tab} />}
          {page === "knowledge" && <Knowledge node={open.node} />}
          {page === "team" && <Team />}
          {page === "setup" && <Setup />}
        </div>
      </div>
    </main>
  );
}

export function App() {
  const state = useStore(connection, (s) => s);
  const view = useStore(slot, (s) => s);
  // The slot for what stands around the transcript: the same object while only words of the answer arrive.
  const calm = useRef(view);
  if (!onlyWords(calm.current, view)) calm.current = view;
  const ui = useStore(app, (s: AppState) => s);
  const open = useStore(pages, (s) => s);
  const paletteOpen = useStore(palette, (s) => s.open);
  const ready = state.status === "ready";
  const [said, setSaid] = useState("");
  const docked = useStore(terminals, (s) => s.open);
  const offered = useStore(terminals, (s) => s.info !== null);
  const narrow = useNarrow();
  const last = useRef({ busy: view.busy, mode: view.mode });
  // A chat with no folder has no map to ask.
  const noFolder = useStore(places, (s) => s.noFolder);
  const known = useKnown(ready && !noFolder, emptyChat(view.blocks) && !view.busy, view.sessionId);

  useEffect(() => {
    const before = last.current;
    if (before.busy && !view.busy) setSaid("Haecceity finished.");
    else if (before.mode && view.mode && before.mode !== view.mode) setSaid(`Mode: ${MODE_WORDS[view.mode].word}.`);
    last.current = { busy: view.busy, mode: view.mode };
  }, [view.busy, view.mode]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "F6") {
        e.preventDefault();
        moveRegion(e.shiftKey);
      } else if (e.ctrlKey && (e.key === "`" || e.code === "Backquote")) {
        // By place too: on many keyboards ` is a dead accent. Not over an open question.
        e.preventDefault();
        if (!document.querySelector('dialog[open], [aria-modal="true"]')) void toggle();
      } else if ((e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        palette.setState({ open: true });
      } else if (e.key === "Escape" && app.getState().panel !== null) {
        // Any panel (the sheet, a picker): read from the store, so an Esc that comes before the panel has drawn (the
        // store notifies on the next frame) still closes it instead of being lost (UID-W7).
        app.setState({ panel: null });
      }
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, []);

  // Switched on or off in Settings: what this connection offers is from before.
  const allowed = useStore(settingsData, (s) => s.host && OFFERED.map((key) => s.host!.rows.find((r) => r.key === key)?.value).join()) ?? undefined;
  const allowedBefore = useRef(allowed);
  useEffect(() => {
    if (allowed === undefined) return;
    if (allowedBefore.current !== undefined && allowedBefore.current !== allowed) controller?.renew();
    allowedBefore.current = allowed;
  }, [allowed]);
  // At the narrow width the terminals cover the chat, so a picture and they are never open together (§6.5).
  const looking = useStore(viewer, (s) => s.at !== null);
  useEffect(() => {
    if (looking && docked && narrow) hide(false);
  }, [looking, docked, narrow]);
  const onCombo = (combo: Combo) => {
    if (combo === "ctrl+`") void toggle();
    else if (combo === "cmd+k") palette.setState({ open: true });
    else moveRegion(combo === "shift+f6");
  };

  const chat = open.page === "chat";
  return (
    <div className="shell" data-connection={state.status}>
      {ui.panel === "sessions" && <div className="sheet-scrim" aria-hidden="true" onClick={() => app.setState({ panel: null })} />}
      <Side ready={ready} project={state.project?.name} />
      <div className="stage" hidden={!chat}>
        <div className="tm-chat" inert={docked && narrow}>
          <Header title={view.title} ready={ready} />
          <Connection />
          {state.status === "outdated" && state.end?.end === "version" ? (
            <main className="transcript" aria-label="Transcript">
              <Updated end={state.end} />
            </main>
          ) : (
            <Transcript
              blocks={view.blocks}
              pending={view.pending}
              todos={view.todos}
              steering={view.steering}
              offline={!ready}
              card={view.busy ? null : view.card}
              empty={<Stage state={state} waiting={trustWaiting(view)} known={known} />}
              notes={!!view.sessionId && ui.commands.some((c) => c.name === "note")}
            />
          )}
          <div className="dock">
            <div className="dock-inner">
              <Status slot={calm.current} />
              <CardHost pending={view.pending} busy={view.busy} />
              <div className="composer-wrap">
                {ui.panel === "model" && <ModelPicker models={ui.models} settings={view.settings} />}
                {ui.panel === "agent" && <AgentPicker agents={ui.agents} current={view.settings?.agent} />}
                {ui.panel === "mode" && <ModeMenu mode={view.mode} yolo={ui.yoloAllowed} />}
                <Editor slot={calm.current} ready={ready} />
              </div>
              <KeyHints busy={view.busy} />
            </div>
          </div>
          {offered && <CornerButton />}
        </div>
        {offered && <Dock offline={!ready} onCombo={onCombo} />}
      </div>
      {!chat && <Place key={open.page} page={open.page as Exclude<Page, "chat">} />}
      <Toasts />
      <ChatSheetHost />
      <PlaceSheetHost />
      <FolderChooserHost />
      <ViewerHost />
      <TermSheetHost />
      {paletteOpen && <PaletteView commands={ui.commands} onClose={() => palette.setState({ open: false, only: null })} />}
      <div className="visually-hidden" aria-live="polite">
        {state.message ?? said}
      </div>
    </div>
  );
}
