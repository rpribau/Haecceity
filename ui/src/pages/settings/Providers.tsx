// Settings › Providers and keys (SETTINGS-UI.md §9.2 with [A5], the approved mock's providers screen): one table, a
// line per provider: its name, its state in words (Ready · No key yet · Needs no key), where requests go, where its
// key comes from in words (never the key, never a variable's name: that is in the provider's Details only), and Add a
// key / Replace / Remove, which open the set-up's key step (the one place the page takes a key). A provider's name
// opens its sheet in place (providers/Sheet.tsx). The timeouts
// below the table are rows of rows/providers.ts. The set-up's `setup/status` gives presence only (S1, FR2).
import { useCallback, useEffect, useRef, useState } from "react";
import type { SetupProvider, SetupStatusResult } from "../../gen";
import { trustedOk } from "../../dialogs/gesture";
import { refusalText } from "../../state/dialogs";
import { controller } from "../../start";
import { visible } from "../../text/visible";
import { setupKeyRemove, setupStatus } from "../../wire/client";
import { openSetup } from "../setup/Setup";
import { hostOf, savedOn } from "../setup/model";
import type { ConfigData, KeyState, SettingsData } from "./data";
import { openAddProvider } from "./providers/Add";
import { openProvider } from "./providers/Sheet";

export interface ProviderRow {
  id: string;
  dialect: string;
  baseUrl: string;
  key: KeyState;
  /** Where its entry came from (a literal key in the config is that layer's). */
  origin: ConfigData["settings"][number];
}

/** The `providers.<id>` rows of `/config` data. */
export function providerRows(data: SettingsData): ProviderRow[] {
  return (data.config?.settings ?? []).flatMap((s) => {
    if (!s.key.startsWith("providers.")) return [];
    const v = (s.value ?? {}) as Record<string, unknown>;
    const k = (v.api_key ?? {}) as Record<string, unknown>;
    return [
      {
        id: s.key.slice("providers.".length),
        dialect: typeof v.dialect === "string" ? v.dialect : "",
        baseUrl: typeof v.base_url === "string" ? v.base_url : "",
        key: { set: k.set === true, variable: typeof k.variable === "string" ? k.variable : null },
        origin: s,
      },
    ];
  });
}

const providerOf = (model: string | null | undefined) => (model && model.includes("/") ? model.slice(0, model.indexOf("/")) : null);

/** What sends requests to each provider: the main model, the fallbacks, agents that pin a model, the knowledge tier. */
export function usesOf(data: SettingsData): Map<string, string[]> {
  const uses = new Map<string, string[]>();
  const add = (provider: string | null, what: string) => {
    if (!provider) return;
    const list = uses.get(provider) ?? [];
    if (!list.includes(what)) list.push(what);
    uses.set(provider, list);
  };
  const model = (data.config?.settings.find((s) => s.key === "model")?.value as string | null | undefined) ?? data.config?.model;
  add(providerOf(model), "the main model");
  const fallbacks = data.config?.settings.find((s) => s.key === "fallback_models")?.value;
  for (const f of Array.isArray(fallbacks) ? fallbacks : []) if (typeof f === "string") add(providerOf(f), `fallback ${f.slice(f.indexOf("/") + 1)}`);
  for (const a of data.config?.agentModels ?? []) if (a.provider && providerOf(model) !== a.provider) add(a.provider, `agent ${a.agent}`);
  const tier = data.knowledge?.tier;
  if (tier && tier.state !== "off") add(tier.provider, "the knowledge naming step");
  return uses;
}

/** The state in words, and its tone (the mock's: ok, attention, quiet). */
export function stateOf(p: SetupProvider): [string, string] {
  if (p.cli != null) return p.cli === "found" ? ["Ready", "ok"] : ["Needs Claude Code on this computer", "muted"];
  // A provider of your own that names no variable is used without a key until one is saved.
  if (p.key === "not_set") return p.key_vars.length ? ["No key yet", "attnc"] : ["No key saved", "muted"];
  if (p.key === "not_needed") return ["Needs no key", "muted"];
  return ["Ready", "ok"];
}

/** §9.2 "Where a key comes from, in words"; nothing when the state already says it. */
export function keyWords(p: SetupProvider): string {
  if (p.cli != null) return p.cli === "found" ? "Uses your Claude plan." : "";
  switch (p.key_source) {
    case "file":
      return p.saved_at_ms ? `Saved here on ${savedOn(p.saved_at_ms)}.` : "Saved here.";
    case "env":
      return `This computer already provides a key for ${visible(p.label)}. It is used first; a key saved here is used when that one is gone.`;
    case "config":
      return "A key is written in your settings. It is used first.";
  }
  if (p.key === "not_set" && !p.key_vars.length) return "Used with no key until you save one here.";
  return "";
}

export const where = (p: SetupProvider) => (p.cli != null ? "Claude Code on this computer" : visible(hostOf(p)));

/** Remove asks once, in place (§5.6). */
function RemoveKey({ p, done }: { p: SetupProvider; done: (error: string | null) => void }) {
  const [asking, setAsking] = useState(false);
  return (
    <button
      type="button"
      className="btn btn-ghost btn-sm"
      aria-label={asking ? `Remove the saved key for ${visible(p.label)}?` : `Remove the key for ${visible(p.label)}`}
      onClick={(e) => {
        if (!trustedOk(e.nativeEvent) || !controller) return;
        if (!asking) return setAsking(true);
        setupKeyRemove(controller, { provider: p.id }).then(
          () => done(null),
          (err) => done(refusalText(err)),
        );
      }}
    >
      {asking ? "Remove the saved key?" : "Remove"}
    </button>
  );
}

/** Add a key, or Replace and Remove for a saved one; a key from this computer or the settings has none here. */
export function KeyActions({ p, reload }: { p: SetupProvider; reload: (error: string | null) => void }) {
  if (p.cli == null && p.key === "not_set")
    return (
      <button type="button" className="btn btn-primary btn-sm" aria-label={`Add a key for ${visible(p.label)}`} onClick={() => openSetup(p.id)}>
        Add a key
      </button>
    );
  if (p.key_source !== "file") return null;
  return (
    <>
      <button type="button" className="btn btn-ghost btn-sm" aria-label={`Replace the key for ${visible(p.label)}`} onClick={() => openSetup(p.id)}>
        Replace
      </button>
      <RemoveKey p={p} done={reload} />
    </>
  );
}

/** `setup/status`, read on mount and again after a key is removed. */
export function useProviders() {
  const [status, setStatus] = useState<SetupStatusResult | null>(null);
  const [unread, setUnread] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const asked = useRef(0);
  const load = useCallback((why: string | null = null) => {
    setError(why);
    const at = ++asked.current; // an older answer never lands over a newer one (T128-001)
    if (controller)
      setupStatus(controller).then(
        (s) => at === asked.current && (setStatus(s), setUnread(false)),
        () => at === asked.current && (setStatus(null), setUnread(true)),
      );
  }, []);
  useEffect(() => load(), [load]);
  return { status, unread, error, load };
}

export function Providers() {
  const { status, unread, error, load } = useProviders();
  return (
    <>
      {error && (
        <p className="page-error" role="alert">
          {visible(error)}
        </p>
      )}
      {!status ? (
        <p className="empty-line">{unread ? "This version of Haecceity does not list its providers here." : "Reading the providers…"}</p>
      ) : (
        <table className="prov-t st-prov-t" aria-label="Providers">
          <thead>
            <tr>
              <th scope="col">Provider</th>
              <th scope="col">State</th>
              <th scope="col">Where requests go</th>
              <th scope="col">Key</th>
              <th scope="col">
                <span className="visually-hidden">Actions</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {status.providers.map((p) => {
              const [state, tone] = stateOf(p);
              return (
                <tr key={p.id}>
                  <td>
                    <button type="button" className="st-link" onClick={() => openProvider(p.id)}>
                      <b>{visible(p.label)}</b>
                    </button>
                  </td>
                  <td className={tone}>{state}</td>
                  <td>{p.cli != null ? where(p) : <code>{where(p)}</code>}</td>
                  <td>
                    <span className="st-keyw">{keyWords(p)}</span>
                    {/* T143-002: why it has no key, when the address is the reason */}
                    {p.key === "not_set" && p.host_note && <small className="muted"> {visible(p.host_note)}.</small>}
                  </td>
                  <td className="st-acts">
                    <KeyActions p={p} reload={load} />
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
      <div className="detail-actions">
        <button type="button" className="btn btn-secondary btn-sm" onClick={() => openSetup()}>
          Set up a model
        </button>
        <button type="button" className="btn btn-secondary btn-sm" onClick={openAddProvider}>
          Add a provider
        </button>
      </div>
      <h3 className="sub3">For every provider</h3>
    </>
  );
}

/** Providers the person uses that have no key (Overview › Needs you). */
export function missingKeys(data: SettingsData): { id: string; variable: string; uses: string[] }[] {
  const uses = usesOf(data);
  return providerRows(data).flatMap((p) => (!p.key.set && p.key.variable && p.dialect !== "claude_code" && uses.has(p.id) ? [{ id: p.id, variable: p.key.variable, uses: uses.get(p.id)! }] : []));
}
