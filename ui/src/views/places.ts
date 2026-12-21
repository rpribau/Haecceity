// The seams of design 2 (UI-DESIGN-2-PLAN §2, B0): the components one wave-1 package renders and another fills, with
// their props typed, so W1, W2, W3, W5a, W5b and W6 compile against each other from the same base.
//
// Each stub keeps today's behaviour where one exists (it delegates to the 0.2 component), so the app works while the
// packages land in any order. The owner of a stub replaces ONLY its own section with
// `export { X } from "<its file>";` (or the real body) and leaves the other sections alone; the sections are apart so
// the merges do not touch. Who renders and who fills:
//
//   Palette   rendered by W1 (Sidebar ⌘K, App)           filled by W1 (views/Palette.tsx)
//   AskSlot   rendered by W2 (the waiting work line)       filled by W3 (dialogs/Cards.tsx)
//   Outcome   rendered by W2 (end of a turn)               filled by W2 (render/Outcome.tsx); links filled by W6
//   Review    rendered by W1 (App, page "review")          filled by W5a (pages/Review.tsx)
//   Settings  rendered by W1 (App, page "settings")        filled by W5b (pages/settings/Settings.tsx)
//   Knowledge rendered by W1 (App, page "knowledge")       filled by W6 (knowledge/Explorer.tsx)
//   Team      rendered by TK5 (App, page "team")           filled by TK5 (team/Team.tsx)
//
// The file is .ts (createElement, no JSX) so it stays a list of contracts, not a view.
import type { CommandInfo, PermissionRequest, Verdict as VerdictData } from "../gen";
import type { SettingsTab } from "../state/dialogs";

/** A thing in the knowledge map as the chat links to it (`/knowledge open <key>` opens it). Opening one is
 * `openNode(key)` in state/dialogs.ts, from any package. */
export interface MapLink {
  /** The store key (`file:crates/…/x.rs`, `sym:…`, `turn:<session>/<n>`). */
  key: string;
  /** The store kind (`File`, `Symbol`, `Topic` …). */
  kind: string;
  /** What the row says; model or project text: shown through `visible`. */
  label: string;
  /** Who put it in the map: files (tree-sitter, git), a conversation, or the model (violet, rejectable). */
  origin: "files" | "conversation" | "model";
}

// ---------------------------------------------------------------- Palette (W1)

export interface PaletteProps {
  /** The command catalog (`commands/list`), searched under "Do". */
  commands: CommandInfo[];
  /** Esc, a click outside, or a result chosen: the caller unmounts it and returns focus to the opener. */
  onClose: () => void;
}

/** ⌘K "Go to anything" (Design §5): chats, things in the map, commands and settings (W1: views/Palette.tsx; its
 * "Settings" group is `settingsResults` there, which W5b fills). */
export { Palette } from "./Palette";

// ---------------------------------------------------------------- AskSlot (W3)

export interface AskSlotProps {
  /** The open ask (permission, plan or question: `askKind`). */
  request: PermissionRequest;
  /** Its place among the slot's open asks, from 0, and how many there are ("1 of 3 waiting"). */
  index: number;
  total: number;
  /** The model's text written before the call (raw): the ask shows its last sentence as the reason, escaped. */
  before: string;
  /** The connection is down: the buttons wait ("Answers wait until the connection is back"). */
  offline: boolean;
}

/** The ask in place, at its waiting work line (Design §6.3). Never takes focus; no global key answers it. */
export { AskSlot } from "../dialogs/Cards";

// ---------------------------------------------------------------- Outcome (W2, links W6)

export interface OutcomeProps {
  verdict: VerdictData;
  /** The files, symbols and model-named things the turn touched (Design §6.5 "In the map"); empty until W6. */
  inMap: MapLink[];
  /** What the model named from this turn ("Learned"); empty until W6. */
  learned: MapLink[];
}

/** The outcome line under a turn (Design §6.5). */
export { Outcome } from "../render/Outcome";

// ---------------------------------------------------------------- Review (W5a)

/** Review reads its queue from the stores (`trustView`, the slot, the memory command); it takes no props. */
export type ReviewProps = Record<string, never>;

/** Everything waiting for a decision outside a chat (Design §5): trust items and memory writes in one queue. */
export { Review } from "../pages/Review";

// ---------------------------------------------------------------- Settings (W5b)

export interface SettingsProps {
  /** The open section (`pages.tab`, `#settings=<id>`); switching is `openPage("settings", section)`. */
  tab: SettingsTab;
}

/** Settings (Design §5.3): the section rail in five groups, Find a setting, and the rows. */
export { Settings } from "../pages/settings/Settings";

// ---------------------------------------------------------------- Knowledge (W6)

export interface KnowledgeProps {
  /** The node to open in place (`openNode`, `#knowledge=<key>`); null opens the map. */
  node: string | null;
}

/** The knowledge explorer (Design §9). */
export { Explorer as Knowledge } from "../pages/knowledge/Explorer";

// ---------------------------------------------------------------- Team (TK5)

/** The Team place (KNOWLEDGE-CORE-2 §10.3): the team map, the board, triage, directives, the ontology, a person. It
 * reads its view from `pages/team/state.ts`; it takes no props. */
export { Team } from "../pages/team/Team";
