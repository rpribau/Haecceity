// The Team place's data (KNOWLEDGE-CORE-2 §10.3): the JSON of `/team`, `/kanban`, `/team triage` and `/ontology` as the
// engine puts it in the command reply's `data`, written by hand from TK0's frozen shapes
// (crates/hae-team/src/views.rs, pinned in crates/hae-team/tests/contract.rs) and read defensively: a
// malformed row is dropped, never shown. Every title, label, login, reason and path here came from a forge, a packet or
// a lead: the views show it through `visible`, never as markup.

import { parseCameFrom, type CameFrom } from "../knowledge/chats";

export type Role = "lead" | "member" | "reader" | "none";
export type Lane = "backlog" | "next" | "doing" | "review" | "done";
export const LANES: readonly Lane[] = ["backlog", "next", "doing", "review", "done"];
export const LANE_NAME: Record<Lane, string> = { backlog: "Backlog", next: "Next", doing: "Doing", review: "Review", done: "Done" };
export type DirectiveState = "new" | "live" | "muted" | "expired" | "replaced" | "held";
export type Priority = "normal" | "important";

export interface TeamInfo {
  key: string;
  name: string;
  repository: string;
  organization: string | null;
  roster_version: number | null;
  vocabulary_version: number | null;
}
export interface PendingPublish {
  session: string;
  title: string;
  files: number;
  commits: number;
  card: string | null;
  /** The folder of the chat, when its record is published from there and not from this one. */
  folder: string | null;
}
export interface Withheld {
  login: string;
  file: string;
  reason: string;
}
export interface DirectiveRow {
  key: string;
  title: string;
  priority: Priority;
  author: string;
  valid_from: string;
  valid_to: string | null;
  state: DirectiveState;
  applies: boolean;
}
export interface Evaluation {
  top1: number;
  top3: number;
  links: number;
  at: number;
  dropped: boolean;
}
export interface TeamStatus {
  team: TeamInfo | null;
  role: Role;
  account: string | null;
  publish: string;
  level: string;
  last_sync: number | null;
  syncing: boolean;
  offline: boolean;
  packets_published: number;
  pending_publish: PendingPublish[];
  outbox: number;
  /** Closes and comments the forge refused for good, not told yet (T106-002). */
  refused: string[];
  withheld: Withheld[];
  directives: DirectiveRow[];
  unplanned: { repository: string; sessions: number }[];
  evaluation: Evaluation | null;
  /** The verified roster's people (TK6; empty before a verified roster). */
  people: Person[];
  /** The repositories in the team's scope (T78-001). */
  repositories: string[];
  /** What connects the map's members: person, repository, card, concept, directive (T97-003). */
  links: { from: string; to: string; relation: string; count: number }[];
  /** The team history holds a merge commit (T48-019). */
  merged: boolean;
}

export interface Person {
  account: string;
  role: Role;
  status: "active" | "left";
  since: number;
}

export interface LaneChange {
  lane: Lane;
  cause: string;
  at: number;
}
export interface BoardCard {
  key: string;
  title: string;
  repository: string | null;
  number: number | null;
  is_pull: boolean;
  url: string | null;
  state: string;
  lane: Lane;
  status_by: string;
  since: number | null;
  stalled: boolean;
  pinned_open: boolean;
  assignees: string[];
  labels: string[];
  iteration: string | null;
  sessions: number;
  maybe: number;
  pull_requests: number[];
  history: LaneChange[];
  /** CH6/CH5: where the card came from (`BoardCard.came_from`): your note, or its author's own chat. */
  came_from: CameFrom | null;
}
export interface SessionRow {
  key: string;
  title: string;
  day: string;
  author: string;
  branch: string | null;
}
export interface Board {
  repository: string | null;
  cached_age: number | null;
  lanes: { lane: Lane; cards: BoardCard[] }[];
  unplanned: { repository: string; sessions: SessionRow[] }[];
}

export interface ProposalRow {
  card: string;
  title: string;
  share: number;
  score: number;
  reasons: string[];
}
export interface TriageGroup {
  repository: string;
  branch: string | null;
  sessions: SessionRow[];
  proposals: ProposalRow[];
}
export interface ConceptProposal {
  id: string;
  label: string;
  definition: string | null;
  author: string;
  created: string;
  topic: string | null;
  /** The engine's hash of what the row shows; Approve sends it with the id (T44-013). */
  hash: string;
}
export interface Triage {
  scope: "team" | "own";
  groups: TriageGroup[];
  topics: { label: string; sessions: number }[];
  concept_proposals: ConceptProposal[];
  evaluation: Evaluation | null;
}

export interface ConceptRow {
  slug: string;
  label: string;
  definition: string | null;
  status: "active" | "retired";
  locked: boolean;
  aliases: string[];
  since: string;
  author: string | null;
  replaced_by: string | null;
  sessions: number;
}
export interface OntologyView {
  version: number;
  lead: boolean;
  concepts: ConceptRow[];
  proposals: ConceptProposal[];
}

// ---------------------------------------------------------------- readers

type Obj = Record<string, unknown>;
const obj = (v: unknown): Obj | null => (v && typeof v === "object" && !Array.isArray(v) ? (v as Obj) : null);
const str = (v: unknown): string | null => (typeof v === "string" ? v : null);
const num = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);
const nat = (v: unknown): number => Math.max(0, num(v) ?? 0);
const strs = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : []);
const nums = (v: unknown): number[] => (Array.isArray(v) ? v.filter((x): x is number => typeof x === "number" && Number.isFinite(x)) : []);
function list<T>(v: unknown, read: (o: Obj) => T | null): T[] {
  if (!Array.isArray(v)) return [];
  return v
    .map((x) => {
      const o = obj(x);
      return o ? read(o) : null;
    })
    .filter((x): x is T => x !== null);
}
const oneOf = <T extends string>(v: unknown, all: readonly T[]): T | null => (all.includes(v as T) ? (v as T) : null);

const ROLES: readonly Role[] = ["lead", "member", "reader", "none"];
const STATES: readonly DirectiveState[] = ["new", "live", "muted", "expired", "replaced", "held"];

function evaluation(v: unknown): Evaluation | null {
  const o = obj(v);
  if (!o) return null;
  const top1 = num(o.top1);
  const top3 = num(o.top3);
  if (top1 === null || top3 === null) return null;
  return { top1, top3, links: nat(o.links), at: nat(o.at), dropped: o.dropped === true };
}

function directive(o: Obj): DirectiveRow | null {
  const key = str(o.key);
  const title = str(o.title);
  const state = oneOf(o.state, STATES);
  if (!key?.startsWith("directive:") || title === null || !state) return null;
  return {
    key,
    title,
    priority: o.priority === "important" ? "important" : "normal",
    author: str(o.author) ?? "",
    valid_from: str(o.valid_from) ?? "",
    valid_to: str(o.valid_to),
    state,
    applies: o.applies === true,
  };
}

/** `/team`: null when the reply is not the status shape. */
export function parseStatus(v: unknown): TeamStatus | null {
  const o = obj(v);
  const role = oneOf(o?.role, ROLES);
  if (!o || !role) return null;
  const t = obj(o.team);
  const team: TeamInfo | null =
    t && str(t.key) && str(t.name) !== null
      ? {
          key: str(t.key)!,
          name: str(t.name)!,
          repository: str(t.repository) ?? "",
          organization: str(t.organization),
          roster_version: num(t.roster_version),
          vocabulary_version: num(t.vocabulary_version),
        }
      : null;
  return {
    team,
    role,
    account: str(o.account),
    publish: str(o.publish) ?? "ask",
    level: str(o.level) ?? "work",
    last_sync: num(o.last_sync),
    syncing: o.syncing === true,
    offline: o.offline === true,
    merged: o.merged === true,
    packets_published: nat(o.packets_published),
    pending_publish: list(o.pending_publish, (p) =>
      str(p.session) && str(p.title) !== null
        ? { session: str(p.session)!, title: str(p.title)!, files: nat(p.files), commits: nat(p.commits), card: str(p.card), folder: str(p.folder) }
        : null,
    ),
    outbox: nat(o.outbox),
    refused: Array.isArray(o.refused) ? o.refused.filter((l): l is string => typeof l === "string") : [],
    withheld: list(o.withheld, (w) => (str(w.file) ? { login: str(w.login) ?? "", file: str(w.file)!, reason: str(w.reason) ?? "" } : null)),
    directives: list(o.directives, directive),
    unplanned: list(o.unplanned, (u) => (str(u.repository) ? { repository: str(u.repository)!, sessions: nat(u.sessions) } : null)),
    evaluation: evaluation(o.evaluation),
    people: list(o.people, (p) => {
      const role = oneOf(p.role, ROLES);
      return str(p.account)?.startsWith("acct:") && role
        ? { account: str(p.account)!, role, status: p.status === "left" ? "left" : "active", since: nat(p.since) }
        : null;
    }),
    links: list(o.links, (l) =>
      str(l.from) && str(l.to) && str(l.relation) ? { from: str(l.from)!, to: str(l.to)!, relation: str(l.relation)!, count: nat(l.count) } : null,
    ),
    repositories: Array.isArray(o.repositories) ? o.repositories.filter((r): r is string => str(r)?.startsWith("repo:") === true) : [],
  };
}

function session(o: Obj): SessionRow | null {
  const key = str(o.key);
  if (!key) return null;
  return { key, title: str(o.title) ?? "", day: str(o.day) ?? "", author: str(o.author) ?? "", branch: str(o.branch) };
}

function card(o: Obj): BoardCard | null {
  const key = str(o.key);
  const lane = oneOf(o.lane, LANES);
  if (!key?.startsWith("card:") || !lane) return null;
  return {
    key,
    title: str(o.title) ?? "",
    repository: str(o.repository),
    number: num(o.number),
    is_pull: o.is_pull === true,
    url: str(o.url),
    state: str(o.state) ?? "open",
    lane,
    status_by: str(o.status_by) ?? "default",
    since: num(o.since),
    stalled: o.stalled === true,
    pinned_open: o.pinned_open === true,
    assignees: strs(o.assignees),
    labels: strs(o.labels),
    iteration: str(o.iteration),
    sessions: nat(o.sessions),
    maybe: nat(o.maybe),
    pull_requests: nums(o.pull_requests),
    came_from: parseCameFrom(o.came_from),
    history: list(o.history, (h) => {
      const l = oneOf(h.lane, LANES);
      return l ? { lane: l, cause: str(h.cause) ?? "", at: nat(h.at) } : null;
    }),
  };
}

/** `/kanban`: the five lanes always, in board order (a lane the reply left out is empty). */
export function parseBoard(v: unknown): Board | null {
  const o = obj(v);
  if (!o || !Array.isArray(o.lanes)) return null;
  const got = list(o.lanes, (l) => {
    const lane = oneOf(l.lane, LANES);
    return lane ? { lane, cards: list(l.cards, card) } : null;
  });
  return {
    repository: str(o.repository),
    cached_age: num(o.cached_age),
    lanes: LANES.map((lane) => ({ lane, cards: got.filter((l) => l.lane === lane).flatMap((l) => l.cards) })),
    unplanned: list(o.unplanned, (u) => (str(u.repository) ? { repository: str(u.repository)!, sessions: list(u.sessions, session) } : null)),
  };
}

function conceptProposal(o: Obj): ConceptProposal | null {
  const id = str(o.id);
  const label = str(o.label);
  if (!id || label === null) return null;
  return { id, label, definition: str(o.definition), author: str(o.author) ?? "", created: str(o.created) ?? "", topic: str(o.topic), hash: str(o.hash) ?? "" };
}

/** `/team triage`. */
export function parseTriage(v: unknown): Triage | null {
  const o = obj(v);
  if (!o || !Array.isArray(o.groups)) return null;
  return {
    scope: o.scope === "team" ? "team" : "own",
    groups: list(o.groups, (g) =>
      str(g.repository)
        ? {
            repository: str(g.repository)!,
            branch: str(g.branch),
            sessions: list(g.sessions, session),
            proposals: list(g.proposals, (p) =>
              str(p.card)?.startsWith("card:")
                ? { card: str(p.card)!, title: str(p.title) ?? "", share: num(p.share) ?? 0, score: num(p.score) ?? 0, reasons: strs(p.reasons).slice(0, 4) }
                : null,
            ).slice(0, 3),
          }
        : null,
    ),
    topics: list(o.topics, (t) => (str(t.label) !== null ? { label: str(t.label)!, sessions: nat(t.sessions) } : null)),
    concept_proposals: list(o.concept_proposals, conceptProposal),
    evaluation: evaluation(o.evaluation),
  };
}

/** `/ontology`. */
export function parseOntology(v: unknown): OntologyView | null {
  const o = obj(v);
  if (!o || !Array.isArray(o.concepts)) return null;
  return {
    version: nat(o.version),
    lead: o.lead === true,
    concepts: list(o.concepts, (c) => {
      const slug = str(c.slug);
      const label = str(c.label);
      if (!slug || label === null) return null;
      return {
        slug,
        label,
        definition: str(c.definition),
        status: c.status === "retired" ? "retired" : "active",
        locked: c.locked === true,
        aliases: strs(c.aliases),
        since: str(c.since) ?? "",
        author: str(c.author),
        replaced_by: str(c.replaced_by),
        sessions: nat(c.sessions),
      };
    }),
    proposals: list(o.proposals, conceptProposal),
  };
}

// ---------------------------------------------------------------- words

/** `acct:github.com/alice` → `alice`. */
export const login = (acct: string) =>
  acct
    .replace(/^acct:/, "")
    .split("/")
    .pop() || acct;
/** The person node of an account (§3.2: `person:<host>/<login>` of the primary account). */
export const personOf = (acct: string) => (acct.startsWith("acct:") ? `person:${acct.slice(5)}` : acct);
/** `repo:github.com/acme/billing` → `acme/billing`; a local repository keeps its key's tail. */
export function repoLabel(key: string): string {
  const id = key.replace(/^repo:/, "");
  if (id.startsWith("local/")) return id;
  const at = id.indexOf("/");
  return at < 0 ? id : id.slice(at + 1);
}
/** A card's short name: `#42` for a forge card (`acme/billing#42` where the cards of every repository are together),
 * `Team card` for a team-only one: its key says nothing to a person, and its title is beside it. */
export const cardRef = (c: { number: number | null; repository: string | null }, everywhere = false) =>
  c.number === null ? "Team card" : `${everywhere && c.repository ? repoLabel(c.repository) : ""}#${c.number}`;
export const percent = (x: number) => `${Math.round(x * 100)} %`;

/** Who set the lane (`status_by`), in words. */
export function statusBy(s: string): string {
  if (s === "forge") return "from the forge";
  if (s === "default") return "default lane";
  if (s.startsWith("pin:")) return `pinned by ${login(s.slice(4))}`;
  if (s.startsWith("inferred:")) return `inferred from ${s.slice(9)}`;
  return s;
}

/** Unix seconds → `2026-12-18 10:00` in the viewer's zone. */
export function at(seconds: number): string {
  const d = new Date(seconds * 1000);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

/** Seconds → `2 min`, `3 h`, `4 days`. */
export function age(seconds: number): string {
  if (seconds < 90) return `${Math.max(0, Math.round(seconds))} s`;
  if (seconds < 5400) return `${Math.round(seconds / 60)} min`;
  if (seconds < 129600) return `${Math.round(seconds / 3600)} h`;
  return `${Math.round(seconds / 86400)} days`;
}

// ---------------------------------------------------------------- commands the place sends

/** The text after `/directive new` (TK4's parser: title `|` body, flags anywhere). Null with the reason when the words
 * would be read as something else: a `|` in the title, or a flag inside the text. */
export function directiveArgs(d: { title: string; body: string; team: boolean; important: boolean }): { args: string } | { error: string } {
  const title = d.title.trim();
  const body = d.body.trim();
  if (!title || !body) return { error: "A directive needs a title and a body." };
  if (title.includes("|")) return { error: "The title cannot contain |." };
  if (/--team|--important/.test(`${title} ${body}`)) return { error: "The text cannot contain --team or --important." };
  if (/[\r\n]/.test(title)) return { error: "The title is one line." };
  return { args: `new ${title} | ${body}${d.team ? " --team" : ""}${d.important ? " --important" : ""}` };
}

/** `/team triage confirm <repo> <branch or -> <card>` (coordinator's syntax for TK4). */
export const triageConfirm = (g: TriageGroup, card: string) => `triage confirm ${g.repository} ${g.branch ?? "-"} ${card}`;
export const triageNone = (g: TriageGroup) => `triage none ${g.repository} ${g.branch ?? "-"}`;
/** `/card pin <card key> <lane>`: any card of any repository of the team (the key is the card's own). */
export const pinArgs = (c: BoardCard, lane: Lane) => (c.key.startsWith("card:") ? `pin ${c.key} ${lane}` : null);
/** The account whose pin sets the card's lane, or null. */
export const pinner = (c: BoardCard) => (c.status_by.startsWith("pin:") ? c.status_by.slice(4) : null);

// ---------------------------------------------------------------- before a team (V0.3.1 §12.4, TS1's frozen shapes)
// `/team` with no team open, `/team start|join … --plan|--confirm`, `/team people --forge`
// (crates/hae-team/src/start.rs, docs/design/notes/TS1.md). Every string here came from git, a forge or a roster, or
// is the engine's own sentence about them: the start page shows it through `visible`, as text.

export const START_STATES = ["no_repository", "no_remote", "unsupported_forge", "enterprise", "not_signed_in", "ready", "configured"] as const;
export type StartState = (typeof START_STATES)[number];
export interface Author {
  name: string;
  commits: number;
  last: string;
}
export interface Authors {
  people: Author[];
  more: number;
  commits: number;
  capped: boolean;
  shallow: boolean;
}
export interface TeamStart {
  state: StartState;
  project: string;
  repository: string | null;
  host: string | null;
  kind: "github" | "gitea" | null;
  signed_in: { account: string | null; token_env: string | null } | null;
  sign_in: string | null;
  /** The forge to sign in to, as the settings name it. */
  forge: string | null;
  configured: string | null;
  suggested: string | null;
  new_repository: string | null;
  config_file: string;
  authors: Authors;
}
export type Verb = "start" | "join";
export type Found = "empty" | "team" | "not_empty" | "missing" | "no_access";
export type StepPlace = "machine" | "forge" | "config";
export interface Refused {
  reason: string;
  text: string;
}
export interface TeamPlan {
  verb: Verb;
  repository: string;
  account: string;
  branch: string | null;
  found: Found;
  role: string | null;
  team: { name: string; leads: string[]; members: number } | null;
  scope: string[] | null;
  steps: { where: StepPlace; what: string; files: string[] }[];
  not_done: string[];
  blocked: Refused | null;
  hash: string | null;
}
export interface TeamDone {
  verb: Verb;
  repository: string;
  account: string;
  branch: string;
  commit: string;
  config_file: string;
  config_written: boolean;
  next: { what: string; text: string | null; copy: string | null; link: string | null }[];
}
export interface Collaborators {
  repository: string;
  people: { login: string; role: string | null }[];
  more: boolean;
}

/** The caps of §12.2 item 10, kept here too: the engine sends no more, and the page shows no more if it did. */
export const NAME_MAX = 100;
export const PEOPLE_MAX = 200;
export const LEADS_MAX = 20;
const capped = (s: string, n = NAME_MAX) => [...s].slice(0, n).join("");

function refused(v: unknown): Refused | null {
  const o = obj(v);
  const reason = str(o?.reason);
  const text = str(o?.text);
  return reason && text !== null ? { reason, text } : null;
}

/** `{ "start": TeamStart }`, or null for any other shape. */
export function parseStart(v: unknown): TeamStart | null {
  const o = obj(obj(v)?.start);
  const state = oneOf(o?.state, START_STATES);
  if (!o || !state) return null;
  const a = obj(o.authors);
  const si = obj(o.signed_in);
  return {
    state,
    project: str(o.project) ?? "",
    repository: str(o.repository),
    host: str(o.host),
    kind: oneOf(o.kind, ["github", "gitea"] as const),
    signed_in: si ? { account: str(si.account), token_env: str(si.token_env) } : null,
    sign_in: str(o.sign_in),
    forge: str(o.forge),
    configured: str(o.configured),
    suggested: str(o.suggested),
    new_repository: str(o.new_repository),
    config_file: str(o.config_file) ?? "",
    authors: {
      people: list(a?.people, (p) => (str(p.name) !== null ? { name: capped(str(p.name)!), commits: nat(p.commits), last: str(p.last) ?? "" } : null)).slice(0, PEOPLE_MAX),
      more: nat(a?.more),
      commits: nat(a?.commits),
      capped: a?.capped === true,
      shallow: a?.shallow === true,
    },
  };
}

/** `{ "plan": TeamPlan }`, or null. */
export function parsePlan(v: unknown): TeamPlan | null {
  const o = obj(obj(v)?.plan);
  const verb = oneOf(o?.verb, ["start", "join"] as const);
  const found = oneOf(o?.found, ["empty", "team", "not_empty", "missing", "no_access"] as const);
  if (!o || !verb || !found || str(o.repository) === null) return null;
  const t = obj(o.team);
  return {
    verb,
    repository: str(o.repository)!,
    account: str(o.account) ?? "",
    branch: str(o.branch),
    found,
    role: str(o.role),
    team: t && str(t.name) !== null ? { name: capped(str(t.name)!), leads: strs(t.leads).slice(0, LEADS_MAX).map((l) => capped(l)), members: nat(t.members) } : null,
    scope: Array.isArray(o.scope) ? strs(o.scope) : null,
    steps: list(o.steps, (s) => {
      const where = oneOf(s.where, ["machine", "forge", "config"] as const);
      return where && str(s.what) !== null ? { where, what: str(s.what)!, files: strs(s.files) } : null;
    }),
    not_done: strs(o.not_done),
    blocked: refused(o.blocked),
    hash: str(o.hash),
  };
}

/** A confirm's answer: `{ done }`, `{ refused }`, or both (`config_failed`: pushed, the config not written). */
export function parseDone(v: unknown): { done: TeamDone | null; refused: Refused | null } | null {
  const o = obj(v);
  const d = obj(o?.done);
  const verb = oneOf(d?.verb, ["start", "join"] as const);
  const done: TeamDone | null =
    d && verb && str(d.repository) !== null
      ? {
          verb,
          repository: str(d.repository)!,
          account: str(d.account) ?? "",
          branch: str(d.branch) ?? "",
          commit: str(d.commit) ?? "",
          config_file: str(d.config_file) ?? "",
          config_written: d.config_written === true,
          next: list(d.next, (x) => (str(x.what) !== null ? { what: str(x.what)!, text: str(x.text), copy: str(x.copy), link: str(x.link) } : null)),
        }
      : null;
  const r = refused(o?.refused);
  return done || r ? { done, refused: r } : null;
}

/** `/team people --forge`: `{ collaborators }` or `{ refused }`. */
export function parseCollaborators(v: unknown): { collaborators: Collaborators | null; refused: Refused | null } | null {
  const o = obj(v);
  const c = obj(o?.collaborators);
  const collaborators: Collaborators | null = c
    ? {
        repository: str(c.repository) ?? "",
        people: list(c.people, (p) => (str(p.login) !== null ? { login: capped(str(p.login)!), role: str(p.role) } : null)).slice(0, PEOPLE_MAX),
        more: c.more === true,
      }
    : null;
  const r = refused(o?.refused);
  return collaborators || r ? { collaborators, refused: r } : null;
}
