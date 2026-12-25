// The team map (KNOWLEDGE-CORE-2 §10.3): the knowledge explorer of design 2 §9 with the team's five concepts on the
// pentagon, People · Repositories · Cards · Concepts · Directives. Their members come from the place's views (`/team`,
// `/kanban`, `/ontology`, `/team triage`); opening one asks `/knowledge open <key>`, which the engine answers from the
// team store (audit F10). A person opens to repositories and cards, a repository to branches, cards and people, a card
// to sessions, branches and pull requests.
import type { MapRoot } from "../knowledge/Explorer";
import type { Link, MapData, Ref } from "../knowledge/data";
import type { ConceptSet } from "../knowledge/tree";
import { login, personOf, repoLabel, type Board, type OntologyView, type TeamStatus, type Triage } from "./data";

export const TEAM_SET: ConceptSet = {
  team: true,
  concepts: [
    { key: "set:people", label: "People", text: "The team's members, as their published work shows them.", store: null, center: [0, 0] },
    { key: "set:repositories", label: "Repositories", text: "The repositories in the team's scope.", store: null, center: [330, -150] },
    { key: "set:cards", label: "Cards", text: "Issues and pull requests on the board, and the team's own cards.", store: null, center: [-330, -150] },
    { key: "set:concepts", label: "Concepts", text: "The team's vocabulary, kept by the lead.", store: null, center: [-250, 230] },
    { key: "set:directives", label: "Directives", text: "What the leads asked every agent to follow.", store: null, center: [270, 230] },
  ],
  home: (kind) =>
    ({ person: "set:people", repository: "set:repositories", card: "set:cards", lead_concept: "set:concepts", directive: "set:directives" })[kind] ?? null,
  opensTo: {
    person: ["repository", "card"],
    repository: ["branch", "card", "person"],
    card: ["session", "branch", "pull_request"],
    lead_concept: ["session", "directive", "card"],
    directive: ["repository", "lead_concept", "team"],
  },
};

const blank = { path: null, start: null, end: null, session: null, turn: null, message: null, commit: null };
const ref = (key: string, kind: string, label: string, origin: Ref["origin"] = "det"): Ref => ({
  id: 0,
  key,
  kind,
  label,
  display: null,
  origin,
  evidence: blank,
  score: 0,
});

export interface TeamViews {
  status: TeamStatus;
  board: Board | null;
  ontology: OntologyView | null;
  triage: Triage | null;
}

/** The first screen's members and the links between them, from what the views already hold (nothing is invented:
 * a person is listed because the roster names them, or their account wrote a directive, a session or a concept, or is
 * assigned a card). */
export function teamMap(v: TeamViews): MapData {
  const top = new Map<string, Ref>();
  const put = (r: Ref) => void (top.has(r.key) || top.set(r.key, r));
  const host = v.status.account?.replace(/^acct:/, "").split("/")[0] ?? null;
  const person = (acct: string) => acct.startsWith("acct:") && put(ref(personOf(acct), "person", login(acct)));
  const repo = (key: string | null) => key?.startsWith("repo:") && put(ref(key, "repository", repoLabel(key)));
  const links: Link[] = [];
  const link = (from: string, to: string, relation: string) => {
    const l = links.find((x) => x.from === from && x.to === to && x.relation === relation);
    if (l) l.count += 1;
    else links.push({ from, to, relation, count: 1 });
  };

  if (v.status.account) person(v.status.account);
  // the whole roster (TK6), including members who have published nothing yet
  for (const p of v.status.people) person(p.account);
  for (const d of v.status.directives) {
    put(ref(d.key, "directive", d.title, "user"));
    if (d.author) person(d.author);
  }
  for (const r of v.status.repositories) repo(r);
  for (const u of v.status.unplanned) repo(u.repository);
  for (const lane of v.board?.lanes ?? []) {
    for (const c of lane.cards) {
      put(ref(c.key, "card", c.title));
      repo(c.repository);
      if (c.repository) link(c.key, c.repository, "in_repository");
      // An assignee is a login on the card's forge.
      const h = c.repository?.replace(/^repo:/, "").split("/")[0] ?? host;
      for (const a of c.assignees) if (h) person(`acct:${h}/${a}`);
    }
  }
  const sessions = [
    ...(v.board?.unplanned ?? []).flatMap((u) => u.sessions.map((s) => [u.repository, s] as const)),
    ...(v.triage?.groups ?? []).flatMap((g) => g.sessions.map((s) => [g.repository, s] as const)),
  ];
  for (const [r, s] of sessions) {
    repo(r);
    if (s.author) {
      person(s.author);
      link(personOf(s.author), r, "works_on");
    }
  }
  for (const c of v.ontology?.concepts ?? []) {
    put(ref(`concept:${c.slug}`, "concept", c.label, "user"));
    if (c.author) person(c.author);
  }
  return {
    map: { nodes: top.size, edges: links.length, files: 0, sessions: 0, model_nodes: 0, last_build_at: null, bytes_on_disk: 0 },
    top: [...top.values()],
    sizes: {},
    links,
    within: {},
  };
}

/** The explorer's source for the team map: the views the place already read (the wire is not asked again). */
export const teamSource =
  (v: TeamViews): MapRoot =>
  async () => ({ map: teamMap(v), set: TEAM_SET });
