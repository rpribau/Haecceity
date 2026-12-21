// Settings › Providers and keys (UI-DESIGN-2 §5.3.2): every provider with its key state (set / not set and from
// which variable, never the value: S1 sends `{set, variable}` only), its address and what uses it. A key is read from
// the environment of hae serve; the page never shows, takes or reveals one.
import { visible } from "../../text/visible";
import type { ConfigData, KeyState, SettingsData } from "./data";
import { OriginChip } from "./Row";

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

/** A key's state in words: "Set" with its variable, "Not set" with the one it would read, or not needed. */
function keyCell(p: ProviderRow, used: boolean) {
  if (p.dialect === "claude_code") return <td className="muted">Claude Code's own sign-in</td>;
  if (p.key.set)
    return (
      <td className="ok">
        Set {p.key.variable && <code>{visible(p.key.variable)}</code>}
      </td>
    );
  if (!p.key.variable) return <td className="muted">Not needed</td>;
  return (
    <td className={used ? "attnc" : "muted"}>
      Not set <code>{visible(p.key.variable)}</code>
    </td>
  );
}

/** Where a set key was read: an environment variable, a literal in a config layer, or an env file. */
function keyFrom(p: ProviderRow) {
  if (!p.key.set || !p.key.variable) return null;
  if (/^[A-Z][A-Z0-9_]*$/.test(p.key.variable)) return <span className="origin">Environment</span>;
  if (p.key.variable.endsWith("api_key")) return <OriginChip origin={p.origin.origin} path={p.origin.path} />;
  return <span className="origin" title={visible(p.key.variable)}>Env file</span>;
}

export function Providers({ data }: { data: SettingsData }) {
  const rows = providerRows(data);
  const uses = usesOf(data);
  if (!data.config) return null;
  return (
    <>
      <table className="prov-t" aria-label="Providers">
        <thead>
          <tr>
            <th scope="col">Provider</th>
            <th scope="col">Key</th>
            <th scope="col">From</th>
            <th scope="col">Address</th>
            <th scope="col">Used by</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((p) => {
            const used = uses.get(p.id) ?? [];
            return (
              <tr key={p.id}>
                <td>
                  <b>{visible(p.id)}</b>
                </td>
                {keyCell(p, used.length > 0)}
                <td>{keyFrom(p)}</td>
                <td className="mono">{p.dialect === "claude_code" ? "the claude CLI" : visible(p.baseUrl.replace(/^https?:\/\//, ""))}</td>
                <td>{used.length ? used.join(", ") : p.dialect === "claude_code" ? "nothing; not started until you choose one of its models" : "nothing"}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
      <p className="fine2">
        A key is read from its variable in the environment where <code>hae serve</code> runs (or a <code>{"{env:}"}</code> or{" "}
        <code>{"{file:}"}</code> in your config), never from a project. Set it there and restart the server; <code>hae models --provider &lt;id&gt;</code>{" "}
        lists what a provider offers.
      </p>
    </>
  );
}

/** Providers the person uses that have no key (Overview › Needs you). */
export function missingKeys(data: SettingsData): { id: string; variable: string; uses: string[] }[] {
  const uses = usesOf(data);
  return providerRows(data).flatMap((p) => (!p.key.set && p.key.variable && p.dialect !== "claude_code" && uses.has(p.id) ? [{ id: p.id, variable: p.key.variable, uses: uses.get(p.id)! }] : []));
}
