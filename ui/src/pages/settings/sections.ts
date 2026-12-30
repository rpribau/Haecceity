// The frame of Settings' sections and rows (SETTINGS-UI.md §9.0, [A19]). The words live in one file per section,
// `rows/<section>.ts`, written by the package that owns the section; this file only defines what a section and a row
// are, lists the sections in the rail's order and groups them. A row names the table pattern it writes (`key`); the
// host's `settings/get` row of that pattern gives its control (by kind), its value, its origin, its class and whether
// the page offers it yet (`page`). How a later package adds a section, a row and a sheet: docs/design/notes/ST5.md.
import type { ComponentType } from "react";
import type { SettingRow } from "../../gen";
import type { SettingsTab } from "../../state/dialogs";
import type { ControlEnv } from "./controls";
import { visible } from "../../text/visible";
import { ROW_FILES } from "./rows";

/** What a row's own control receives (a later package's sheet or picker: the model sheet, a server's sheet). It writes
 * through `change` of save.ts with the host's row, as every control does. */
export interface RowControlProps {
  section: SettingsTab;
  row: RowDef;
  /** The host's row of `key`, when it served one. */
  host: SettingRow | undefined;
  env: ControlEnv;
  /** Why nothing can be saved now, or null. */
  blocked: string | null;
}

/** The rail's groups, with the proposal P1 of the approved mock: six sections for people who write code or use a
 * terminal folded under "More settings", which opens by itself when one of them is current. */
export type Group = "Model" | "Safety" | "Tools" | "Memory" | "Team" | "This computer" | "More settings";
export const GROUPS: Group[] = ["Model", "Safety", "Tools", "Memory", "Team", "This computer", "More settings"];

/** A block a section draws besides plain rows (its own file in pages/settings/). */
export type Block = "providers" | "rules" | "servers" | "skills" | "hooks" | "store" | "layers" | "theme" | "chat-model" | "chat-mode" | "memory-review" | "export" | "doctor" | "running";

export interface RowDef {
  /** Unique in the page; the table pattern for a row that has one. Used in the row's DOM id and the palette. */
  id: string;
  label: string;
  /** One line of what it does. */
  meaning: string;
  /** The table pattern (no `*`) whose host row this row draws and writes: `compaction.auto`. */
  key?: string;
  /** Table patterns (`hooks.*`) this row stands for without a control of its own: a list, a block, a later sheet. */
  covers?: string[];
  /** The words of a choice's values, each with an optional one line (drawn as radio rows when any has a line). */
  choices?: Record<string, string | [string, string]>;
  /** The word of an empty value ("Automatic", "the chat's model"). */
  none?: string;
  /** The word of a number's 0 when the host's kind has one ("Keep" for a retention whose 0 is no limit). */
  zero?: string;
  /** Drawn by a section block instead of a control. */
  block?: Block;
  /** Where a fixed value comes from when no key does. */
  pageOrigin?: "chat" | "browser" | "profile" | "command_line";
  /** Folded under the section's "More" (§9.0: at most seven rows in sight). */
  more?: boolean;
  /** The row's own control in place of the generic one of its kind (a sheet, a picker): a later package's component,
   * from its own folder. */
  control?: ComponentType<RowControlProps>;
  /** A block of its own under the row (a table, a list of what was loaded). */
  below?: ComponentType<RowControlProps>;
  /** Drawn full width by its own control, with no label beside it (a list of entries). */
  wide?: boolean;
  /** The host takes it, but the page has no control for it yet: its value, with "Not in this page yet". */
  later?: boolean;
  /** An example shown in an empty text or list field. */
  example?: string;
}

export interface SectionDef {
  id: SettingsTab;
  group: Group | null;
  title: string;
  /** One line of what the section is for. */
  lede: string;
  rows: RowDef[];
}

/** The settings file as a person reads it, for Details only (the host sends the real one in `file.shown`). */
export const USER_CONFIG = "~/.config/hae/hae.jsonc";

export const SECTIONS: SectionDef[] = ROW_FILES;

export const sectionOf = (id: SettingsTab): SectionDef => SECTIONS.find((s) => s.id === id) ?? SECTIONS[0]!;

/** The DOM id of a row (search and the palette land on it). */
export const rowDomId = (section: string, row: string) => `set-${section}-${row.replace(/[^a-z0-9]+/gi, "-")}`;

/** The page's row that draws a table pattern (its words of choices and of an empty value). */
export function defFor(pattern: string): RowDef | undefined {
  for (const s of SECTIONS) for (const r of s.rows) if (r.key === pattern) return r;
  return undefined;
}

/** The label of a host row: the row that names its pattern, or the one that covers it; else the last segment. */
export function labelOf(pattern: string, key: string): string {
  const own = defFor(pattern);
  if (own) return own.label;
  for (const s of SECTIONS) {
    for (const r of s.rows) if (r.covers?.some((c) => covers(c, pattern))) return r.label;
  }
  return visible(key.split(".").pop() ?? key); // a key of a file (T85-012)
}

/** Whether a `covers` pattern (`hooks.*`, `models.*`, `permission`) stands for a table pattern. */
export function covers(cover: string, pattern: string): boolean {
  return cover === pattern || (cover.endsWith(".*") && pattern.startsWith(cover.slice(0, -1)));
}
