// The entries of a map a person adds (hooks, language servers): the ids the host serves and the ones the loader saw (a
// project's, a plugin's), with where each comes from. Only the person's own are changed here.
import { useReducer } from "react";
import type { ExtensionItem, Origin, SettingsData } from "../data";
import { useDraft } from "../sheet";

export interface Held {
  id: string;
  origin: Origin;
  /** The loader's word for it, when it listed it. */
  seen?: ExtensionItem;
}

export function entriesOf(data: SettingsData, map: "hooks" | "lsp.servers", kind: ExtensionItem["kind"]): Held[] {
  const seen = (data.config?.extensions ?? []).filter((x) => x.kind === kind);
  const depth = map.split(".").length;
  const ids = new Set([...(data.host?.maps.find((m) => m.key === map)?.ids ?? []), ...seen.map((x) => x.name)]);
  return [...ids].sort().map((id) => {
    const s = seen.find((x) => x.name === id);
    const row = data.host?.rows.find((r) => r.path.slice(0, depth).join(".") === map && r.path[depth] === id);
    return { id, origin: row?.origin ?? s?.origin ?? "user", seen: s };
  });
}

export const own = (origin: Origin) => origin !== "project" && origin !== "plugin" && origin !== "imported";

/** What a line says of one that is not the person's. */
export const notYours = (h: Held) => (own(h.origin) ? "" : h.origin === "plugin" ? " Turn the plugin off to remove it." : " It waits in Review.");

export const waits = (h: Held) => h.seen?.status === "needs approval";

/** `useDraft` for a field a person types in: the store repaints a frame later, and a controlled field would show the old
 * text (and move the cursor) until then. */
export function useTyped<T>(key: string, initial: T): [T, (value: T) => void] {
  const [value, set] = useDraft(key, initial);
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  return [value, (v) => (set(v), redraw())];
}
