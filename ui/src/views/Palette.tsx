// Go to anything (UI-DESIGN-2 §5, §2 principle 7): one input over chats, things in the map (`/knowledge find`),
// settings and actions, each result with where it lives on the right. ↑ ↓ move, Enter opens, Esc closes and the
// focus returns to the opener. A native modal <dialog>: the rest of the page is inert while it is open.
import { useEffect, useRef, useState } from "react";
import type { CommandInfo, SessionListResult, SessionSummary, Settings } from "../gen";
import { parseAnswer } from "../pages/knowledge/data";
import { findSettings, openSetting } from "../pages/settings/search";
import { app, commandFor } from "../state/app";
import { openNode, openPage, SETTINGS_SECTIONS, type SettingsTab } from "../state/dialogs";
import { findModel, matches, modelName, modelSections, providerName, recentModels } from "../state/models";
import { trustWaiting } from "../state/slot";
import { createStore, slot, useStore } from "../state/store";
import { controller } from "../start";
import { setTheme, useTheme } from "../theme";
import { start, terminals, toggle } from "../terminal/state";
import { W } from "../terminal/words";
import { visible } from "../text/visible";
import type { PaletteProps } from "./places";
import { sessionLabel } from "./Sidebar";
import { shownLevel } from "./Pickers";
import { webActions } from "./webActions";

/** Whether the palette is open (⌘K, "Go to anything", bare `/resume`). */
export const palette = createStore<{ open: boolean }>({ open: false });
export const openPalette = () => palette.setState({ open: true });
/** ⌘K on a Mac, Ctrl+K elsewhere (both open it everywhere). */
export const PALETTE_KEY = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform) ? "⌘K" : "Ctrl+K";

export interface PaletteResult {
  group: "Chats" | "Models" | "In the map" | "Settings" | "Do";
  /** What the row says (already through `visible` when it is model or project text). */
  label: string;
  /** Where it lives, or its key, on the right. */
  where: string;
  run: () => void;
}

const SECTION_WORDS: Record<SettingsTab, string> = {
  overview: "Overview",
  models: "Models",
  providers: "Providers and keys",
  permissions: "Permissions",
  isolation: "Isolation",
  verify: "Checks",
  connections: "Connections (MCP servers)",
  skills: "Skills and plugins",
  agents: "Agents and commands",
  code: "Code helpers",
  web: "Web",
  memory: "Memory and context",
  knowledge: "Knowledge and chats",
  team: "Team and forges",
  appearance: "Appearance",
  terminal: "Terminal",
  server: "Server and data",
  layers: "Settings file",
  about: "About",
};

const has = (text: string, q: string) => text.toLowerCase().includes(q);

/** The palette's "Settings" group (Design §5.3.3): the sections by name, then every row by its label, meaning and
 * config key; a row opens its section and lands on it. */
export function settingsResults(query: string): PaletteResult[] {
  const q = query.trim().toLowerCase();
  if (!q) return [];
  const sections: PaletteResult[] = SETTINGS_SECTIONS.filter((s) => has(SECTION_WORDS[s], q) || has(s, q)).map((s) => ({
    group: "Settings",
    label: SECTION_WORDS[s],
    where: "Settings",
    run: () => openPage("settings", s),
  }));
  // Settings with a key, by their label or key only: the meaning is for Find a setting, where it is shown. The name in
  // the file is shown only when it is what matched (Q7: it lives in Details).
  const rows: PaletteResult[] = findSettings(q)
    .filter((h) => !!h.row.key && (has(h.row.key, q) || has(h.row.label, q)))
    .map((h) => ({
    group: "Settings",
    label: h.row.label,
    where: has(h.row.label, q) ? h.sectionTitle : h.row.key!,
    run: () => openSetting(h.section, h.row.id),
  }));
  return [...sections, ...rows];
}

/** The "Models" group (UIB1): the model picker's own list for the query (Favourites, Recent, then each provider's
 * group), at most five, each by its name with its provider; choosing one switches this chat as the picker does. */
export function modelResults(query: string, settings: Settings | undefined): PaletteResult[] {
  const q = query.trim();
  if (q.length < 2) return [];
  const { models, favorites, sessions } = app.getState();
  const current = findModel(models, settings?.model);
  return modelSections(models, favorites, recentModels(models, sessions))
    .flatMap((s) => s.models)
    .filter((m) => matches(m, q))
    .slice(0, 5)
    .map((m) => ({
      group: "Models",
      label: `Use ${modelName(m)}`,
      where: m === current ? "in use" : providerName(m.provider),
      run: () => {
        if (m === current) return;
        const level = shownLevel(m, settings);
        void controller?.op({
          type: "set_model",
          model: m.id,
          thinking: m.reasoning ? level.thinking : null,
          reasoning_budget: m.reasoning && level.thinking ? level.budget : null,
        });
      },
    }));
}

/** What the page itself can do, then the catalog's commands (never a project's: its text was chosen by the
 * repository, so it is never run from one key). */
function actions(commands: CommandInfo[], waiting: number, theme: string, terminal: boolean): PaletteResult[] {
  const out: PaletteResult[] = [
    { group: "Do", label: "New chat", where: "", run: () => void controller?.newChat() },
    { group: "Do", label: "Open the knowledge map", where: "Knowledge", run: () => openPage("knowledge") },
  ];
  // After the palette is gone, which gives the focus back to where it was.
  if (terminal) out.push({ group: "Do", label: W.terminal, where: "⌃`", run: () => requestAnimationFrame(() => void toggle()) });
  if (terminal) out.push({ group: "Do", label: W.another, where: "", run: () => requestAnimationFrame(() => void start()) });
  if (waiting > 0) out.push({ group: "Do", label: "Review what waits to run", where: `${waiting} waiting`, run: () => openPage("review") });
  out.push({ group: "Do", label: "Settings", where: "", run: () => openPage("settings") });
  const themes: [string, string][] = [
    ["dark", "Switch to the dark theme"],
    ["light", "Switch to the light theme"],
    ["system", "Follow the system theme"],
  ];
  for (const [value, label] of themes) {
    if (value !== theme) out.push({ group: "Do", label, where: "Appearance", run: () => setTheme(value as "dark" | "light" | "system") });
  }
  out.push({
    group: "Do",
    label: "Third-party licences",
    where: "licenses.txt",
    run: () => void window.open("/licenses.txt", "_blank", "noopener,noreferrer"),
  });
  for (const c of commands) {
    if (c.hidden || c.project || (c.name === "terminal" && c.source === "builtin")) continue; // `/terminal` is above
    out.push({
      group: "Do",
      label: visible(c.summary),
      where: `/${visible(c.name)}`,
      // One taking arguments goes to the composer to be finished there; the others run as if typed.
      run: () => (c.takes_args ? fillComposer(`/${c.name} `) : void controller?.submit(`/${c.name}`, webActions)),
    });
  }
  return out;
}

/** shortcut: the composer's draft is its own local state (W3's file), so the palette types into the editor the way
 * a person would (the native setter and an input event React listens to); a composer API replaces this if one comes. */
function fillComposer(text: string): void {
  openPage(null);
  requestAnimationFrame(() => {
    const editor = document.querySelector<HTMLTextAreaElement>('form[aria-label="Composer"] textarea');
    if (!editor) return;
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set?.call(editor, text);
    editor.dispatchEvent(new Event("input", { bubbles: true }));
    editor.focus();
  });
}

/** Chats: the server searches when there is a query (the list here may be a page of it). */
function useChats(query: string): SessionSummary[] {
  const sessions = useStore(app, (s) => s.sessions);
  const [found, setFound] = useState<SessionSummary[] | null>(null);
  useEffect(() => {
    const q = query.trim();
    setFound(null);
    if (!q || !controller) return;
    let live = true;
    const t = setTimeout(() => {
      controller
        ?.request<SessionListResult>("session/list", { query: q })
        .then((r) => live && setFound(r.sessions))
        .catch(() => {});
    }, 150);
    return () => {
      live = false;
      clearTimeout(t);
    };
  }, [query]);
  const q = query.trim().toLowerCase();
  return found ?? sessions.filter((s) => !q || has(sessionLabel(s), q));
}

interface MapHit {
  key: string;
  label: string;
  where: string;
}

/** Things in the map: `/knowledge find` (the store's index), after a pause in typing. Its reply stays out of the
 * transcript. */
function useMapHits(query: string): MapHit[] {
  const [hits, setHits] = useState<MapHit[]>([]);
  useEffect(() => {
    const q = query.trim();
    setHits([]);
    if (q.length < 2 || !controller) return;
    let live = true;
    const t = setTimeout(() => {
      if (!controller) return;
      commandFor(controller, "knowledge", `find ${q}`)
        .then((reply) => {
          const data = reply.data as { answer?: unknown } | null | undefined;
          const answer = reply.is_error ? null : parseAnswer(data && typeof data === "object" ? data.answer : null);
          if (!live || answer?.kind !== "found") return;
          setHits(
            answer.hits.slice(0, 6).map((h) => ({
              key: h.key,
              label: visible(h.label),
              where: [h.kind, h.evidence.path ? visible(h.evidence.path) : ""].filter(Boolean).join(" · "),
            })),
          );
        })
        .catch(() => {});
    }, 200);
    return () => {
      live = false;
      clearTimeout(t);
    };
  }, [query]);
  return hits;
}

export function Palette({ commands, onClose }: PaletteProps) {
  const dialog = useRef<HTMLDialogElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const [query, setQuery] = useState("");
  // The highlighted row by what it is, not where it is: chats and map hits arrive after a pause and go above the
  // actions, and the row under a person's Enter must not change while they arrive (UID-W7).
  const [pick, setPick] = useState<{ query: string; key: string } | null>(null);
  const current = useStore(slot, (s) => s.sessionId);
  const settings = useStore(slot, (s) => s.settings);
  useStore(app, (s) => s.models);
  useEffect(() => void controller?.refreshModels(), []);
  const waiting = useStore(slot, trustWaiting);
  const { choice } = useTheme();
  const terminal = useStore(terminals, (s) => s.info !== null);
  const chats = useChats(query);
  const hits = useMapHits(query);

  useEffect(() => {
    const d = dialog.current;
    const opener = document.activeElement as HTMLElement | null;
    if (d && !d.open) d.showModal?.();
    return () => {
      d?.close?.();
      opener?.focus?.();
    };
  }, []);

  const q = query.trim().toLowerCase();
  const found: PaletteResult[] = [
    ...chats.slice(0, q ? 6 : 5).map((s) => ({
      group: "Chats" as const,
      label: sessionLabel(s),
      where: s.id === current ? "this chat" : "",
      run: () => {
        openPage(null);
        if (s.id !== current) void controller?.op({ type: "load_session", id: s.id });
      },
    })),
    ...modelResults(query, settings),
    ...hits.map((h) => ({ group: "In the map" as const, label: h.label, where: h.where, run: () => openNode(h.key) })),
    ...settingsResults(query).slice(0, 4),
    ...actions(commands, waiting, choice, terminal)
      .filter((r) => !q || has(r.label, q) || has(r.where, q))
      .slice(0, q ? 8 : 6),
  ];
  // A result named exactly what was typed comes first after the chats ("settings" opens Settings, not the Settings
  // file section). The start of "Terminal" does too: three letters mean the terminal and not a setting about it
  // (docs/design/notes/TM0.md, proposal 13).
  const opens = (r: PaletteResult) => r.group === "Do" && r.label === W.terminal;
  const named = (r: PaletteResult) => r.group !== "Chats" && r.label.toLowerCase() === q;
  const start3 = q.length > 2 && W.terminal.toLowerCase().startsWith(q) ? found.findIndex(opens) : -1;
  const exact = start3 < 0 ? found.findIndex(named) : start3;
  const lead = found.filter((r) => r.group === "Chats").length;
  const rows = exact > lead ? [...found.slice(0, lead), found[exact]!, ...found.slice(lead).filter((r) => r !== found[exact])] : found;
  const keyOf = (r: PaletteResult) => `${r.group}\u0000${r.label}\u0000${r.where}`;
  const picked = pick?.query === query ? rows.findIndex((r) => keyOf(r) === pick.key) : -1;
  const at = Math.max(0, picked);
  const first = rows[0];
  useEffect(() => {
    // A new query starts on its first row, held there as later results arrive.
    if (pick?.query !== query && first) setPick({ query, key: keyOf(first) });
  });

  useEffect(() => {
    list.current?.querySelector(`#palette-${at}`)?.scrollIntoView?.({ block: "nearest" });
  }, [at]);

  const choose = (r: PaletteResult | undefined) => {
    if (!r) return;
    onClose();
    r.run();
  };

  const onKey = (e: React.KeyboardEvent) => {
    const move = (to: number) => {
      e.preventDefault();
      const r = rows[Math.max(0, Math.min(rows.length - 1, to))];
      if (r) setPick({ query, key: keyOf(r) });
    };
    if (e.key === "ArrowDown") move(at + 1);
    else if (e.key === "ArrowUp") move(at - 1);
    else if (e.key === "Home" && e.ctrlKey) move(0);
    else if (e.key === "End" && e.ctrlKey) move(rows.length - 1);
    else if (e.key === "Enter") {
      e.preventDefault();
      choose(rows[at]);
    }
  };

  const groups: { name: string; items: [PaletteResult, number][] }[] = [];
  rows.forEach((r, i) => {
    const last = groups[groups.length - 1];
    if (last?.name === r.group) last.items.push([r, i]);
    else groups.push({ name: r.group, items: [[r, i]] });
  });
  return (
    <dialog
      ref={dialog}
      className="palette"
      aria-label="Go to anything"
      onClose={onClose}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      onMouseDown={(e) => e.target === dialog.current && onClose()}
    >
      <input
        className="palette-input"
        role="combobox"
        aria-label="Go to anything"
        aria-expanded="true"
        aria-controls="palette-list"
        aria-autocomplete="list"
        aria-activedescendant={rows.length ? `palette-${at}` : undefined}
        placeholder="Go to a chat, a thing in the map, a setting or a command"
        autoComplete="off"
        spellCheck={false}
        value={query}
        onChange={(e) => setQuery(e.target.value)}
        onKeyDown={onKey}
      />
      <div className="palette-list" id="palette-list" role="listbox" aria-label="Results" ref={list}>
        {groups.map((g) => (
          <div key={g.name} role="group" aria-labelledby={`palette-g-${g.name.replace(/\W/g, "")}`}>
            <div className="palette-group" id={`palette-g-${g.name.replace(/\W/g, "")}`} role="presentation">
              {g.name}
            </div>
            {g.items.map(([r, i]) => (
              <div
                key={i}
                id={`palette-${i}`}
                role="option"
                aria-selected={i === at}
                className="palette-row"
                onMouseMove={() => i !== at && setPick({ query, key: keyOf(r) })}
                onClick={() => choose(r)}
              >
                <span className="palette-label">{r.label}</span>
                {r.where && <span className="palette-where">{r.where}</span>}
              </div>
            ))}
          </div>
        ))}
      </div>
      {rows.length === 0 && <p className="palette-empty">Nothing matches “{query}”.</p>}
      <div className="palette-foot" aria-hidden="true">
        <span>
          <kbd>↑</kbd>
          <kbd>↓</kbd> move
        </span>
        <span>
          <kbd>↵</kbd> open
        </span>
        <span>
          <kbd>Esc</kbd> close
        </span>
      </div>
    </dialog>
  );
}

