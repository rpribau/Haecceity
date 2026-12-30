// A provider's sheet (map-SETTINGS P1, the approved mock's `providerSheet`): its key (the one thing never edited as a
// setting: the set-up's key step saves it; the variables and a key file are facts, class C), where its requests go
// (behind Change, so the host's confirmation is asked for), what it talks like, its headers (names only, class D), the
// Claude plan's settings, and under More its own waits and limit. `provider.*` is the default provider's (`nvidia`);
// `providers.<id>.*` wins over it. Every one of these applies at the next start (F1): the host's row says so. A held key
// fixes the address and the dialect ([A5]); the host refuses, and the row says why.
import "./providers.css";
import { useEffect, useState, type ReactNode } from "react";
import type { SettingRow, SetupProvider } from "../../../gen";
import { useStore } from "../../../state/store";
import { visible } from "../../../text/visible";
import { Back, Heading } from "../catalog/Catalog";
import { absentRow, hostRow, settingsData, type SettingsData } from "../data";
import { RemoveButton, useRemoval } from "../entries";
import { KeyActions, keyWords, providerRows, stateOf, usesOf, useProviders, where } from "../Providers";
import { Row, wordsFor, type ControlEnv } from "../Row";
import { providerFields, providerWaits } from "../rows/providers";
import { change, notes } from "../save";
import { rowDomId, type RowControlProps, type RowDef } from "../sections";
import { closeSheet, openSheet, useDraft, type SheetProps } from "../sheet";
import { BUILT_IN } from "./builtin";

const DEFAULT = "nvidia";
/** The mock's order and words of the two a person may choose; `claude_code` is the Claude plan's own. */
const CHOICES = ["openai_chat", "anthropic_messages"];
const ENV_KEY = "This computer provides this provider's key, so its address is not changed from this page.";
const HELD_KEY = "Your settings hold this provider's key, so its address is not changed from this page.";
const ELSEWHERE = "This version of Haecceity does not change it from this page.";

export const openProvider = (id: string) => openSheet("providers", (props) => <ProviderSheet id={id} {...props} />);

/** A field of `providers.<id>`; one no file holds yet applies at the next start too (F1). */
function entryOf(data: SettingsData, id: string, field: string): SettingRow | undefined {
  const row = absentRow(data, "providers", id, field);
  return row && !data.host!.rows.includes(row) ? { ...row, applies: "next_start" } : row;
}

/** The host's row of one field of a provider. The default provider's is `provider.<field>` unless its own entry sets it. */
function fieldOf(data: SettingsData, id: string, field: string): SettingRow | undefined {
  if (id !== DEFAULT) return entryOf(data, id, field);
  const own = hostRow(data, ["providers", id, field]);
  return own && own.value !== null ? own : hostRow(data, ["provider", field]);
}

/** A fact of the sheet that is no setting row: the label and its line, the value, and Details in place. */
function Fact({ label, meaning, value, why, details }: { label: string; meaning?: string; value: ReactNode; why?: string | null; details: [string, string][] }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="srow">
      <div className="sl">
        <b>{label}</b>
        {meaning && <p>{meaning}</p>}
        {why && <p className="st-over">{why}</p>}
      </div>
      <div className="sc">{value}</div>
      <div className="sm">
        <button type="button" className="btn btn-ghost btn-sm st-quiet" aria-expanded={open} onClick={() => setOpen(!open)}>
          Details
        </button>
      </div>
      {open && (
        <dl className="facts st-details">
          {details.map(([t, d]) => (
            <div key={t}>
              <dt>{t}</dt>
              <dd>{d}</dd>
            </div>
          ))}
        </dl>
      )}
    </div>
  );
}

/** The address: a fact with Change. Nothing is sent until Save, which the host answers with its confirmation; the typed
 * address is kept while that is shown. The field starts empty: the host serves an address as its origin only. */
function addressControl(shown: string): (props: RowControlProps) => ReactNode {
  return function Address({ host, env, blocked }: RowControlProps) {
    const key = host!.key;
    const [open, setOpen] = useDraft(`open:${key}`, false);
    // The field's own state, mirrored to the sheet's draft: the store redraws a frame later, too late for a controlled
    // field (keys typed in between are lost).
    const [kept, keep] = useDraft(`address:${key}`, "");
    const [text, setTyped] = useState(kept);
    const setText = (v: string) => (setTyped(v), keep(v));
    const note = useStore(notes, (n) => n[key]);
    useEffect(() => {
      if (note?.kind === "saved") {
        setOpen(false);
        setText("");
      }
    }, [note]);
    const now = <code className="sval">{visible(typeof host!.value === "string" && host!.value ? host!.value : shown)}</code>;
    if (host!.class === "never") return now;
    const save = (e: { isTrusted: boolean }) => {
      if (!text.trim()) return;
      notes.setState((all) => {
        const { [key]: _, ...rest } = all;
        return rest;
      });
      void change([{ row: host!, value: text.trim() }], e, { from: "providers", words: wordsFor(env).words, label: () => "The address" });
    };
    return (
      <span className="st-stack-r">
        {now}
        {!open ? (
          <button type="button" className="btn btn-secondary btn-sm" disabled={!!blocked} title={blocked ?? undefined} onClick={() => setOpen(true)}>
            Change
          </button>
        ) : (
          <span className="st-add">
            <input className="field st-text mono" aria-label="The provider's new address" placeholder="https://" spellCheck={false} autoComplete="off" autoFocus value={text} disabled={!!blocked} onChange={(e) => setText(e.target.value)} onKeyDown={(e) => e.key === "Enter" && save(e.nativeEvent)} />
            <button type="button" className="btn btn-secondary btn-sm" disabled={!!blocked || !text.trim()} onClick={(e) => save(e.nativeEvent)}>
              Save
            </button>
            <button type="button" className="btn btn-ghost btn-sm" onClick={() => (setOpen(false), setText(""))}>
              Cancel
            </button>
          </span>
        )}
      </span>
    );
  };
}

const namesOf = (v: unknown): string[] => (Array.isArray(v) ? v.map(String) : v && typeof v === "object" ? Object.keys(v) : []);

function ProviderSheet({ id, env, blocked }: SheetProps & { id: string }) {
  const { status, unread, error, load } = useProviders();
  const data = useStore(settingsData, (s) => s);
  const p = status?.providers.find((x) => x.id === id);
  // Kept while the sheet is open: the component must stay the same one between redraws, or its field loses the focus.
  const [address] = useState(() => new Map<string, ReturnType<typeof addressControl>>());
  if (!p)
    return (
      <>
        <Back word="Providers and keys" onBack={closeSheet} />
        <p className="empty-line">{unread ? "This version of Haecceity does not list its providers here." : "Reading the providers…"}</p>
      </>
    );
  const shown = where(p);
  if (!address.has(shown)) address.set(shown, addressControl(shown));
  return <Body p={p} data={data} env={env} blocked={blocked} error={error} reload={load} Address={address.get(shown)!} />;
}

function Body({ p, data, env, blocked, error, reload, Address }: { p: SetupProvider; data: SettingsData; env: ControlEnv; blocked: string | null; error: string | null; reload: (error: string | null) => void; Address: (props: RowControlProps) => ReactNode }) {
  const name = visible(p.label);
  const claude = p.cli != null;
  const defs = providerFields(name);
  const listed = providerRows(data).find((r) => r.id === p.id);
  const headerNames = namesOf(listed && (listed.origin.value as { headers?: unknown }).headers);
  // [A5], for a row no file holds yet (the host says it itself on the rows it serves).
  const held = p.key_source === "env" ? ENV_KEY : p.key_source === "config" || headerNames.length ? HELD_KEY : null;
  const guarded = (row: SettingRow) => (held && !data.host?.rows.some((r) => r.key === row.key) ? { ...row, class: "never" as const, why: held } : row);
  const draw = (def: RowDef, host: SettingRow, important?: string) => <Row key={def.id} id={rowDomId("providers", def.id)} section="providers" row={def} host={host} env={env} blocked={blocked} important={important} />;

  const address = claude ? undefined : fieldOf(data, p.id, "base_url");
  const dialect = fieldOf(data, p.id, "dialect");
  const speaks = typeof dialect?.value === "string" ? dialect.value : listed?.dialect || "openai_chat";
  const headers = fieldOf(data, p.id, "headers");
  const settings = fieldOf(data, p.id, "settings");
  const envFile = p.id === DEFAULT && !!hostRow(data, ["provider", "env_file"])?.value;
  const general = data.config?.settings.find((s) => s.key === "provider.requests_per_minute")?.value;
  const rpm = p.id === DEFAULT && typeof general === "number" && general ? "As for every provider" : "No limit";
  const waits = providerWaits(rpm).flatMap(([field, def]) => {
    const row = entryOf(data, p.id, field);
    return row ? [draw(def, row)] : [];
  });
  const details: [string, string][] = p.key_source === "env" ? [] : [["Kept", p.key_source === "file" ? "On this computer, sent only to the provider's address" : p.key === "not_needed" ? "This provider takes no key" : "Nowhere yet"]];
  if (p.key_vars.length) details.push(["Read from", visible(p.key_vars.join(" or "))], ["Who can change it", "Not from this page"]);
  // One of your own, and written in your file: it can be removed. Not while a key of it is saved here (the file would
  // keep a key nothing shows) or while something sends it requests (they would go to the default provider).
  const removal = useRemoval("providers", { map: "providers", id: p.id }, env, closeSheet);
  const own = !BUILT_IN.includes(p.id);
  const mine = own && !!data.host?.rows.some((r) => r.path[0] === "providers" && r.path[1] === p.id && r.mine != null);
  const used = usesOf(data).get(p.id);
  const keep = p.key_source === "file" ? "To remove it, remove its saved key first." : used ? `To remove it, stop using it first: ${visible(used.join(", "))}.` : null;
  return (
    <div className="st-provsheet">
      <Back word="Providers and keys" onBack={closeSheet} />
      <Heading text={name} />
      <p className="lede">{stateOf(p)[0]}</p>
      {own && <p className="fine2">Chats can use a provider you added after Haecceity starts again.</p>}
      {error && (
        <p className="page-error" role="alert">
          {visible(error)}
        </p>
      )}
      <Fact
        label="Key"
        why={envFile ? "A file read for a key is changed in your settings file, by hand." : null}
        value={
          <span className="st-stack-r">
            <span className="st-keyw">{keyWords(p) || stateOf(p)[0]}</span>
            <KeyActions p={p} reload={reload} />
          </span>
        }
        details={details}
      />
      {address ? (
        draw({ ...defs.base_url, control: Address }, guarded(address), p.key_source === "file" ? "The key saved here stays with the old address. After the change, add a key for the new one." : undefined)
      ) : (
        <Fact label={defs.base_url.label} meaning={defs.base_url.meaning} value={<code className="sval">{where(p)}</code>} why={claude ? null : (held ?? ELSEWHERE)} details={[["Name in the settings", `providers.${visible(p.id)}.base_url`]]} />
      )}
      {dialect ? (
        // Only the two a person may choose; the Claude plan's own form is a fact.
        draw(defs.dialect, speaks === "claude_code" ? { ...dialect, value: speaks, class: "never", why: undefined } : { ...guarded(dialect), kind: { kind: "choice", values: CHOICES }, value: speaks })
      ) : (
        <Fact label={defs.dialect.label} meaning={defs.dialect.meaning} value={<span className="sval">{visible((defs.dialect.choices![speaks] as string) ?? speaks)}</span>} details={[["Name in the settings", `providers.${visible(p.id)}.dialect`]]} />
      )}
      {headers && namesOf(headers.value).length > 0 && draw(defs.headers, headers)}
      {settings && (claude || namesOf(settings.value).length > 0) && draw(defs.settings, settings)}
      {waits.length > 0 && (
        <details className="st-more">
          <summary>More</summary>
          {waits}
        </details>
      )}
      {(mine || removal.asked) && <RemoveButton id={p.id} removal={removal} blocked={blocked} why={keep} />}
    </div>
  );
}
