// The pretend home engine of the folder chooser (SIDEBAR.md §6.2): the folders of the approved mock
// (ui-mock-3/sidebar-data.js), answered as `folders/list`, `places/open` and `places/found` answer. Pure: vitest and the
// browser's page (chooser-app.tsx) use the same one.
import type { FoldersListParams, FoldersListResult, FoldersWhy, PlaceProject, PlacesListResult, PlacesRefusal } from "../src/gen";
import { RpcError } from "../src/wire/client";

/** A folder's name is the disk's. */
export const HOSTILE = "photos\u202egnp.exe";

const TREE: Record<string, string[]> = {
  "/": ["~", "/Volumes/Archive"],
  "/Volumes/Archive": ["2024", "2025", "scans"],
  "/Volumes/Archive/scans": Array.from({ length: 1240 }, (_, i) => `scan-${String(i + 1).padStart(4, "0")}`),
  "~": ["Applications", "code", "Desktop", "Documents", "Downloads", "garden-club", "Movies", "Music", "Pictures", "work"],
  "~/code": ["choir-schedule", "dotfiles", "harbour-maps", "lighthouse", "lighthouse-fix-141", "new-thing", "tamarind", "tide-api", "warehouse"],
  "~/code/new-thing": ["docs", "src"],
  "~/Documents": ["field-notes", "invoices", "recipes", "thesis"],
  "~/Downloads": ["fonts", HOSTILE],
  "~/work": ["almanac", "ledger", "web"],
};

const project = (id: string, name: string, path: string, gone = false): PlaceProject => ({ id, name, path, ...(gone && { gone }) });
export const GONE = project("00000004", "almanac", "~/code/almanac", true);

export const places = (over: Partial<PlacesListResult> = {}): PlacesListResult => ({
  machine: "marlin",
  home: "~",
  projects: [project("00000001", "tamarind", "~/code/tamarind"), project("00000002", "harbour-maps", "~/code/harbour-maps"), project("00000003", "field-notes", "~/Documents/field-notes")],
  chats: [],
  folders: [
    ["~/code/lighthouse", 14],
    ["~/code/tide-api", 6],
    ["~/work/web", 2],
    ["~/Documents/thesis", 3],
    ["~/code/lighthouse-fix-141", 1],
  ].map(([path, chats]) => ({ name: String(path).split("/").at(-1)!, path: String(path), chats: Number(chats) })),
  ...over,
});

export interface FolderHost {
  tree: Record<string, string[]>;
  /** Folders that answer `why`; "wait": they never answer. */
  why: Record<string, FoldersWhy | "wait">;
  /** The first folder that is refused as a project, and why. */
  refuse: Record<string, PlacesRefusal>;
  many: boolean;
  asked: [string, Record<string, unknown>][];
  request<T>(method: string, params?: unknown): Promise<T>;
}

export function folderHost(list: PlacesListResult, over: Partial<Pick<FolderHost, "why" | "refuse" | "many">> = {}): FolderHost {
  const refused = (reason: PlacesRefusal) => new RpcError(-32009, `refused: ${reason}`, { reason });
  const host: FolderHost = {
    tree: { ...TREE },
    why: { "~/Desktop": "refused" },
    refuse: {},
    many: false,
    asked: [],
    ...over,
    async request<T>(method: string, params?: unknown): Promise<T> {
      const p = (params ?? {}) as Record<string, unknown>;
      host.asked.push([method, p]);
      if (method === "folders/list") return listing(p) as Promise<T>;
      const reason = host.refuse[String(p.path)];
      if (reason) throw refused(reason);
      if (method === "places/found") return {} as T;
      return { id: list.projects.find((x) => x.path === p.path)?.id ?? "0000000a" } as T;
    },
  };
  async function listing({ path = "~", text = "" }: FoldersListParams): Promise<FoldersListResult> {
    const at = path!;
    const root = at === "/" ? "/" : at.startsWith("~") ? "~" : "/Volumes/Archive";
    const answer = { machine: list.machine, at, root, names: [] };
    const why = host.why[at];
    if (why === "wait") return new Promise(() => {});
    if (why) return { ...answer, why };
    const parent = at.slice(0, at.lastIndexOf("/"));
    if (at.startsWith("/") && root !== "/" && !at.startsWith(root)) throw refused("outside");
    if (!host.tree[at] && !host.tree[parent]?.includes(at.slice(parent.length + 1))) return { ...answer, why: "gone" };
    const words = text!.toLowerCase().split(/\s+/).filter(Boolean);
    const fit = (host.tree[at] ?? []).filter((n) => words.every((w) => n.toLowerCase().includes(w)));
    const names = fit.slice(0, 200).map((name) => {
      const full = at === "/" ? name : `${at}/${name}`;
      const id = list.projects.find((x) => x.path === full)?.id;
      return { name: name.split("/").at(-1)!, path: full, ...(id && { listed: id }) };
    });
    return { ...answer, names, ...(fit.length > 200 && { more: fit.length - 200 }), ...(host.many && { many: true }) };
  }
  return host;
}
