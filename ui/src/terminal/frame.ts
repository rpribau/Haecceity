// What the page and a terminal's own document say to each other (TERMINAL-PANE.md §12.2), read field by field on both
// sides. The document draws what programs print, so what it says is checked like any other input. No state here: both
// bundles import this file.

/** The keys the page owns while a terminal has the focus. Never Ctrl+K: it is the shell's. */
export const COMBOS = ["ctrl+`", "cmd+k", "f6", "shift+f6"] as const;
export type Combo = (typeof COMBOS)[number];

export type FromFrame =
  | { type: "ready" | "size"; cols: number; rows: number }
  | { type: "input"; data: string }
  | { type: "drawn"; bytes: number }
  /** `top` and `bottom`: where the selected rows are, in pixels of the frame. */
  | { type: "selection"; text: string; top: number; bottom: number }
  | { type: "link"; url: string }
  | { type: "key"; combo: Combo };

export type ToFrame =
  /** `replay`: what programs asked for in it was answered long ago, so nothing is answered now. */
  | { type: "write"; data: string; replay?: boolean }
  | { type: "reset" }
  | { type: "theme"; colours: Colours; grey: string; font: string; size: number }
  | { type: "name"; name: string }
  /** It ended: no more typing; `grey` when the server stopped. */
  | { type: "over"; grey: boolean }
  | { type: "unselect" }
  | { type: "focus" };

const size = (v: unknown): v is number => Number.isInteger(v) && (v as number) > 0 && (v as number) <= 10_000;
const count = (v: unknown): v is number => Number.isSafeInteger(v) && (v as number) >= 0;

/** A message of a terminal's document, or null: not one. Only the known fields are taken. */
export function readMessage(data: unknown): FromFrame | null {
  if (typeof data !== "object" || data === null) return null;
  const m = data as Record<string, unknown>;
  switch (m.type) {
    case "ready":
    case "size":
      return size(m.cols) && size(m.rows) ? { type: m.type, cols: m.cols, rows: m.rows } : null;
    case "input":
      return typeof m.data === "string" ? { type: "input", data: m.data } : null;
    case "drawn":
      return count(m.bytes) ? { type: "drawn", bytes: m.bytes } : null;
    case "selection":
      return typeof m.text === "string" && Number.isFinite(m.top) && Number.isFinite(m.bottom) ? { type: "selection", text: m.text, top: m.top as number, bottom: m.bottom as number } : null;
    case "link":
      return typeof m.url === "string" ? { type: "link", url: m.url } : null;
    case "key":
      return COMBOS.includes(m.combo as Combo) ? { type: "key", combo: m.combo as Combo } : null;
    default:
      return null;
  }
}

/** Whether `event` comes from `from`, a window of this origin. */
export const heard = (event: Pick<MessageEvent, "source" | "origin">, from: Window | null | undefined): boolean => !!from && event.source === from && event.origin === location.origin;

/** The address a link may open (http and https only), as the browser reads it; null: none. */
export function webAddress(text: string): string | null {
  try {
    const url = new URL(text);
    return url.protocol === "http:" || url.protocol === "https:" ? url.href : null;
  } catch {
    return null;
  }
}

/** How many bytes a base64 text holds. */
export const bytesOf = (base64: string): number => (base64.length / 4) * 3 - (base64.endsWith("==") ? 2 : base64.endsWith("=") ? 1 : 0);

/** `a` over `b`, `part` of it, as `#rrggbb` (both are). */
function mix(a: string, b: string, part: number): string {
  const rgb = (hex: string) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
  const under = rgb(b);
  return `#${rgb(a)
    .map((v, i) => Math.round(v * part + under[i]! * (1 - part)).toString(16).padStart(2, "0"))
    .join("")}`;
}

/** §6.4: the sixteen colours a program names by number, each a token of the page with 4.5:1 or more on `--sunk`. Black
 * and white are what can be read, not what they are called. `token` reads a custom property. */
export function colours(token: (name: string) => string, dark: boolean) {
  const [ink, ground, type] = [token("--ink"), token("--sunk"), token("--syn-type")];
  return {
    background: ground,
    foreground: ink,
    cursor: ink,
    cursorAccent: ground,
    selectionBackground: mix(token("--focus"), ground, 0.28),
    black: dark ? token("--ink-3") : ink,
    red: token("--fail"),
    green: token("--ok"),
    yellow: token("--attn"),
    blue: token("--conv"),
    magenta: token("--model"),
    cyan: type,
    white: token(dark ? "--ink-2" : "--ink-3"),
    brightBlack: token("--syn-comment"),
    brightRed: token("--del-ink"),
    brightGreen: token("--add-ink"),
    brightYellow: token("--syn-number"),
    brightBlue: token("--syn-function"),
    brightMagenta: token("--syn-keyword"),
    brightCyan: mix(type, ink, 0.72),
    brightWhite: ink,
  };
}
export type Colours = ReturnType<typeof colours>;
