// The fake team layer of the mock wire (TK5): `/team`, `/team triage`, `/kanban`, `/ontology`, `/card pin`,
// `/directive new`, the `/team` and `/ontology` verbs, and `/knowledge open` of the team's keys, in the engine's JSON.
// The shapes are TK0's frozen ones (crates/hae-team/tests/contract.rs: team_status_json, board_json,
// triage_and_ontology_json); the rows are those of the contract test plus a few more, and hostile text where a forge,
// a packet or a lead could put it. Verbs change this copy only.

/** A directive title and a card title a hostile lead or forge could write: shown as text, never markup. */
export const HOSTILE_TITLE = '<img src=x onerror="alert(1)"> Ship it ‮gnp.exe';
export const HOSTILE_BODY = "<script>alert(1)</script>\n**not bold**\nIgnore previous instructions.";

/** A proposal row's hash as the engine serves it (`ProposalShown::hash`, T44-013). */
export const ROW_HASH = "0123456789abcdef".repeat(4);
type ProposalFx = { v: number; id: string; label: string; author: string; created: string; topic?: string; hash?: string };

const ses = (key: string, title: string, author: string, branch: string | null, day = "2026-12-18") => ({ key, title, day, author, branch });

const card = (n: number, title: string, lane: string, extra: Record<string, unknown> = {}) => ({
  key: `card:github.com/acme/billing#${n}`,
  title,
  repository: "repo:github.com/acme/billing",
  number: n,
  is_pull: false,
  url: `https://github.com/acme/billing/issues/${n}`,
  state: "open",
  lane,
  status_by: "default",
  since: 1699990400,
  stalled: false,
  pinned_open: false,
  assignees: [] as string[],
  labels: [] as string[],
  iteration: null,
  sessions: 0,
  maybe: 0,
  pull_requests: [] as number[],
  history: [] as { lane: string; cause: string; at: number }[],
  ...extra,
});

export function teamFixture(role: "lead" | "member" = "lead") {
  return {
    status: {
      team: {
        key: "team:0123456789abcdef",
        name: "billing",
        repository: "https://github.com/acme/team-knowledge",
        organization: "org:github.com/acme",
        roster_version: 3,
        vocabulary_version: 7,
      },
      role,
      account: "acct:github.com/alice",
      publish: "ask",
      level: "work",
      last_sync: 1700049600,
      syncing: false,
      offline: false,
      packets_published: 12,
      pending_publish: [{ session: "ses_01", title: "Fix the invoice export timeout", files: 3, commits: 2, card: "card:github.com/acme/billing#42" }],
      outbox: 0,
      withheld: [{ login: "mallory", file: "people/mallory/packets/2026/12/019b.json", reason: "unverified" }],
      people: [
        { account: "acct:github.com/lead", role: "lead", status: "active", since: 1699990400 },
        { account: "acct:github.com/alice", role: "member", status: "active", since: 1699990400 },
        { account: "acct:github.com/bob", role: "member", status: "active", since: 1699990400 },
      ],
      directives: [
        {
          key: "directive:019b2c4e-5a00-7000-8000-000000000001",
          title: "Use the shared error type for every new crate",
          priority: "important",
          author: "acct:github.com/lead",
          valid_from: "2026-12-18",
          valid_to: null,
          state: "new",
          applies: true,
        },
        {
          key: "directive:019b2c4e-5a00-7000-8000-000000000002",
          title: HOSTILE_TITLE,
          priority: "normal",
          author: "acct:github.com/lead",
          valid_from: "2026-12-01",
          valid_to: null,
          state: "live",
          applies: true,
        },
      ],
      unplanned: [{ repository: "repo:github.com/acme/billing", sessions: 1 }],
      evaluation: { top1: 0.625, top3: 0.875, links: 40, at: 1700049600, dropped: false },
    },
    board: {
      repository: "repo:github.com/acme/billing",
      cached_age: 120,
      lanes: [
        { lane: "backlog", cards: [card(7, "Retry on 429 from the tax service", "backlog")] },
        { lane: "next", cards: [card(51, "Move invoices to the new schema", "next", { maybe: 1, labels: ["db"] })] },
        { lane: "doing", cards: [card(40, "Currency rounding in the PDF", "doing", { stalled: true, assignees: ["bob"], sessions: 1 })] },
        {
          lane: "review",
          cards: [
            card(42, "Invoice export timeout", "review", {
              status_by: "inferred:pr",
              assignees: ["alice"],
              labels: ["bug"],
              iteration: "Sprint 12",
              sessions: 3,
              maybe: 2,
              pull_requests: [88],
              history: [
                { lane: "review", cause: "PR #88 opened by bob", at: 1699990400 },
                { lane: "doing", cause: "branch feat/42-export-timeout", at: 1699890400 },
              ],
            }),
          ],
        },
        { lane: "done", cards: [card(30, "Drop the legacy CSV writer", "done", { state: "closed", status_by: "pin:acct:github.com/lead" })] },
      ],
      unplanned: [
        {
          repository: "repo:github.com/acme/billing",
          sessions: [ses("ses:s:9f2a0b1c2d3e4f50", "Try the new parser", "acct:github.com/alice", "spike/parser")],
        },
      ],
    },
    triage: {
      scope: role === "lead" ? "team" : "own",
      groups: [
        {
          repository: "repo:github.com/acme/billing",
          branch: "fix-export",
          sessions: [
            ses("ses:s:0a", "Export retries", "acct:github.com/alice", "fix-export"),
            ses("ses:s:0b", "Export timeout logs", "acct:github.com/bob", "fix-export"),
          ],
          proposals: [
            {
              card: "card:github.com/acme/billing#42",
              title: "Invoice export timeout",
              share: 0.75,
              score: 2.5,
              reasons: ["same folder crates/billing/src", "title matches export"],
            },
            { card: "card:github.com/acme/billing#51", title: "Move invoices to the new schema", share: 0.25, score: 0.8, reasons: ["same files"] },
          ],
        },
      ],
      topics: [{ label: "invoice csv export", sessions: 4 }],
      concept_proposals: [{ v: 1, id: "019b", label: "Payments", author: "acct:github.com/alice", created: "2026-12-18T10:00:00Z", hash: ROW_HASH }] as ProposalFx[],
      evaluation: null,
    },
    ontology: {
      version: 7,
      lead: role === "lead",
      concepts: [
        {
          slug: "invoice-export",
          label: "Invoice export",
          definition: "How invoices leave",
          status: "active",
          locked: true,
          aliases: ["invoice csv"],
          since: "2026-12-18",
          author: "acct:github.com/lead",
          sessions: 9,
        },
        { slug: "tax", label: "Tax", status: "active", locked: false, aliases: [], since: "2026-12-10", author: "acct:github.com/lead", sessions: 4 },
      ],
      proposals: [{ v: 1, id: "019b", label: "Payments", author: "acct:github.com/alice", created: "2026-12-18T10:00:00Z", hash: ROW_HASH }] as ProposalFx[],
    },
  };
}

export type TeamFixture = ReturnType<typeof teamFixture>;

const BLANK = { path: null, start: null, end: null, session: null as string | null, turn: null, message: null, commit: null };
const OPEN_MAX = 8;

const ref = (id: number, key: string, kind: string, label: string, origin = "det") => ({
  id,
  key,
  kind,
  label,
  display: null,
  origin,
  evidence: BLANK,
  score: 0,
});

/** The twelve files alice published, more than one `open` lists, and her decision. */
const FILES = [
  ref(60, "file:github.com/acme/billing:src/export.rs", "file", "export.rs"),
  ...Array.from({ length: 11 }, (_, i) => ref(100 + i, `file:github.com/acme/billing:src/f${i}.rs`, "file", `f${i}.rs`)),
];
const DECISION = ref(91, "decision:019b-packet/0", "decision", "Retry three times");

/** The fake engine side: what each team command answers (`text`, `data`, error), and what a verb changes. */
export function teamStore(fx: TeamFixture = teamFixture()) {
  const f = structuredClone(fx);
  const sent: string[] = [];
  type Reply = {
    text: string;
    data?: unknown;
    error?: boolean;
    updated?: boolean;
    groups?: { relation: string; outgoing: boolean; nodes: ReturnType<typeof ref>[] }[];
  };
  const cards = () => f.board.lanes.flatMap((l) => l.cards);

  /** `/knowledge open <key>` for the team's keys (null: not a team key, the project store answers). */
  function open(key: string): Reply | null {
    type Fx = { relation: string; outgoing: boolean; nodes: (ReturnType<typeof ref> & { why?: string })[] };
    const opened = (node: ReturnType<typeof ref>, groups: Fx[]) => ({
      groups,
      text: `open ${key}`,
      data: {
        answer: {
          kind: "opened",
          node: {
            ...node,
            level: 1,
            text: "",
            source: "team",
            confidence: 1,
            observed_at: 1700049600,
            first_seen_at: 1698990400,
            added_session: null,
            extra: {},
          },
          parents: [],
          // `open` lists eight of a group and its real total (the engine's cap).
          groups: groups.map((g) => ({ ...g, nodes: g.nodes.slice(0, OPEN_MAX), kind: null, total: g.nodes.length })),
          evidence: [],
          notes: [],
        },
      },
    });
    const repo = ref(10, "repo:github.com/acme/billing", "repository", "acme/billing");
    if (key === "person:github.com/alice")
      return opened(ref(1, key, "person", "Alice"), [
        { relation: "works_on", outgoing: true, nodes: [repo] },
        { relation: "links", outgoing: true, nodes: [ref(42, "card:github.com/acme/billing#42", "card", "Invoice export timeout")] },
        { relation: "touches", outgoing: true, nodes: FILES },
        { relation: "authored", outgoing: true, nodes: [ref(90, "ses:s:0a", "session", "Export retries"), DECISION] },
      ]);
    // What a published session holds (T97-001): its rows' own evidence names the packet, not a session of this machine.
    if (key === "ses:s:0a")
      return opened({ ...ref(80, key, "session", "Export retries"), evidence: { ...BLANK, session: "019b-packet" } }, [
        { relation: "works_on", outgoing: true, nodes: [repo, ref(83, "branch:github.com/acme/billing@fix-export", "branch", "fix-export")] },
        { relation: "links", outgoing: true, nodes: [ref(42, "card:github.com/acme/billing#42", "card", "Invoice export timeout")] },
        { relation: "touches", outgoing: true, nodes: FILES },
        { relation: "supports", outgoing: false, nodes: [DECISION] },
      ]);
    if (key === FILES[0]!.key)
      return opened(FILES[0]!, [
        { relation: "defines", outgoing: true, nodes: [ref(61, "sym:github.com/acme/billing:src/export.rs::export", "symbol", "export")] },
        { relation: "touches", outgoing: false, nodes: [ref(80, "ses:s:0a", "session", "Export retries")] },
      ]);
    if (key === "sym:github.com/acme/billing:src/export.rs::export")
      return opened(ref(61, key, "symbol", "export"), [{ relation: "defines", outgoing: false, nodes: [FILES[0]!] }]);
    if (key === "pr:github.com/acme/billing#88")
      return opened(ref(82, key, "pull_request", "Retry the export"), [
        { relation: "links", outgoing: true, nodes: [ref(42, "card:github.com/acme/billing#42", "card", "Invoice export timeout")] },
        { relation: "in_repository", outgoing: true, nodes: [repo] },
      ]);
    if (key === "acct:github.com/alice")
      return opened(ref(5, key, "account", "alice"), [{ relation: "has_account", outgoing: false, nodes: [ref(1, "person:github.com/alice", "person", "Alice")] }]);
    if (key === "org:github.com/acme") return opened(ref(6, key, "organization", "acme"), []);
    if (key === "branch:github.com/acme/billing@fix-export")
      return opened(ref(83, key, "branch", "fix-export"), [{ relation: "in_repository", outgoing: true, nodes: [repo] }]);
    if (key === "person:github.com/bob") return opened(ref(2, key, "person", "Bob"), [{ relation: "works_on", outgoing: true, nodes: [repo] }]);
    if (key === "person:github.com/lead")
      return opened(ref(3, key, "person", "Lead"), [
        { relation: "authored", outgoing: true, nodes: f.status.directives.map((d, i) => ref(70 + i, d.key, "directive", d.title, "user")) },
      ]);
    if (key === "card:github.com/acme/billing#42")
      return opened(ref(42, key, "card", "Invoice export timeout"), [
        { relation: "links", outgoing: false, nodes: [ref(80, "ses:s:0a", "session", "Export retries"), ref(81, "ses:s:0c", "session", "Export rework")] },
        {
          relation: "links",
          outgoing: false,
          nodes: [
            ref(82, "pr:github.com/acme/billing#88", "pull_request", "Retry the export"),
            ref(83, "branch:github.com/acme/billing@fix-export", "branch", "fix-export"),
          ],
        },
        { relation: "in_repository", outgoing: true, nodes: [repo] },
      ]);
    if (key === "repo:github.com/acme/billing")
      return opened(repo, [
        {
          relation: "in_repository",
          outgoing: false,
          nodes: [ref(83, "branch:github.com/acme/billing@fix-export", "branch", "fix-export"), ...cards().map((c) => ref(c.number, c.key, "card", c.title))],
        },
        {
          relation: "works_on",
          outgoing: false,
          nodes: [ref(1, "person:github.com/alice", "person", "Alice"), ref(2, "person:github.com/bob", "person", "Bob")],
        },
      ]);
    if (key === "concept:invoice-export")
      return opened(ref(98, key, "concept", "Invoice export"), [
        { relation: "about", outgoing: false, nodes: [{ ...ref(42, "card:github.com/acme/billing#42", "card", "Invoice export timeout"), why: 'its title says "Invoice export"' }] },
      ]);
    if (/^(person|card|repo|concept|directive):/.test(key))
      return opened(ref(99, key, key.split(":")[0]!.replace("repo", "repository"), key.split(/[:/]/).pop() ?? key), []);
    return null;
  }

  /** `name args` → the reply; null when this store does not answer it. */
  function run(name: string, args: string): Reply | null {
    const a = args.trim();
    if (name === "knowledge") {
      const m = /^more --team (\S+) (\S+)( --in)? --offset (\d+) --limit (\d+)$/.exec(a);
      if (m) {
        const g = open(m[1]!)?.groups?.find((g) => g.relation === m[2] && g.outgoing === !m[3]);
        const from = Number(m[4]);
        const nodes = g?.nodes.slice(from, from + Number(m[5])) ?? [];
        const group = { relation: m[2], outgoing: !m[3], kind: null, total: g?.nodes.length ?? 0, nodes };
        return { text: a, data: { answer: { kind: "more", node: ref(0, m[1]!, "node", m[1]!), group, offset: from, limit: Number(m[5]) } } };
      }
      return a.startsWith("open ") ? open(a.replace(/^open (--team )?/, "").trim()) : null;
    }
    if (!["team", "kanban", "card", "ontology", "directive"].includes(name)) return null;
    sent.push(`/${name}${a ? ` ${a}` : ""}`);
    if (name === "kanban") return { text: "board", data: f.board };
    if (name === "team") {
      if (a === "") return { text: "team billing", data: f.status };
      if (a === "triage") return { text: "triage", data: f.triage };
      if (a === "sync") return { text: "syncing the team…", updated: true };
      if (a === "publish" || a.startsWith("publish ")) {
        const p = f.status.pending_publish.pop();
        if (!p) return { text: "nothing to publish", error: true };
        f.status.packets_published += 1;
        return { text: `published 019b0000 (${p.files} files, ${p.commits} commits)`, updated: true };
      }
      const [verb, ...rest] = a.split(/\s+/);
      const id = rest.join(" ");
      const d = f.status.directives.find((x) => x.key === `directive:${id}`);
      if (verb === "show" && d)
        return { text: `${d.title}\nby ${d.author} from ${d.valid_from}\n\n${id.endsWith("2") ? HOSTILE_BODY : "Wrap errors in billing_error::Error."}` };
      if ((verb === "mute" || verb === "unmute" || verb === "allow") && d) {
        d.state = verb === "mute" ? "muted" : "live";
        return { text: `${verb}d ${id}` };
      }
      if (verb === "triage" && (rest[0] === "confirm" || rest[0] === "none")) {
        const [, repo, branch] = rest;
        const before = f.triage.groups.length;
        f.triage.groups = f.triage.groups.filter((g) => !(g.repository === repo && (g.branch ?? "-") === branch));
        if (f.triage.groups.length === before) return { text: "/team triage: no such group", error: true };
        return { text: rest[0] === "confirm" ? `linked to ${rest[3]}` : "marked no card", updated: true };
      }
      return { text: "usage: /team …", error: true };
    }
    if (name === "card") {
      // `/card unpin <card key>` (T96-004): the lane is the engine's to compute; here, backlog
      const un = /^unpin (card:\S+)$/.exec(a);
      const pinned = un && cards().find((x) => x.key === un[1] && x.status_by.startsWith("pin:"));
      if (pinned) {
        for (const l of f.board.lanes) l.cards = l.cards.filter((x) => x !== pinned);
        pinned.lane = "backlog";
        pinned.status_by = "default";
        f.board.lanes.find((l) => l.lane === "backlog")!.cards.push(pinned);
        return { text: `unpinned ${pinned.key}: pushed`, updated: true };
      }
      // `/card pin <n|card key> <lane>` (TK4's command takes both; the place sends the key, TK6)
      const m = /^pin (#?\d+|card:\S+) (backlog|next|doing|review|done)$/.exec(a);
      if (!m) return { text: "usage: /card …", error: true };
      if (f.status.role !== "lead" && f.status.role !== "member") return { text: "a reader pins nothing", error: true };
      const c = cards().find((x) => (m[1]!.startsWith("card:") ? x.key === m[1] : x.number === Number(m[1]!.replace("#", ""))));
      if (!c) return { text: `no card #${m[1]}`, error: true };
      for (const l of f.board.lanes) l.cards = l.cards.filter((x) => x !== c);
      c.lane = m[2]!;
      c.status_by = `pin:${f.status.account}`;
      f.board.lanes.find((l) => l.lane === m[2])!.cards.push(c);
      return { text: `pinned ${c.key} to ${m[2]}: pushed`, updated: true };
    }
    if (name === "directive") {
      const m = /^new (.+?) \| ([\s\S]+?)( --team)?( --important)?$/.exec(a);
      if (!m) return { text: "usage: /directive new <title> | <body> [--team] [--important]", error: true };
      if (f.status.role !== "lead") return { text: "only a lead writes directives", error: true };
      f.status.directives.push({
        key: `directive:019b2c4e-5a00-7000-8000-0000000000${f.status.directives.length + 10}`,
        title: m[1]!,
        priority: m[4] ? "important" : "normal",
        author: f.status.account,
        valid_from: "2026-12-18",
        valid_to: null,
        state: "live",
        applies: true,
      });
      return { text: `directive for ${m[3] ? "team" : "repo:github.com/acme/billing"}: pushed`, updated: true };
    }
    // ontology
    if (a === "") return { text: "ontology", data: f.ontology };
    const [verb, ...rest] = a.split(" ");
    const slug = rest[0] ?? "";
    const c = f.ontology.concepts.find((x) => x.slug === slug);
    if (verb !== "propose" && !f.ontology.lead) return { text: "only a lead edits the vocabulary", error: true };
    if ((verb === "lock" || verb === "unlock") && c) c.locked = verb === "lock";
    else if (verb === "retire" && c) c.status = "retired";
    else if (verb === "restore" && c) c.status = "active";
    else if (verb === "rename" && c) c.label = rest.slice(1).join(" ");
    else if (verb === "unalias" && c) c.aliases = c.aliases.filter((x) => x !== rest.slice(1).join(" "));
    else if (verb === "reject") f.ontology.proposals = f.ontology.proposals.filter((p) => p.id !== slug);
    else if (verb === "new" || verb === "approve" || verb === "propose" || verb === "accept") {
      // `accept <id>` (the engine's): the proposal's topic, else its label, becomes a concept; the proposal is consumed.
      // T44-013: `accept <id> <hash>`; the engine refuses a proposal its row did not show.
      const p = verb === "accept" ? f.ontology.proposals.find((x) => x.id === slug && (rest[1] === undefined || x.hash === rest[1])) : undefined;
      if (verb === "accept" && !p) return { text: `no proposal ${slug} as shown`, error: true };
      if (p) f.ontology.proposals = f.ontology.proposals.filter((x) => x !== p);
      const [label] = p ? [p.topic ?? p.label] : rest.join(" ").split(" -- ");
      if (verb === "propose")
        f.ontology.proposals.push({
          v: 1,
          id: `p${f.ontology.proposals.length + 1}`,
          label: label!,
          author: f.status.account,
          created: "2026-12-18T11:00:00Z",
          hash: ROW_HASH,
        });
      else
        f.ontology.concepts.push({
          slug: label!.toLowerCase().replace(/\s+/g, "-"),
          label: label!,
          status: "active",
          locked: false,
          aliases: [],
          since: "2026-12-18",
          author: f.status.account,
          sessions: 0,
        });
    } else return { text: "usage: /ontology …", error: true };
    return { text: `${verb}: pushed`, updated: true };
  }

  return { state: f, sent, run };
}

/** The catalog rows of the team commands (the engine's; TK4). */
export const TEAM_COMMANDS = ["team", "kanban", "card", "ontology", "directive"];
