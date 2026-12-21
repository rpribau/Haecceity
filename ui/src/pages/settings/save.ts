// Saving a setting to your config (UI-DESIGN-2 §5.3.5, S2: docs/design/notes/UID-S2.md): only the user layer, only
// this allowlist, and only on a person's trusted gesture (`gesture.ts`). Every allowlisted row's control goes through
// `saveSetting`; nothing else in the page writes a setting. The engine checks the key, the value and that a person is
// at the front end; the host checks the connection; the page checks the gesture.
import { trustedOk } from "../../dialogs/gesture";
import { commandFor } from "../../state/app";
import { refusalText } from "../../state/dialogs";
import { controller } from "../../start";
import { USER_CONFIG } from "./sections";

/** S2's allowlist (Design §5.3.5); `web.enabled` and `web.index.record` join it with the web engine. */
export const SAVE_KEYS = [
  "model",
  "fallback_models",
  "ui.favorite_models",
  "default_agent",
  "tui.permission_mode",
  "knowledge.model.mode",
  "knowledge.model.model",
  "knowledge.enabled",
  "compaction.auto",
  "learn.ledger",
  "lsp.enabled",
  "verify.remind",
] as const;
export type SaveKey = (typeof SAVE_KEYS)[number];

export type Json = string | number | boolean | null | Json[] | { [k: string]: Json };

export interface SaveResult {
  /** The server wrote the user config. */
  saved: boolean;
  /** The key and its value before the save (Undo sends it back). */
  key: SaveKey;
  old: Json;
  /** What happened, in words, for the row's status line. */
  text: string;
  /** The JSON to put in the file, shown with Copy. */
  snippet: string;
  file: string;
}

/** JSON with spaces inside braces, as the docs write config snippets. */
function json(v: unknown): string {
  if (v && typeof v === "object" && !Array.isArray(v)) {
    return `{ ${Object.entries(v as Record<string, unknown>).map(([k, x]) => `${JSON.stringify(k)}: ${json(x)}`).join(", ")} }`;
  }
  return JSON.stringify(v ?? null);
}

/** `"a": { "b": 1, "c": 2 }` for several dotted keys and their values, merged. */
export function snippetOf(pairs: [string, unknown][]): string {
  const root: Record<string, unknown> = {};
  for (const [key, value] of pairs) {
    const parts = key.split(".");
    let at = root;
    for (const p of parts.slice(0, -1)) at = (at[p] ??= {}) as Record<string, unknown>;
    at[parts[parts.length - 1]!] = value;
  }
  return Object.entries(root).map(([k, v]) => `${JSON.stringify(k)}: ${json(v)}`).join(", ");
}

/** Save one allowlisted key: `/config set <key> <json>` (S2). Refused, with nothing sent, unless `gesture` is a
 * person's own pointer or key event. */
export async function saveSetting(key: SaveKey, value: Json, gesture: { isTrusted: boolean }, file: string = USER_CONFIG): Promise<SaveResult> {
  const text = snippetOf([[key, value]]);
  const fail = (why: string): SaveResult => ({ saved: false, key, old: null, text: why, snippet: text, file });
  if (!SAVE_KEYS.includes(key) || !trustedOk(gesture)) return fail("Not saved: only a click or a key of yours changes a setting.");
  if (!controller) return fail("Not saved: the page is not connected to hae serve.");
  try {
    const reply = await commandFor(controller, "config", `set ${key} ${JSON.stringify(value)}`);
    if (reply.is_error) return fail(reply.text);
    const data = (reply.data ?? {}) as { old?: Json; path?: string };
    // Undo of a mode the config never set: "manual" is what a new chat started in.
    const old = data.old === undefined ? null : key === "tui.permission_mode" && data.old === null ? "manual" : data.old;
    const path = data.path ?? file;
    return { saved: true, key, old, text: reply.text, snippet: text, file: path };
  } catch (e) {
    return fail(refusalText(e));
  }
}
