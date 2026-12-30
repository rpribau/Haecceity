// Changing a setting (SETTINGS-UI.md §6, §8.3, §8.4, §10.5). Every control of the page writes through `change`, a
// confirmed change waits in `pending` for the host's own view (Confirm.tsx), `undo` and `seen` act on the log. The host
// decides the class, the direction and the words of a confirmation (R2); the page checks only the person's gesture
// (P4) and says what happened in words. Nothing here builds a value from a chat, a model or a project (P1 to P3).
//
// `saveSetting` is the older entry the model picker's star and the set-up call with one key: on a host with
// `settings/*` it is a `settings/set` like any other; on an older host it is S2's `/config set` (UID-S2.md).
import type { JsonValue, SettingRow, SettingsConfirmation, SettingsRefusal, SettingsSetResult } from "../../gen";
import { trustedOk } from "../../dialogs/gesture";
import { app, commandFor, toast } from "../../state/app";
import { refusalText, type SettingsTab } from "../../state/dialogs";
import { createStore } from "../../state/store";
import { controller } from "../../start";
import { visible } from "../../text/visible";
import { ErrorCode, RpcError, secretRemove, secretSet, settingsConfirm, settingsFile, settingsGet, settingsSeen, settingsSet, settingsUndo } from "../../wire/client";
import { dropSince, mergeRows, readAgain, reloadHost, settingsData } from "./data";
import { USER_CONFIG } from "./sections";

export type Json = JsonValue;

/** What a row says after a change, until the next one (kept by key so it survives the sheet and a redraw). */
export interface Note {
  kind: "saved" | "refused";
  text: string;
  /** The log entry Undo takes. */
  entry?: number;
  /** "This chat keeps …": a New chat button. */
  newChat?: boolean;
}
export const notes = createStore<Record<string, Note>>({});

/** A confirmation the host drew and the page shows (D4). */
export interface Pending {
  view: SettingsConfirmation;
  /** The rows it changes (for the words after the save) and what was asked, to ask again. */
  rows: SettingRow[];
  changes: Change[];
  /** The section it was asked from: the sheet's back and where the row's note lands. */
  from: SettingsTab;
  /** An undo of this entry asked for it. */
  undo?: number;
  /** ST7a: a secret's new name; the host holds the value, so it cannot be asked again from here. */
  secret?: true;
  /** A refusal of the confirm itself (`expired`, `changed`, `too_soon`). */
  refused?: SettingsRefusal;
  /** Its confirm is on the way: a second one is not sent (T85-004). */
  sending?: boolean;
  /** When the page received it (`performance.now()`): 120 s later it is expired here too. */
  at: number;
}
export const pending = createStore<{ current: Pending | null }>({ current: null });
const setPending = (current: Pending | null) => pending.setState({ current });

export interface Change {
  row: SettingRow;
  /** Absent: back to the default (the key is removed, D6). */
  value?: Json;
}

/** How a person names a setting in a sentence: the row's label, found by the page (see `rows.ts`). */
export type Labeller = (row: SettingRow) => string;

/** §8.4: the page's words for each refusal. `never` and `bad_value` carry the host's fixed sentences. */
export function refusalWords(reason: SettingsRefusal | null, label: string, data: { why?: string; message?: string }): string {
  switch (reason) {
    case "not_paired":
      return "This window cannot change settings: only a browser window you paired can. Open a new link.";
    case "get_required":
    case "stale":
      return "This was changed outside this page a moment ago. It now shows the new value. Choose again if you still want to change it.";
    case "unknown_key":
      return "This version of Haecceity has no such setting.";
    case "never":
      return data.message ? visible(data.message.replace(/^settings: /, "")) : "Not from this page.";
    case "bad_value":
      return `${label} takes ${visible(data.why ?? "another value")}. Nothing was saved.`;
    case "file_invalid":
      return "Nothing can be saved until your settings can be read again.";
    case "file_refused":
      return "Haecceity cannot save to your settings file now: see Settings file.";
    case "too_soon":
      return "Read it first: available in a moment.";
    case "expired":
      return "This confirmation is older than two minutes. Nothing was changed. Ask again.";
    case "changed":
      return "Your settings changed while this was open. Nothing was changed. Ask again.";
    case "too_many":
      return "Too many changes at once. Wait a moment.";
    case "nothing_to_undo":
      return "This changed again since. Nothing was undone.";
    case "not_yet":
      return "This version of Haecceity cannot change settings from this page yet.";
    default:
      return data.message ? visible(data.message) : "Nothing was saved.";
  }
}

function refusalOf(e: unknown): { reason: SettingsRefusal | null; why?: string; message?: string } {
  if (e instanceof RpcError && e.code === ErrorCode.SettingsRefused) {
    const d = (e.data ?? {}) as { reason?: SettingsRefusal; why?: string };
    return { reason: d.reason ?? null, why: d.why, message: e.message };
  }
  return { reason: null, message: refusalText(e) };
}

/** A value in words, for the apply line; the page's own renderer (`words.ts`) is passed in to keep this file free of
 * the controls. */
export type Worder = (row: SettingRow, value: Json | undefined) => string;

/** §10.5 and §10.3: what a save says, in words. */
export function applyWords(before: SettingRow, after: SettingRow | undefined, worder: Worder, opts: { confirmed?: boolean; reset?: boolean }): { text: string; newChat: boolean } {
  const row = after ?? before;
  const also = opts.confirmed ? " It is also written in the window where Haecceity runs." : "";
  const back = opts.reset ? `Back to the default (${worder(row, row.default)}). ` : "";
  if (row.origin !== "user" && row.origin !== "mcp_list" && row.origin !== "default" && row.mine !== undefined) {
    const who = row.origin === "project" ? "this project sets it" : "Haecceity was started with it";
    return { text: `${back}Saved. In this project ${worder(row, row.value)} is still used: ${who}.${also}`, newChat: false };
  }
  if (row.applies === "now") return { text: `${back}Saved.${also}`, newChat: false };
  if (row.applies === "next_start") return { text: `${back}Saved. It applies the next time Haecceity starts.${also}`, newChat: false };
  const keeps = row.this_chat !== undefined && JSON.stringify(row.this_chat) !== JSON.stringify(row.value);
  return { text: `${back}Saved. New chats use it.${keeps ? ` This chat keeps ${worder(row, row.this_chat ?? undefined)}.` : ""}${also}`, newChat: keeps };
}

/** The rows with a write on its way, by what it writes; and the latest change waiting for each. */
const sending = new Map<string, { what: string; done: Promise<void> }>();
const waiting = new Map<string, string>();

/** A row takes one write at a time. The same one again is dropped (T85-004, a double click); another is sent when the
 * first is answered, the latest winning (T89-013). Null: nothing to send. Else: call it when answered. */
async function turn(key: string, what: string): Promise<(() => void) | null> {
  for (let busy = sending.get(key); busy; busy = sending.get(key)) {
    if (busy.what === what) return void waiting.delete(key), null;
    waiting.set(key, what);
    await busy.done;
    if (waiting.get(key) !== what) return null;
  }
  waiting.delete(key);
  let done!: () => void;
  sending.set(key, { what, done: new Promise<void>((r) => (done = r)) });
  return () => (sending.delete(key), done());
}

// One write at a time, each after the read its predecessor asked for: the host refuses a change to what was saved since
// the page last read it, also when the page saved it itself (T135-002).
let writes: Promise<unknown> = Promise.resolve();
function inOrder<T>(write: () => Promise<T>): Promise<T> {
  const mine = writes.then(readAgain).then(write);
  writes = mine.catch(() => {});
  return mine;
}

/** One change set: refused with nothing sent unless `gesture` is a person's own pointer or key (P4). A confirmed one
 * opens the sheet and resolves "confirm"; the row's note says the rest. */
export async function change(changes: Change[], gesture: { isTrusted: boolean }, ctx: { from: SettingsTab; label: Labeller; words: Worder; reset?: boolean }): Promise<"saved" | "confirm" | "refused"> {
  const key = changes[0]!.row.key;
  const refuse = (text: string) => (notes.setState((n) => ({ ...n, [key]: { kind: "refused", text } })), "refused" as const);
  if (!trustedOk(gesture)) return refuse("Not saved: only a click or a key of yours changes a setting.");
  const c = controller?.client;
  if (!c) return refuse("Not saved: this page is not connected to Haecceity.");
  const release = await turn(key, JSON.stringify(changes.map((x) => [x.row.key, x.value])));
  if (!release) return "refused"; // the answer of the write that replaced it says what happened
  try {
    return await inOrder(async () => {
      // After a wait: against the rows as they are now, and a sheet for the older choice is closed.
      const rows = settingsData.getState().host?.rows ?? [];
      changes = changes.map((x) => ({ ...x, row: rows.find((r) => r.key === x.row.key) ?? x.row }));
      if (pending.getState().current?.rows.some((r) => r.key === key)) setPending(null);
      const res = await settingsSet(c, { changes: changes.map((x) => ({ path: x.row.path, h: x.row.h, ...(x.value === undefined ? {} : { value: x.value }) })) });
      return settled(res, changes.map((x) => x.row), { ...ctx, changes });
    });
  } catch (e) {
    const r = refusalOf(e);
    if (r.reason === "stale" || r.reason === "get_required" || r.reason === "changed") void (controller && reloadHost(controller));
    return refuse(refusalWords(r.reason, ctx.label(changes[0]!.row), r));
  } finally {
    release();
  }
}

function settled(res: SettingsSetResult, rows: SettingRow[], ctx: { from: SettingsTab; label: Labeller; words: Worder; reset?: boolean; changes: Change[]; undo?: number; confirmed?: boolean }): "saved" | "confirm" | "refused" {
  if (res.confirm) {
    setPending({ view: res.confirm, rows, changes: ctx.changes, from: ctx.from, undo: ctx.undo, at: performance.now() });
    return "confirm";
  }
  if (!res.saved) return "refused";
  const saved = res.saved;
  mergeRows(saved.rows, saved.rev);
  controller?.refreshCatalogs(); // the saving window hears no `settings/changed`
  if (!rows.length) return void (controller && reloadHost(controller)), "saved"; // "Make it private to me" changes no row (T86-001)
  const first = rows[0]!;
  const served = saved.rows.find((r) => r.key === first.key);
  const now = served && { ...served, this_chat: served.this_chat !== undefined && served.this_chat !== null ? served.this_chat : first.this_chat }; // the open chat keeps what it started with
  const words = ctx.undo !== undefined ? { text: `Undone. ${ctx.label(first)} is ${ctx.words(first, (now ?? first).value)} again.`, newChat: false } : applyWords(first, now, ctx.words, ctx);
  notes.setState((n) => ({ ...n, [first.key]: { kind: "saved", text: words.text, entry: ctx.undo !== undefined ? undefined : saved.entry, newChat: words.newChat } }));
  void (controller && reloadHost(controller)); // Recent changes and every other row as the file is now
  return "saved";
}

/** The person confirmed the sheet (Confirm.tsx checked the gate and the gesture). */
export async function confirmPending(ctx: { label: Labeller; words: Worder }): Promise<void> {
  const p = pending.getState().current;
  const c = controller?.client;
  if (!p || !c || p.sending) return;
  setPending({ ...p, sending: true });
  // An answer closes, or redraws, only the sheet it was for (T85-004).
  const open = () => pending.getState().current?.view.id === p.view.id;
  try {
    const res = await settingsConfirm(c, { id: p.view.id, hash: p.view.hash });
    if (open()) setPending(null);
    if (p.secret) return secretSaved(p.rows[0]!, KEPT);
    settled(res, p.rows, { from: p.from, changes: p.changes, undo: p.undo, confirmed: true, ...ctx });
  } catch (e) {
    const r = refusalOf(e);
    if (r.reason === "expired" || r.reason === "changed" || r.reason === "too_soon") {
      if (open()) setPending({ ...p, refused: r.reason });
    } else {
      if (open()) setPending(null);
      const row = p.rows[0];
      if (!row) toast(refusalWords(r.reason, "This", r), "error"); // "Make it private to me" has no row to note on
      else notes.setState((n) => ({ ...n, [row.key]: { kind: "refused", text: refusalWords(r.reason, ctx.label(row), r) } }));
    }
  }
}

/** "Ask again" after an expired or changed confirmation: the same values against the file as it is now. */
export async function askAgain(gesture: { isTrusted: boolean }, ctx: { label: Labeller; words: Worder }): Promise<void> {
  const p = pending.getState().current;
  if (!p || !controller) return;
  setPending(null);
  if (p.secret) return notes.setState((n) => ({ ...n, [p.rows[0]!.key]: { kind: "refused", text: "Nothing was saved. Type the value again." } }));
  if (!p.changes.length && p.undo === undefined) return void makePrivate(gesture); // it changes no row (T86-003)
  if (p.undo !== undefined) return void undo(p.undo, gesture, { ...ctx, from: p.from });
  await reloadHost(controller);
  const rows = settingsData.getState().host?.rows ?? [];
  const fresh = p.changes.map((x) => ({ ...x, row: rows.find((r) => r.key === x.row.key) ?? x.row }));
  await change(fresh, gesture, { ...ctx, from: p.from });
}

// ── A server's secrets (ST7a) ──

const KEPT = "Kept as a secret. It is never shown again. New chats use it. A secret is not kept in Recent changes, so this cannot be undone.";

function secretSaved(row: SettingRow, text: string): void {
  notes.setState((n) => ({ ...n, [row.key]: { kind: "saved", text } }));
  void (controller && reloadHost(controller));
}

/** One header or variable of a server (`row`: its map): `value` is sent once and kept nowhere here; absent, the name is
 * removed. A name the server does not have is confirmed first (`[A16]`). */
export async function changeSecret(row: SettingRow, name: string, value: string | undefined, gesture: { isTrusted: boolean }, from: SettingsTab): Promise<void> {
  const refuse = (text: string) => notes.setState((n) => ({ ...n, [row.key]: { kind: "refused", text } }));
  if (!trustedOk(gesture)) return refuse("Not saved: only a click or a key of yours changes a setting.");
  const c = controller?.client;
  if (!c) return refuse("Not saved: this page is not connected to Haecceity.");
  const release = await turn(row.key, JSON.stringify([name, value]));
  if (!release) return;
  try {
    await inOrder(async () => {
      const at = { path: row.path, name };
      const res = value === undefined ? await secretRemove(c, at) : await secretSet(c, { ...at, secret: value });
      if (res.confirm) setPending({ view: res.confirm, rows: [row], changes: [], from, secret: true, at: performance.now() });
      else secretSaved(row, value === undefined ? `${visible(name)} is removed, with its value. New chats go without it.` : KEPT);
    });
  } catch (e) {
    const r = refusalOf(e);
    if (r.reason === "stale" || r.reason === "changed") void (controller && reloadHost(controller));
    // The host's own sentence: it is about the secret folder or the server list, not the settings file.
    refuse(r.reason === "file_refused" ? `Nothing was saved: ${visible((r.message ?? "").replace(/^settings: /, ""))}.` : refusalWords(r.reason, "This server", r));
  } finally {
    release();
  }
}

export function cancelPending(): void {
  setPending(null);
}

/** Undo one log entry (§6.5): checked by the host as a new write, so it may answer a confirmation (`[A12]`). The
 * rows it touched get their note; what is returned is the words for the place that asked (null: nothing to say). */
export async function undo(entry: number, gesture: { isTrusted: boolean }, ctx: { from: SettingsTab; label: Labeller; words: Worder }): Promise<string | null> {
  if (!trustedOk(gesture)) return "Not undone: only a click or a key of yours changes a setting.";
  const c = controller?.client;
  if (!c) return "Not undone: this page is not connected to Haecceity.";
  const log = settingsData.getState().host;
  const logged = [...(log?.recent ?? []), ...(log?.since ?? [])].find((e) => e.id === entry);
  const rows = (logged?.changes ?? []).flatMap((ch) => log?.rows.find((r) => r.key === ch.key) ?? []);
  try {
    const res = await settingsUndo(c, { entry });
    if (res.confirm) setPending({ view: res.confirm, rows, changes: rows.map((row) => ({ row })), from: ctx.from, undo: entry, at: performance.now() });
    else if (rows.length) settled(res, rows, { ...ctx, changes: rows.map((row) => ({ row })), undo: entry });
    else void (controller && reloadHost(controller));
    return res.confirm ? null : "Undone.";
  } catch (e) {
    const r = refusalOf(e);
    return refusalWords(r.reason, rows[0] ? ctx.label(rows[0]) : "This setting", r);
  }
}

/** "Keep it" for weakenings (`settings/seen`, `[A8]`): this page stops saying them; the terminal still does. */
export async function keepIt(entries: number[], gesture: { isTrusted: boolean }): Promise<string | null> {
  if (!trustedOk(gesture) || !controller?.client) return null;
  try {
    await settingsSeen(controller.client, { entries });
    dropSince(entries);
    return "Kept. This page will not say it again; the window where Haecceity runs says it once more when it next starts.";
  } catch (e) {
    return refusalWords(refusalOf(e).reason, "This", refusalOf(e));
  }
}

/** "Make it private to me" (the mock's P7): the host sets the file to 0600, or draws a confirmation first. */
export async function makePrivate(gesture: { isTrusted: boolean }): Promise<string | null> {
  if (!trustedOk(gesture) || !controller?.client) return null;
  try {
    const res = await settingsFile(controller.client, { fix: "private" });
    if (res.confirm) {
      setPending({ view: res.confirm, rows: [], changes: [], from: "layers", at: performance.now() });
      return null;
    }
    await reloadHost(controller);
    return "Saved. Your settings are private to you now.";
  } catch (e) {
    return refusalWords(refusalOf(e).reason, "This", refusalOf(e));
  }
}

// ── The older entry: one key, from the model picker's star and the set-up ──

/** S2's allowlist: what `/config set` takes on a host without `settings/*`. */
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

export interface SaveResult {
  saved: boolean;
  key: SaveKey;
  /** The value before the save. */
  old: Json;
  /** What happened, in words. */
  text: string;
  file: string;
}

/** Save one key on a person's gesture. Refused, with nothing sent, unless `gesture` is a person's own pointer or key. */
export async function saveSetting(key: SaveKey, value: Json, gesture: { isTrusted: boolean }, file: string = USER_CONFIG): Promise<SaveResult> {
  const fail = (why: string): SaveResult => ({ saved: false, key, old: null, text: why, file });
  if (!SAVE_KEYS.includes(key) || !trustedOk(gesture)) return fail("Not saved: only a click or a key of yours changes a setting.");
  const c = controller?.client;
  if (!controller || !c) return fail("Not saved: the page is not connected to Haecceity.");
  try {
    if (app.getState().hostSettings) {
      // P6: the host needs the row it served this connection; read it, then write against its `h`.
      const row = (await settingsGet(c, {})).rows.find((r) => r.key === key);
      if (!row) return fail("This version of Haecceity has no such setting.");
      const res = await settingsSet(c, { changes: [{ path: row.path, value, h: row.h }] });
      if (!res.saved) return fail("Haecceity asks before it saves this: change it in Settings.");
      mergeRows(res.saved.rows, res.saved.rev);
      controller.refreshCatalogs();
      return { saved: true, key, old: row.mine ?? null, text: "Saved. New chats use it.", file: row.origin_shown ?? file };
    }
    const reply = await commandFor(controller, "config", `set ${key} ${JSON.stringify(value)}`);
    if (reply.is_error) return fail(reply.text);
    const data = (reply.data ?? {}) as { old?: Json; path?: string };
    // Undo of a mode the config never set: "manual" is what a new chat started in.
    const old = data.old === undefined ? null : key === "tui.permission_mode" && data.old === null ? "manual" : data.old;
    return { saved: true, key, old, text: reply.text, file: data.path ?? file };
  } catch (e) {
    const r = refusalOf(e);
    return fail(r.reason ? refusalWords(r.reason, "This setting", r) : refusalText(e));
  }
}
