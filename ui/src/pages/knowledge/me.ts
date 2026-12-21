// The Knowledge place's sixth concept, Me (KNOWLEDGE-CORE-2 §4.3): present when `/knowledge me` lists more than one
// project; it opens to the person's projects, each to its repository, the branches seen in sessions and the cards
// worked on. The JSON is `hae_knowledge::MeView` (crates/hae-knowledge/src/types.rs), read defensively. These
// nodes are the page's own (`addLocal`): this window serves one project, so another project's map is not opened from
// here. Names, labels and titles are project or forge text: shown through `visible` by the explorer.
import { PROJECT_SET, type ConceptSet, type KnowledgeTree } from "./tree";

export interface MeView {
  projects: { hash: string; name: string; repository: string | null; nodes: number; last_session_at: number | null; missing: boolean }[];
  repositories: { key: string; label: string; projects: string[]; branches: string[] }[];
  cards: { key: string; title: string; repository: string; lane: string; sessions: number }[];
  links: { from: string; to: string; why: string; label: string; count: number }[];
}

type Obj = Record<string, unknown>;
const obj = (v: unknown): Obj | null => (v && typeof v === "object" && !Array.isArray(v) ? (v as Obj) : null);
const str = (v: unknown): string | null => (typeof v === "string" ? v : null);
const nat = (v: unknown): number => (typeof v === "number" && Number.isFinite(v) && v > 0 ? v : 0);
const strs = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : []);
const rows = <T>(v: unknown, read: (o: Obj) => T | null): T[] =>
  Array.isArray(v) ? v.map((x) => (obj(x) ? read(obj(x)!) : null)).filter((x): x is T => x !== null) : [];

/** `/knowledge me`'s data (the view itself); null when it is not that shape. */
export function parseMe(v: unknown): MeView | null {
  const o = obj(v);
  if (!o || !Array.isArray(o.projects)) return null;
  return {
    projects: rows(o.projects, (p) =>
      str(p.hash) && str(p.name) !== null
        ? {
            hash: str(p.hash)!,
            name: str(p.name)!,
            repository: str(p.repository),
            nodes: nat(p.nodes),
            last_session_at: typeof p.last_session_at === "number" ? p.last_session_at : null,
            missing: p.missing === true,
          }
        : null,
    ),
    repositories: rows(o.repositories, (r) =>
      str(r.key) ? { key: str(r.key)!, label: str(r.label) ?? str(r.key)!, projects: strs(r.projects), branches: strs(r.branches) } : null,
    ),
    cards: rows(o.cards, (c) =>
      str(c.key) && str(c.repository)
        ? { key: str(c.key)!, title: str(c.title) ?? "", repository: str(c.repository)!, lane: str(c.lane) ?? "", sessions: nat(c.sessions) }
        : null,
    ),
    links: rows(o.links, (l) =>
      str(l.from) && str(l.to) ? { from: str(l.from)!, to: str(l.to)!, why: str(l.why) ?? "", label: str(l.label) ?? "", count: nat(l.count) } : null,
    ),
  };
}

export const ME = "set:me";

/** The project's five concepts and Me above them. */
export function withMe(base: ConceptSet = PROJECT_SET): ConceptSet {
  return {
    ...base,
    concepts: [
      ...base.concepts,
      {
        key: ME,
        label: "Me",
        text: "Your projects on this machine, their repositories, the branches you worked on and your cards.",
        store: null,
        center: [0, -330],
      },
    ],
  };
}

/** Me's members: projects, then under each its repository with its branches and cards. */
export function applyMe(tree: KnowledgeTree, me: MeView): void {
  for (const p of me.projects) {
    const pk = `project:${p.hash}`;
    tree.addLocal(ME, { key: pk, kind: "project", label: p.missing ? `${p.name} (folder gone)` : p.name });
    const repo = me.repositories.find((r) => r.key === p.repository);
    if (!repo || tree.get(repo.key)) continue;
    tree.addLocal(pk, { key: repo.key, kind: "repository", label: repo.label });
    const id = repo.key.replace(/^repo:/, "");
    for (const b of repo.branches) tree.addLocal(repo.key, { key: `branch:${id}@${b}`, kind: "branch", label: b });
    for (const c of me.cards.filter((c) => c.repository === repo.key)) tree.addLocal(repo.key, { key: c.key, kind: "card", label: c.title });
  }
  const m = tree.get(ME);
  if (m) m.size = tree.local.size;
}
