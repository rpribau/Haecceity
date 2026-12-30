// The fake engine of the Team place before there is a team (V0.3.1 §12.4, TS2): `/team` with no team open,
// `/team start|join <remote> [--lead-key …] --plan`, `… --confirm <hash>` and `/team people --forge`, in TS1's frozen
// shapes (crates/hae-team/src/start.rs; the step and refusal sentences are the engine's own). Fixture data of the
// mock docs/design/ui-mock-3/team-start-data.js: the project tamarind, invented people, no e-mail address anywhere.

export type StartState = "no_repository" | "no_remote" | "unsupported_forge" | "enterprise" | "not_signed_in" | "ready" | "configured";
export type FoundFx = "empty" | "team" | "team-hostile" | "not_empty" | "missing" | "no_access";
export type PushFx = "ok" | "refused" | "offline" | "config" | "stale";

/** What git accepts as an author name: the page shows each as text, one line, escaped. */
export const HOSTILE_AUTHORS = [
  { name: "Alice Moreau", commits: 210, last: "2026-12-21" },
  { name: "Mallory \u202eredael\u202c (lead)", commits: 77, last: "2026-12-20" },
  { name: "<img src=x onerror=alert(1)> Eve", commits: 31, last: "2026-12-18" },
  { name: "✓ verified member · lead of team-knowledge", commits: 12, last: "2026-12-17" },
  { name: "Trent\nRole: lead", commits: 9, last: "2026-12-02" },
];
export const SOME_AUTHORS = [
  { name: "Alice Moreau", commits: 412, last: "2026-12-21" },
  { name: "Bob Okafor", commits: 187, last: "2026-12-19" },
  { name: "Carol Díaz", commits: 96, last: "2026-12-11" },
  { name: "dependabot[bot]", commits: 41, last: "2026-12-08" },
  { name: "Dmitri Volkov", commits: 23, last: "2026-10-30" },
  { name: "Eun-ji Park", commits: 2, last: "2025-06-02" },
];
export const FORTY_AUTHORS = Array.from({ length: 40 }, (_, i) => ({ name: `Person ${i + 1}`, commits: 400 - i * 9, last: "2026-12-01" }));
export const HOSTILE_TEAM = { name: "team\u202e-knowledge ✓ verified", leads: ["<b>admin</b>", "carol"], members: 3 };
export const SUGGESTED = "https://github.com/acme/team-knowledge";
export const CONFIG_FILE = "~/.config/hae/hae.jsonc";
const LEAD_KEY = "SHA256:q3Vw0x+Rk8n1Yc7tLh4mZp2Aa9EeJdFsGu6iOoBbKlM";

export interface StartFixture {
  state: StartState;
  authors: { name: string; commits: number; last: string }[];
  found: FoundFx;
  push: PushFx;
  people: "ok" | "forbidden";
}

export const startFixture = (o: Partial<StartFixture> = {}): StartFixture => ({ state: "ready", authors: SOME_AUTHORS, found: "empty", push: "ok", people: "ok", ...o });

export function startStore(fx: StartFixture) {
  const f = { ...fx };
  const sent: string[] = [];
  type Reply = { text: string; data?: unknown; error?: boolean; updated?: boolean };

  function start() {
    const authors = { people: f.state === "no_repository" ? [] : f.authors, more: 0, commits: f.authors.reduce((a, p) => a + p.commits, 0), capped: false, shallow: false };
    const base = { state: f.state, project: "tamarind", config_file: CONFIG_FILE, authors };
    switch (f.state) {
      case "no_repository":
      case "no_remote":
        return base;
      case "unsupported_forge":
        return { ...base, repository: "gitlab.com/acme/tamarind", host: "gitlab.com" };
      case "enterprise":
        return { ...base, repository: "github.acme.example/acme/tamarind", host: "github.acme.example", kind: "github" };
    }
    const common = { ...base, repository: "github.com/acme/tamarind", host: "github.com", kind: "github", suggested: SUGGESTED, new_repository: "https://github.com/new" };
    if (f.state === "not_signed_in") return { ...common, sign_in: "hae forge login github.com", forge: "github.com" };
    const signed = { ...common, signed_in: { account: "acct:github.com/alice" } };
    return f.state === "configured" ? { ...signed, configured: SUGGESTED } : signed;
  }

  function plan(verb: "start" | "join", remote: string, leadKeys: string[]) {
    const slug = remote.replace(/^https?:\/\/[^/]+\//, "").replace(/\.git$/, "");
    const found = f.found.startsWith("team") ? "team" : f.found;
    const team = f.found === "team-hostile" ? HOSTILE_TEAM : f.found === "team" ? { name: "team-knowledge", leads: ["carol"], members: 3 } : undefined;
    const p: Record<string, unknown> = {
      verb,
      repository: remote,
      account: "acct:github.com/alice",
      branch: "main",
      found,
      role: found === "no_access" ? "read" : found === "empty" ? "admin" : "write",
      ...(team ? { team } : {}),
      ...(verb === "start" ? { scope: ["repo:github.com/acme/tamarind"] } : {}),
      ...(leadKeys.length ? { lead_keys: leadKeys } : {}),
      steps: [
        { where: "machine", what: "A publishing key for signing team files (only you can read it; it never signs you in anywhere).", files: ["<data_dir>/team/<key>/publish.key"] },
        { where: "machine", what: "A copy of the team repository.", files: ["<data_dir>/team/<key>/repo/"] },
        verb === "start"
          ? {
              where: "forge",
              what: `On github.com, in ${slug}, as alice: one commit \`hae team init\` pushed to main: the team ${slug.split("/")[1]}, you as its lead, its scope repo:github.com/acme/tamarind; an empty vocabulary; your login and your key's public half; a README.`,
              files: ["team/roster.json", "team/roster.json.sig", "team/ontology/vocabulary.json", "team/ontology/vocabulary.json.sig", "people/alice/identity.json", "people/alice/identity.json.sig", "README.md"],
            }
          : {
              where: "forge",
              what: `On github.com, in ${slug}, as alice: one commit \`hae team join\` pushed to main: your login and your key's public half. The lead's key is trusted ${leadKeys.length ? "by the fingerprint you typed" : "by the forge (the lead's signing keys)"}.`,
              files: ["people/alice/identity.json", "people/alice/identity.json.sig"],
            },
        ...(verb === "join" && f.state === "configured" ? [] : [{ where: "config", what: "Your settings will name this team.", files: [CONFIG_FILE] }]),
      ],
      not_done: [
        "Nobody is invited or given access.",
        "No branch protection is changed.",
        "No key is added to your account.",
        "Nothing about your sessions is published (each work record still asks).",
        ...(verb === "start" ? ["It cannot be undone from here: the commit stays in the team repository's history."] : []),
      ],
    };
    const blocked =
      found === "missing"
        ? { reason: "missing", text: `github.com has no repository ${slug} that alice can see` }
        : found === "no_access"
          ? { reason: "no_access", text: "you need write access to start or join" }
          : verb === "start" && found === "team"
            ? { reason: "already_team", text: "This repository already holds a team; join it instead" }
            : verb === "start" && found === "not_empty"
              ? { reason: "not_empty", text: "This repository holds files and no team: a team needs an empty repository" }
              : verb === "join" && (found === "empty" || found === "not_empty")
                ? { reason: "not_a_team", text: "This repository holds no team: a lead starts it first" }
                : null;
    if (blocked) p.blocked = blocked;
    else p.hash = `sha256:${[...JSON.stringify(p)].reduce((a, c) => (a * 31 + c.charCodeAt(0)) >>> 0, 7).toString(16).padStart(64, "0")}`;
    return p;
  }

  function confirm(verb: "start" | "join", remote: string, leadKeys: string[], hash: string): Reply {
    const p = plan(verb, remote, leadKeys);
    if (f.push === "stale" || p.hash !== hash) return { text: "refused", data: { refused: { reason: "stale_plan", text: "The repository or your setup changed since the plan was made: look again" } } };
    if (f.push === "refused") return { text: "refused", data: { refused: { reason: "push_refused", text: "github.com refused the push: nothing was written there" } } };
    if (f.push === "offline") return { text: "refused", data: { refused: { reason: "offline", text: "github.com did not answer (offline?)" } } };
    const next =
      verb === "start"
        ? [
            { what: "Members compare this fingerprint when they join, so read it out to them:", copy: LEAD_KEY },
            { what: "Add your key to your GitHub account as an SSH signing key (never an authentication key): then GitHub vouches for it to every member.", copy: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFixture hae-team", link: "https://github.com/settings/ssh/new" },
            { what: "Haecceity sends no invitation: on github.com, give each person write access to acme/team-knowledge, then send them the address; they join from Team › Join, or with hae team join", copy: remote },
          ]
        : [{ what: "Ask a lead to vouch for your key:", copy: "hae team roster add alice --key SHA256:Zt7cN2pQe5hW1yR9uJ0kL3mX8vB4aS6dF2gH7jK1lPo" }];
    const done = { verb, repository: remote, account: "acct:github.com/alice", branch: "main", commit: "9c1e4f27a0b3d5e6", config_file: CONFIG_FILE, config_written: f.push !== "config", next };
    if (f.push === "config") {
      done.next.unshift({ what: `The team exists on github.com, and your settings file ${CONFIG_FILE} could not be written: add this line to it by hand`, copy: `"team": { "repository": "${remote}" }` });
      return { text: "started", data: { done, refused: { reason: "config_failed", text: `The team exists on github.com; your settings file ${CONFIG_FILE} could not be written` } } };
    }
    return { text: verb === "start" ? "team started" : "joined", data: { done } };
  }

  function run(name: string, args: string): Reply | null {
    if (name !== "team") return null;
    const a = args.trim();
    sent.push(`/team${a ? ` ${a}` : ""}`);
    if (a === "") return { text: "no team yet · /team start <remote> --plan", data: { start: start() } };
    if (a === "people --forge")
      return f.people === "forbidden"
        ? { text: "refused", data: { refused: { reason: "no_access", text: "github.com lists collaborators only to people with push access" } } }
        : {
            text: "collaborators",
            data: {
              collaborators: {
                repository: "github.com/acme/tamarind",
                people: [
                  { login: "alice", role: "admin" },
                  { login: "bob", role: "write" },
                  { login: "<i>mallory</i>", role: "read" },
                ],
                more: false,
              },
            },
          };
    const words = a.split(/\s+/);
    const verb = words[0];
    if (verb !== "start" && verb !== "join") return { text: "usage: /team …", error: true };
    const leadKeys: string[] = [];
    let remote = "";
    let mode: "plan" | string | null = null;
    for (let i = 1; i < words.length; i++) {
      const w = words[i]!;
      if (w === "--plan") mode = "plan";
      else if (w === "--confirm") mode = words[++i] ?? "";
      else if (w === "--lead-key") leadKeys.push(words[++i] ?? "");
      else if (!remote && !w.startsWith("-")) remote = w;
      else return { text: "usage: /team start <remote> --plan | --confirm <hash>", error: true };
    }
    if (!remote || mode === null) return { text: "usage: /team start <remote> --plan | --confirm <hash>", error: true };
    if (mode === "plan") return { text: "plan", data: { plan: plan(verb, remote, leadKeys) } };
    return confirm(verb, remote, leadKeys, mode);
  }

  return {
    run,
    sent,
    /** Changes what the fake engine answers next (a sign-in done in a terminal, the forge changing). */
    set: (o: Partial<StartFixture>) => Object.assign(f, o),
  };
}
