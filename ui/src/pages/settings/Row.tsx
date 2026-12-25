// One row for every setting (SETTINGS-UI.md §9.0, §10): the label and one line of what it does; the control on the
// right, by the kind the host serves; under it one quiet line: where the value comes from (only when it is not the
// default, P2), when a change applies (only when it is not "new chats", P2: the section says that once), Reset when
// your file sets it, and Details, which holds the setting's name in the file (Q7). A row whose `page` flag is off says
// "Not in this page yet" and shows its value only. Every value is config or project text: shown through `visible`.
import { useState, type ReactNode } from "react";
import type { JsonValue, SettingRow } from "../../gen";
import { trustedOk } from "../../dialogs/gesture";
import { app, toast } from "../../state/app";
import type { SettingsTab } from "../../state/dialogs";
import { connection, useStore } from "../../state/store";
import { controller } from "../../start";
import { visible } from "../../text/visible";
import { Control, Fact, type ControlEnv } from "./controls";
import type { Origin, Setting } from "./data";
import { change, notes, undo, type Labeller, type Worder } from "./save";
import { defFor, labelOf, type RowDef } from "./sections";
import { valueWords } from "./words";

export type { ControlEnv } from "./controls";

/** §10.1, with the mock's words: the chip's word for each origin (none for the default). */
const ORIGIN_WORDS: Record<Origin, string> = {
  default: "Default",
  user: "Yours",
  mcp_list: "Yours",
  hae_config: "Fixed when Haecceity started",
  hae_config_content: "Fixed when Haecceity started",
  command_line: "Fixed when Haecceity started",
  plugin: "From a plugin",
  imported: "From another tool's file in this project",
  project: "Set by this project",
};
const PAGE_ORIGIN = { chat: "This chat", browser: "This browser", profile: "The model's own", command_line: "Fixed when Haecceity started" } as const;
export type PageOrigin = keyof typeof PAGE_ORIGIN;
const TONE: Partial<Record<Origin, string>> = { user: "mine", mcp_list: "mine", project: "project", imported: "project" };

/** The origin chip: one word. The file it names is in Details only (Q7). */
export function OriginChip({ origin, narrowed }: { origin: Origin | PageOrigin; path?: string | null; narrowed?: boolean }) {
  const page = origin in PAGE_ORIGIN && !(origin in ORIGIN_WORDS);
  const word = page ? PAGE_ORIGIN[origin as PageOrigin] : narrowed ? "Also limited by this project" : ORIGIN_WORDS[origin as Origin];
  const tone = page ? (origin === "chat" || origin === "browser" ? "local" : "") : (TONE[origin as Origin] ?? "");
  return <span className={`origin ${tone}`}>{word}</span>;
}

/** The modes as names, capitalised (Design §10). */
export const MODE_NAMES = { manual: "Manual", "accept-edits": "Accept edits", auto: "Auto", plan: "Plan", yolo: "YOLO" } as const;

/** A `/config` value in words, for an older host's read-only rows and the blocks that read `/config` (never a secret:
 * the server sends none). */
export function show(key: string, v: unknown): string {
  if (v === null || v === undefined) return key === "tui.permission_mode" ? "Manual" : key === "knowledge.model.model" ? "The chat's model" : "None";
  if (typeof v === "boolean") return v ? "On" : "Off";
  if (typeof v === "number") return v.toLocaleString("en-US");
  if (typeof v === "string") return key === "tui.permission_mode" ? (MODE_NAMES[v as keyof typeof MODE_NAMES] ?? v) : v;
  if (Array.isArray(v)) return v.length ? v.map((x) => (typeof x === "string" ? x : "…")).join(", ") : "None";
  const o = v as Record<string, unknown>;
  if (typeof o.set === "boolean") return o.set ? "Set" : "Not set";
  return Object.keys(o).join(", ") || "None";
}

/** Today's exact change with Copy: only Connections still uses it (its texts are ST6m's and ST7b's). */
export function How({ word, text, open }: { word: string; text: string; file: string | null; open?: boolean }) {
  const copy = () => void navigator.clipboard?.writeText(text).then(() => toast("Copied."), () => toast("Copy did not work: select the text instead."));
  return (
    <details className="how" open={open || undefined}>
      <summary>{word}</summary>
      <code className="how-text">{visible(text)}</code>
      <button type="button" className="btn btn-ghost btn-sm" onClick={copy}>
        Copy
      </button>
    </details>
  );
}

const APPLIES_WORDS = { now: "Applies at once", next_chat: "Applies to new chats", next_start: "Applies the next time Haecceity starts" } as const;
const WHO = { direct: "You, from this page", confirmed: "You, after Haecceity shows what changes", never: "Not from this page" } as const;

/** What the page needs to say a value and a label in words, for any host row. */
export function wordsFor(env: ControlEnv): { label: Labeller; words: Worder } {
  return { label: (r) => labelOf(r.pattern, r.key), words: (r, v) => valueWords(r, v, defFor(r.pattern), env.models) };
}

export interface RowProps {
  section: SettingsTab;
  row: RowDef;
  /** The host's row (0.3.2), or the older host's `/config` setting (read only). */
  host?: SettingRow;
  legacy?: Setting;
  env: ControlEnv;
  /** Why nothing can be saved now (the file's state), or null. */
  blocked: string | null;
  /** The right side when the row is not a key's value (a button, a computed value). */
  value?: ReactNode;
  /** Under the row: a table or a list. */
  extra?: ReactNode;
  /** A consequence the person must see (who receives the turn text). */
  important?: ReactNode;
  /** A problem with this value ("openrouter has no key"). */
  warn?: string | null;
  /** The row the palette or the search landed on. */
  flash?: boolean;
  id: string;
}

const clearNote = (key: string) =>
  notes.setState((n) => {
    const { [key]: _, ...rest } = n;
    return rest;
  });

/** §10.1: what a value set by something else means for the person's own choice. */
function overSentence(r: SettingRow, w: (v: JsonValue | undefined) => string, id: string): string | null {
  const mine = r.mine === undefined || r.mine === null ? w(r.default) : w(r.mine);
  if (r.origin === "project" && r.project === "restrict") return `This project also limits it: ${w(r.value)} is used here. Your own choice (${mine}) is used in your other projects.`;
  if (r.origin === "project") return `This project sets ${w(r.value)} for everyone who works in it. Your own choice (${mine}) is used in your other projects.${["model", "tui.permission_mode", "default_agent"].includes(id) ? " You can change it for one chat, in the chat." : ""}`;
  if (r.origin === "hae_config" || r.origin === "hae_config_content" || r.origin === "command_line") return `Haecceity was started with this fixed (${w(r.value)}). Your own choice (${mine}) is saved, and is used when Haecceity is started without it.`;
  if (r.origin === "imported") return "It waits in Review.";
  if (r.origin === "plugin") return "Turn the plugin off to remove it.";
  return null;
}

export function Row({ section, row, host, legacy, env, blocked, value, extra, important, warn, flash, id }: RowProps) {
  const [open, setOpen] = useState(false);
  const note = useStore(notes, (n) => (host ? n[host.key] : undefined));
  useStore(connection, (s) => s.status); // a reconnect redraws the controls
  const { label, words } = wordsFor(env);
  const w = (v: JsonValue | undefined) => (host ? valueWords(host, v, row, env.models) : "");
  const ctx = { from: section, label, words };
  const later = !!host && !host.page;
  const never = !!host && host.class === "never";
  const readOnly = !!host && (host.origin === "imported" || host.origin === "plugin");
  const outside = host && host.kind.kind === "int" && typeof host.value === "number" && !(host.value === 0 && host.kind.zero) && (host.value < host.kind.min || host.value > host.kind.max);
  const set = (v: JsonValue | undefined, e: { isTrusted: boolean }, reset = false) => {
    if (!host) return;
    clearNote(host.key);
    void change([{ row: host, ...(v === undefined ? {} : { value: v }) }], e, { ...ctx, reset });
  };
  const refuse = (text: string) => host && notes.setState((n) => ({ ...n, [host.key]: { kind: "refused", text } }));
  const Own = row.control;
  const right = value ?? (Own && !later ? <Own section={section} row={row} host={host} env={env} blocked={blocked} /> : host ? (later || never || readOnly ? <Fact row={host} def={row} env={env} /> : <Control row={host} def={row} env={env} blocked={blocked} onChange={(v, e) => set(v, e)} onRefuse={refuse} />) : legacy ? <span className="sval">{visible(show(legacy.key, legacy.value))}</span> : row.key ? <span className="sval">Not shown by this version of Haecceity.</span> : null);
  const origin = host?.origin ?? legacy?.origin;
  const over = host && overSentence(host, w, row.id);
  const why = host && (never || later) ? (later ? null : host.why) : null;
  return (
    <div className={`srow${later ? " soon" : ""}${flash ? " flash" : ""}`} id={id} data-row={row.id} data-section={section} tabIndex={-1}>
      <div className="sl">
        <b>{row.label}</b>
        {row.meaning && <p>{row.meaning}</p>}
        {important && <p className="imp">{important}</p>}
        {over && <p className="st-over">{visible(over)}</p>}
        {why && <p className="st-over">{visible(why)}</p>}
        {outside && host.kind.kind === "int" && (
          <p className="swarn">{`${w(host.value)} is outside what this page offers (${w(host.kind.min)} to ${w(host.kind.max)}). It is used as it is; change it here or reset it.`}</p>
        )}
        {warn && <p className="swarn">{visible(warn)}</p>}
      </div>
      <div className="sc">{right}</div>
      {(row.key || row.pageOrigin) && (
        <div className="sm">
          {row.pageOrigin ? <OriginChip origin={row.pageOrigin} /> : origin && origin !== "default" ? <OriginChip origin={origin} narrowed={host?.origin === "project" && host.project === "restrict"} /> : null}
          {host && host.applies !== "next_chat" && !later && <span>{APPLIES_WORDS[host.applies]}</span>}
          {host && host.mine !== undefined && host.mine !== null && !later && !never && !readOnly && (
            <button type="button" className="btn btn-ghost btn-sm st-quiet" disabled={!!blocked} title={blocked ?? undefined} onClick={(e) => set(undefined, e.nativeEvent, true)}>
              Reset
            </button>
          )}
          {(host || legacy) && (
            <button type="button" className="btn btn-ghost btn-sm st-quiet" aria-expanded={open} onClick={() => setOpen(!open)}>
              Details
            </button>
          )}
          {later && <span className="soon-tag">Not in this page yet</span>}
          {host && host.this_chat !== undefined && JSON.stringify(host.this_chat) !== JSON.stringify(host.value) && !note && (
            <span className="this-chat">This chat still uses {w(host.this_chat)}</span>
          )}
        </div>
      )}
      {note && (
        <p className={note.kind === "saved" ? "save-note" : "save-note swarn"} role="status">
          {note.text}
          {note.entry !== undefined && (
            <button type="button" className="btn btn-ghost btn-sm" onClick={(e) => void undo(note.entry!, e.nativeEvent, ctx).then((t) => t && t !== "Undone." && host && notes.setState((n) => ({ ...n, [host.key]: { kind: "refused", text: t } })))}>
              Undo
            </button>
          )}
          {note.newChat && (
            <button type="button" className="btn btn-secondary btn-sm" onClick={(e) => trustedOk(e.nativeEvent) && void controller?.newChat()}>
              New chat
            </button>
          )}
        </p>
      )}
      {open && (host || legacy) && (
        <dl className="facts st-details">
          <dt>Name in the settings</dt>
          <dd>{visible(host?.key ?? legacy!.key)}</dd>
          {host && (
            <>
              <dt>Built in</dt>
              <dd className="st-sans">{w(host.default)}</dd>
              <dt>This value from</dt>
              <dd className="st-sans">{origin === "default" ? "Built into Haecceity" : visible(host.origin_shown ?? ORIGIN_WORDS[host.origin])}</dd>
              <dt>Who can change it</dt>
              <dd className="st-sans">{later ? "Not from this page yet" : WHO[host.class]}</dd>
            </>
          )}
          {host?.kind.kind === "model" && typeof host.value === "string" && (
            <>
              <dt>The model's id</dt>
              <dd>{visible(host.value)}</dd>
            </>
          )}
          {app.getState().hostSettings ? null : (
            <>
              <dt>Who can change it</dt>
              <dd className="st-sans">This version of Haecceity does not change it from this page.</dd>
            </>
          )}
        </dl>
      )}
      {extra}
    </div>
  );
}
