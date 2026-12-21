// The chat and the map, connected (UI-DESIGN-2 §9.7): what a turn touched (**In the map**), what the model learned
// from it (**Learned**), and an edit's file (**Show in map**). Derived on the page: the files from the turn's calls
// (their path relative to the project, as the store keys them), the model-named things from `knowledge_updated.added`.
// Opening any of them is `openNode(key)`: the explorer loads what it needs.
import { createElement, type ReactElement } from "react";
import type { Verdict } from "../../gen";
import type { Turn } from "../../render/turns";
import { Outcome } from "../../render/Outcome";
import { knowledgeUpdates } from "../../state/app";
import type { ToolBlock } from "../../state/slot";
import { connection, createStore, slot, useStore } from "../../state/store";
import type { MapLink } from "../../views/places";

/** Calls whose `filePath` names a file of the project. */
const FILE_TOOLS = new Set(["read", "edit", "write", "multiedit", "patch"]);
const MAX_LINKS = 12;

/** The file a call names, from its raw arguments. */
export function pathOf(t: Pick<ToolBlock, "args">): string | null {
  try {
    const a = JSON.parse(t.args) as Record<string, unknown>;
    for (const k of ["filePath", "file_path", "path"]) if (typeof a[k] === "string" && a[k]) return a[k] as string;
  } catch {
    // not JSON yet (still streaming)
  }
  return null;
}

/** `file:<path from the project root>`, or null for a path outside the project (the store holds none). */
export function fileKey(path: string, root?: string): string | null {
  let p = path.replace(/\\/g, "/");
  const r = root?.replace(/\\/g, "/").replace(/\/+$/, "");
  if (p.startsWith("/")) {
    if (!r || !p.startsWith(`${r}/`)) return null;
    p = p.slice(r.length + 1);
  }
  p = p.replace(/^(\.\/)+/, "");
  if (!p || p.split("/").some((s) => s === ".." || s === "")) return null;
  return `file:${p}`;
}

/** The node of the file a call edited or read (for **Show in map** on its diff). */
export function mapKeyOf(t: Pick<ToolBlock, "args" | "name">, root = connection.getState().project?.root): string | undefined {
  if (!FILE_TOOLS.has(t.name)) return undefined;
  const p = pathOf(t);
  return (p && fileKey(p, root)) || undefined;
}

/** The files a turn read or changed, edits first, once each. */
export function turnLinks(turn: Turn, root = connection.getState().project?.root): MapLink[] {
  const tools = turn.items.flatMap((i) => (i.kind === "tool" ? [i.tool] : i.kind === "group" ? i.tools : []));
  const ordered = [...tools.filter((t) => t.name !== "read"), ...tools.filter((t) => t.name === "read")];
  const out: MapLink[] = [];
  for (const t of ordered) {
    if (!FILE_TOOLS.has(t.name) || t.status !== "done" || t.isError) continue;
    const key = mapKeyOf(t, root);
    if (!key || out.some((l) => l.key === key)) continue;
    out.push({ key, kind: "File", label: key.slice(5).split("/").pop()!, origin: "files" });
    if (out.length === MAX_LINKS) break;
  }
  return out;
}

/** What the model named, by session, from `knowledge_updated.added` (the model tier runs after a turn ends, so what
 * it adds belongs to that session's last turn). shortcut: the store notifies once per frame, so two events in one
 * frame keep only the last one's additions; upgrade by feeding this from the controller when that matters. */
export const learned = createStore<{ bySession: Record<string, MapLink[]> }>({ bySession: {} });
let lastSeen: unknown = null;
knowledgeUpdates.subscribe(() => {
  const e = knowledgeUpdates.getState().last;
  if (!e || e === lastSeen) return;
  lastSeen = e;
  const add = (e.added ?? []).filter((r) => r.origin === "model" && r.session);
  if (!add.length) return;
  learned.setState((s) => {
    const by = { ...s.bySession };
    for (const r of add) {
      const list = by[r.session!] ?? [];
      if (!list.some((l) => l.key === r.key)) by[r.session!] = [...list, { key: r.key, kind: r.kind, label: r.label, origin: "model" }];
    }
    return { bySession: by };
  });
});

/** The outcome of a turn with its links into the map: rendered by the transcript at the turn's verdict. */
export function TurnOutcome({ verdict, turn, id }: { verdict: Verdict; turn: Turn; id: string }): ReactElement {
  const root = useStore(connection, (s) => s.project?.root);
  const session = useStore(slot, (s) => s.sessionId);
  const last = useStore(slot, (s) => [...s.blocks].reverse().find((b) => b.kind === "verdict")?.id === id);
  const fromModel = useStore(learned, (s) => s.bySession[session]);
  return createElement(Outcome, { verdict, inMap: turnLinks(turn, root), learned: last ? (fromModel ?? []) : [] });
}
