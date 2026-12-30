// A pretend host for `settings/*` (SETTINGS-UI.md §6, §8; the shapes of crates/hae-protocol/tests/wire/settings.jsonl):
// it serves rows with their `h`, classes each change with the fixture's rule, draws a confirmation and writes only on a
// confirm with its id and hash from the same connection 300 ms later (once), refuses a stale `h`, a never row and a row
// not in the page yet, records every write in a log with Undo, and tells the other connections `settings/changed`.
// With no fixture the mock wire answers every `settings/*` as ST0's stubs do (`not_yet`).
import type { JsonValue, SettingClass, SettingMap, SettingRow, SettingsConfirmation, SettingsFileState, SettingsLogEntry, SignInStartResult, SignInState, SignInTarget } from "../src/gen";

export interface HostRowFixture extends Partial<SettingRow> {
  key: string;
  /** The host's own label of the row in a confirmation's lines. */
  label?: string;
  kind: SettingRow["kind"];
  value: JsonValue;
  default: JsonValue;
  /** The class of a change from `old` to `new` (the host's `class_of`); default: the row's `class`. */
  classOf?: (old: JsonValue, next: JsonValue) => SettingClass;
  /** The confirmation's title and what it means, for a confirmed change. */
  view?: (old: JsonValue, next: JsonValue) => { title: string; means: string[]; weakening?: boolean; mono?: boolean; lines?: SettingsConfirmation["lines"] };
}

export interface SettingsHostFixture {
  rows: HostRowFixture[];
  file?: SettingsFileState;
  problem?: string;
  /** Log entries already there, newest first (the `since` ones are weakenings not seen yet). */
  recent?: SettingsLogEntry[];
  since?: number[];
  notes?: string[];
  /** A key whose file is changed by hand once, before the page's first write to it (§7.3). */
  staleOnce?: string;
  /** ST6m: maps whose whole entries a change names (`["mcp", name]`): an add is confirmed with `view`'s words and
   * creates `rows(name, value)`; a removal is direct and takes the entry's rows away, unless one of them is `never`
   * (F9: an agent or a command made as a file). */
  entries?: EntryMap | EntryMap[];
  /** ST6a: maps a new entry may be added to with `h` absent (`models`), applying to new chats: the new key's kind. */
  entryKinds?: Record<string, (path: string[]) => SettingRow["kind"]>;
  /** Maps a person adds entries to (`settings/get`'s `maps`); a `settings/set` with `h: "absent"` under one adds an
   * entry, as ST2's host does (ST6r: a web source). */
  maps?: SettingMap[];
  /** ST7b, ST7c: what a person signs in to, and what a `signin/start` answers (`https://<id>/authorize` by default). */
  signIns?: SignInTarget[];
  signInAnswer?: (id: string) => Partial<SignInStartResult>;
}

export interface EntryMap {
  map: string;
  rows: (name: string, value: JsonValue) => HostRowFixture[];
  view: (name: string, value: JsonValue) => { title: string; means: string[]; lines: { label: string; after: string; mono: boolean }[] };
}

type Refusal = [number, string, unknown];
const refused = (reason: string, message: string, key?: string, why?: string): { error: Refusal } => ({ error: [-32023, `settings: ${message}`, { reason, ...(key ? { key } : {}), ...(why ? { why } : {}) }] });
const hashOf = (v: unknown) => {
  let h = 2166136261;
  for (const c of JSON.stringify(v ?? null)) h = Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0;
  return h.toString(16).padStart(8, "0");
};
const same = (a: unknown, b: unknown) => JSON.stringify(a ?? null) === JSON.stringify(b ?? null);

export function createSettingsHost(f: SettingsHostFixture, tell: (except: string, rev: string, entry: number, keys: string[]) => void) {
  const normal = (r: HostRowFixture) => ({
    pattern: r.key,
    path: r.key.split("."),
    class: "direct",
    applies: "next_chat",
    origin: r.mine !== undefined ? "user" : "default",
    project: "no",
    page: true,
    h: "absent",
    ...r,
  });
  const entryMaps = [f.entries ?? []].flat();
  const rows: (HostRowFixture & SettingRow)[] = f.rows.map(normal) as (HostRowFixture & SettingRow)[];
  for (const r of rows) r.h = r.mine === undefined ? "absent" : hashOf(r.mine);
  let state: SettingsFileState = f.file ?? "ok";
  const log: SettingsLogEntry[] = structuredClone(f.recent ?? []);
  const since = new Set(f.since ?? []);
  const served = new Set<string>();
  const pendings = new Map<string, { id: string; hash: string; at: number; apply: () => { entry: number; rows: SettingRow[] }; used: boolean }>();
  let stale = f.staleOnce;
  let n = Math.max(0, ...log.map((e) => e.id));
  /** What the host was asked to write, for the tests. */
  const writes: { key: string; value: JsonValue | undefined; confirmed: boolean }[] = [];
  /** ST7a: the secrets it was given: where, and how long; never the value. */
  const secrets: { key: string; name: string; length: number }[] = [];

  /** ST7b, ST7c: the one sign-in that runs, and what the page asked for. */
  const signIns: SignInTarget[] = structuredClone(f.signIns ?? []);
  let flow: { conn: string; flow: string; what: string; id: string; state: SignInState; message?: string } | null = null;
  const asked: string[] = [];
  function signIn(method: string, p: Record<string, unknown>, conn: string): { result: unknown } | { error: Refusal } {
    const t = signIns.find((x) => x.what === p.what && x.id === p.id);
    const mine = flow && flow.conn === conn && flow.flow === p.flow ? flow : null;
    asked.push([method, p.what, p.id].filter(Boolean).join(" "));
    switch (method) {
      case "signin/start": {
        if (!t || t.why) return refused("never", t?.why ?? "There is no server with this name any more.");
        if (flow?.state === "waiting") return refused("too_many", "another sign-in is running; finish it or cancel it first");
        flow = { conn, flow: `f${asked.length}`, what: t.what, id: t.id, state: "waiting" };
        const address = `https://${t.id}/authorize`;
        const answer = { open: `${address}?state=abc`, address, expires_ms: Date.now() + 300_000, ...f.signInAnswer?.(t.id) };
        if (!answer.open) Object.assign(flow, { state: "failed", message: "It did not say where to sign in, or its answer cannot be used. Nothing was saved." });
        return { result: { flow: flow.flow, ...answer } };
      }
      case "signin/status":
        return { result: mine ? { state: mine.state, ...(mine.message ? { message: mine.message } : {}) } : { state: "failed", message: "This sign-in is no longer running. Start it again." } };
      case "signin/cancel":
        if (mine?.state === "waiting") mine.state = "cancelled";
        return { result: {} };
      default:
        if (t) t.held = "none";
        return { result: {} };
    }
  }

  const rev = () => hashOf(rows.map((r) => r.mine));
  const shown = (r: SettingRow): SettingRow => {
    const { classOf: _c, view: _v, label: _l, ...rest } = r as HostRowFixture & SettingRow;
    return structuredClone(rest) as SettingRow;
  };
  const find = (path: unknown) => rows.find((r) => Array.isArray(path) && same(r.path, path));
  /** A new entry of a map the host serves: its row, from the map's field. */
  const entry = (c: { path: string[]; h: string }) => {
    const m = c.h === "absent" ? f.maps?.find((x) => x.path.length + 2 === c.path.length && same(x.path, c.path.slice(0, x.path.length))) : undefined;
    const field = m?.fields.find((x) => x.name === c.path[c.path.length - 1]);
    if (!m || !field) return undefined;
    const r = { key: c.path.join("."), path: c.path, pattern: `${m.key}.*.${field.name}`, kind: field.kind, class: field.class, applies: "next_start", value: null, default: null, h: "absent", origin: "default", project: "no", page: true } as HostRowFixture & SettingRow;
    rows.push(r);
    return r;
  };
  const write = (r: HostRowFixture & SettingRow, v: JsonValue | undefined) => {
    if (v === undefined) {
      delete r.mine;
      r.value = r.default;
      r.origin = "default";
    } else {
      r.mine = v;
      r.value = v;
      r.origin = "user";
    }
    r.h = r.mine === undefined ? "absent" : hashOf(r.mine);
  };
  const record = (changes: { r: SettingRow; old: JsonValue; v: JsonValue | undefined }[], cls: SettingClass, weakening: boolean, undoes?: number) => {
    const entry: SettingsLogEntry = {
      id: ++n,
      at_ms: Date.now(),
      surface: "web",
      class: cls,
      weakening,
      changes: changes.map((c) => ({ key: c.r.key, path: c.r.path, old: c.old, new: c.v ?? null })),
      can_undo: true,
      ...(undoes !== undefined ? { undoes } : {}),
    };
    for (const e of log) if (e.changes.some((c) => changes.some((x) => x.r.key === c.key))) e.can_undo = false;
    if (undoes === undefined) log.unshift(entry);
    else log.unshift({ ...entry, can_undo: false });
    return entry;
  };

  /** One change set (set, or the values an undo puts back). */
  function propose(conn: string, list: { r: HostRowFixture & SettingRow; v: JsonValue | undefined }[], undoes?: number): { result: unknown } | { error: Refusal } {
    const classes = list.map((c) => (c.r.classOf ? c.r.classOf(c.r.mine ?? c.r.default, c.v ?? c.r.default) : same(c.r.mine ?? c.r.default, c.v ?? c.r.default) ? "direct" : c.r.class));
    const never = list.findIndex((_, i) => classes[i] === "never");
    if (never >= 0) return refused("never", list[never]!.r.why ?? "Not from this page.", list[never]!.r.key);
    const apply = () => {
      const changes = list.map((c) => ({ r: c.r, old: (c.r.mine ?? null) as JsonValue, v: c.v }));
      for (const c of list) {
        write(c.r, c.v);
        writes.push({ key: c.r.key, value: c.v, confirmed: classes.includes("confirmed") });
      }
      const weakening = list.some((c, i) => classes[i] === "confirmed" && !!c.r.view?.(null, c.v ?? null).weakening);
      const e = record(changes, classes.includes("confirmed") ? "confirmed" : "direct", weakening, undoes);
      tell(conn, rev(), e.id, list.map((c) => c.r.key));
      return { entry: e.id, rows: list.map((c) => shown(c.r)) };
    };
    if (!classes.includes("confirmed")) {
      const s = apply();
      return { result: { saved: { entry: s.entry, rev: rev(), rows: s.rows } } };
    }
    const c = list[classes.indexOf("confirmed")]!;
    const said = c.r.view?.(c.r.value, c.v ?? c.r.default) ?? { title: `Change this setting?`, means: [c.r.why ?? "This changes what every later chat does."] };
    const id = Math.random().toString(16).slice(2).padEnd(32, "0").slice(0, 32);
    const view: SettingsConfirmation = {
      id,
      hash: hashOf([id, list.map((x) => [x.r.key, x.v])]),
      title: said.title,
      lines: said.lines ?? list.map((x) => ({ label: x.r.label ?? x.r.key, before: wordsOf(x.r.value), after: wordsOf(x.v ?? x.r.default), mono: !!said.mono })),
      means: said.means,
      weakening: !!said.weakening,
      expires_ms: Date.now() + 120_000,
    };
    pendings.set(conn, { id, hash: view.hash, at: Date.now(), apply, used: false });
    return { result: { confirm: view } };
  }

  /** ST6m: one whole entry of an entry map, added (confirmed) or removed (direct). */
  function wholeEntry(conn: string, e: EntryMap, name: string, value: JsonValue | undefined): { result: unknown } | { error: Refusal } {
    const key = `${e.map}.${name}`;
    const mine = rows.filter((r) => r.path[0] === e.map && r.path[1] === name);
    const apply = () => {
      if (value === undefined) for (const r of mine) rows.splice(rows.indexOf(r), 1);
      else rows.push(...(e.rows(name, value).map(normal) as (HostRowFixture & SettingRow)[]));
      writes.push({ key, value, confirmed: value !== undefined });
      const entryLog: SettingsLogEntry = { id: ++n, at_ms: Date.now(), surface: "web", class: value === undefined ? "direct" : "confirmed", weakening: false, changes: [{ key, path: [e.map, name], old: null, new: value ?? null }], can_undo: false };
      log.unshift(entryLog);
      tell(conn, rev(), entryLog.id, [key]);
      return { entry: entryLog.id, rows: [] };
    };
    if (value === undefined) {
      if (!mine.length) return refused("bad_value", "no such entry", key, "a server that exists");
      const kept = mine.find((r) => r.class === "never");
      if (kept) return refused("never", kept.why ?? "Not from this page.", kept.key);
      const s = apply();
      return { result: { saved: { entry: s.entry, rev: rev(), rows: s.rows } } };
    }
    if (mine.length) return refused("bad_value", "taken", key, "a name no other server uses");
    const said = e.view(name, value);
    const id = Math.random().toString(16).slice(2).padEnd(32, "0").slice(0, 32);
    const view: SettingsConfirmation = { id, hash: hashOf([id, key, value]), title: said.title, lines: said.lines.map((l) => ({ ...l, before: null })), means: said.means, weakening: false, expires_ms: Date.now() + 120_000 };
    pendings.set(conn, { id, hash: view.hash, at: Date.now(), apply, used: false });
    return { result: { confirm: view } };
  }

  /** ST7a: one header or variable of a server: set at once when the server has the name, confirmed when it does not. */
  function secret(conn: string, p: Record<string, unknown>, remove: boolean): { result: unknown } | { error: Refusal } {
    const r = find(p.path);
    const name = String(p.name);
    if (!r || r.kind.kind !== "secret_map" || (r.origin !== "mcp_list" && r.origin !== "user" && r.origin !== "default")) return refused("never", "This server is not one of your own list, so nothing you type here is given to it.");
    if (!remove && /[^\w-]/.test(name)) return refused("bad_value", "bad name", r.key, "the name of a header that can carry a secret");
    const names = (Array.isArray(r.value) ? r.value : []) as string[];
    const apply = () => {
      r.value = remove ? names.filter((x) => x !== name) : [...new Set([...names, name])];
      r.unset = (r.unset ?? []).filter((x) => x !== name);
      if (!remove) secrets.push({ key: r.key, name, length: String(p.secret).length });
      const e: SettingsLogEntry = { id: ++n, at_ms: Date.now(), surface: "web", class: names.includes(name) ? "direct" : "confirmed", weakening: false, changes: [{ key: `${r.key}.${name}`, path: [...r.path, name], old: null, new: { set: true }, hidden: true }], can_undo: false };
      log.unshift(e);
      tell(conn, rev(), e.id, [r.key]);
      return { entry: e.id, rows: [shown(r)] };
    };
    if (remove || names.includes(name)) return { result: { saved: true, entry: apply().entry } };
    const word = r.path[2] === "headers" ? "header" : "variable";
    const id = Math.random().toString(16).slice(2).padEnd(32, "0").slice(0, 32);
    const view: SettingsConfirmation = { id, hash: hashOf([id, name]), title: `Give ${r.path[1]} a new ${word}?`, lines: [{ label: `The ${word}`, before: null, after: name, mono: true }], means: ["Its value is what you typed. It is kept as a secret and never shown again."], weakening: false, expires_ms: Date.now() + 120_000 };
    pendings.set(conn, { id, hash: view.hash, at: Date.now(), apply, used: false });
    return { result: { saved: false, confirm: view } };
  }

  function handle(method: string, p: Record<string, unknown>, conn: string): { result: unknown } | { error: Refusal } {
    switch (method) {
      case "settings/get": {
        served.add(conn);
        return {
          result: {
            file: { state, shown: "~/.config/hae/hae.jsonc", rev: rev(), ...(f.problem && state !== "ok" ? { problem: f.problem } : {}) },
            rows: rows.map(shown),
            maps: [...(f.maps ?? []), ...entryMaps.map((e) => ({ key: e.map, path: [e.map], ids: [...new Set(rows.filter((r) => r.path[0] === e.map).map((r) => r.path[1]!))], fields: [], id: "name" as const, add: "confirmed" as const, page: true }))],
            recent: log.slice(0, 20),
            since: log.filter((e) => since.has(e.id)),
            notes: f.notes ?? [],
            sign_ins: signIns,
          },
        };
      }
      case "settings/set": {
        if (!served.has(conn)) return refused("get_required", "read the settings first");
        if (state === "invalid") return refused("file_invalid", "your settings file cannot be read");
        if (state === "loose" || state === "link" || state === "no_home" || state === "not_a_file") return refused("file_refused", "your settings file is not written now");
        const changes = Array.isArray(p.changes) ? (p.changes as { path: string[]; value?: JsonValue; h: string }[]) : [];
        const whole = changes.length === 1 && changes[0]!.path.length === 2 ? changes[0]! : null;
        const map = whole && entryMaps.find((e) => e.map === whole.path[0]);
        if (whole && map) return wholeEntry(conn, map, whole.path[1]!, whole.value);
        const list = [];
        for (const c of changes) {
          const map = !find(c.path) && c.h === "absent" && Array.isArray(c.path) ? Object.entries(f.entryKinds ?? {}).find(([m]) => c.path.join(".").startsWith(`${m}.`)) : undefined;
          if (map) {
            const key = c.path.map((x) => (/[." ]/.test(x) ? JSON.stringify(x) : x)).join(".");
            rows.push({ key, path: c.path, pattern: `${map[0]}.*.${c.path.slice(2).join(".")}`, kind: map[1](c.path), class: "direct", applies: "next_chat", value: null, default: null, h: "absent", origin: "default", project: "yes", page: true } as HostRowFixture & SettingRow);
          }
          const r = find(c.path) ?? entry(c);
          if (!r) return refused("unknown_key", "no such setting");
          if (!r.page) return refused("never", "Not in this page yet.", r.key);
          if (stale === r.key) {
            stale = undefined;
            write(r, (r.kind.kind === "bool" ? !r.value : r.value) as JsonValue);
            return refused("stale", "this was changed outside this page a moment ago", r.key);
          }
          if (c.h !== r.h) return refused("stale", "this was changed outside this page a moment ago", r.key);
          if (r.kind.kind === "int" && c.value !== undefined && (typeof c.value !== "number" || c.value < r.kind.min || c.value > r.kind.max)) return refused("bad_value", "bad value", r.key, `a whole number from ${r.kind.min} to ${r.kind.max}`);
          list.push({ r, v: c.value === null && r.kind.kind !== "model" ? undefined : c.value });
        }
        return propose(conn, list);
      }
      case "secrets/set":
      case "secrets/remove":
        return secret(conn, p, method === "secrets/remove");
      case "settings/confirm": {
        const pend = pendings.get(conn);
        if (!pend || pend.id !== p.id || pend.hash !== p.hash || pend.used) return refused("expired", "this confirmation was used already, or is not this window's");
        if (Date.now() - pend.at < 300) return refused("too_soon", "too soon");
        pend.used = true;
        pendings.delete(conn);
        const s = pend.apply();
        return { result: { saved: { entry: s.entry, rev: rev(), rows: s.rows } } };
      }
      case "settings/undo": {
        const e = log.find((x) => x.id === p.entry);
        if (!e || !e.can_undo) return refused("nothing_to_undo", "this changed again since");
        const list = e.changes.map((c) => ({ r: find(c.path)!, v: (c.old ?? undefined) as JsonValue | undefined }));
        if (list.some((x) => !x.r || !same(x.r.mine ?? null, e.changes.find((c) => c.key === x.r.key)!.new))) return refused("nothing_to_undo", "this changed again since");
        return propose(conn, list, e.id);
      }
      case "settings/seen":
        for (const id of (p.entries as number[]) ?? []) since.delete(id);
        return { result: {} };
      case "settings/file":
        if (p.fix === "private" && state === "loose") state = "ok";
        return { result: { saved: { entry: ++n, rev: rev(), rows: [] } } };
      default:
        return refused("not_yet", "not in this version");
    }
  }

  return {
    handle: (method: string, p: Record<string, unknown>, conn: string) => (method.startsWith("signin/") ? signIn(method, p, conn) : handle(method, p, conn)),
    /** The verbs of a sign-in the page sent, and how the running one ends at the other side. */
    signInsAsked: asked,
    endSignIn(state: "done" | "failed", message?: string) {
      if (!flow) return;
      Object.assign(flow, { state, message });
      const t = signIns.find((x) => x.what === flow!.what && x.id === flow!.id);
      if (state === "done" && t) t.held = "signed_in";
    },
    writes,
    secrets,
    /** A server the registry's add wrote: its rows, its headers with no value yet. */
    addServer(list: HostRowFixture[]) {
      rows.push(...(list.map(normal) as (HostRowFixture & SettingRow)[]));
    },
    dropServer(name: string) {
      const left = rows.filter((r) => r.key !== `mcp.${name}` && !r.key.startsWith(`mcp.${name}.`));
      rows.splice(0, rows.length, ...left);
    },
    rows,
    log,
    /** The person edits the file by hand: the row's value changes under the page. */
    handEdit(key: string, v: JsonValue) {
      const r = rows.find((x) => x.key === key)!;
      write(r, v);
    },
    setFile(s: SettingsFileState) {
      state = s;
    },
  };
}

/** The host's view words for a value (it draws the confirmation's lines itself). */
function wordsOf(v: JsonValue | undefined): string {
  if (v === null || v === undefined) return "None";
  if (typeof v === "boolean") return v ? "On" : "Off";
  if (Array.isArray(v)) return v.join(" ");
  if (typeof v === "string") return { manual: "Manual", auto: "Auto", "accept-edits": "Accept edits", plan: "Plan" }[v] ?? v;
  return String(v);
}

export type SettingsHost = ReturnType<typeof createSettingsHost>;
