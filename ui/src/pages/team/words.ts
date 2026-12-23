// The Team place before there is a team (V0.3.1 §12, TS2): every word the start page shows, in one place, as the
// mock docs/design/ui-mock-3/team-start.html has it (the owner has not reviewed the mock yet: a change of copy is a
// change here), and the command text the page sends. Values passed in are already `visible` text.
import type { StepPlace, TeamStart, Verb } from "./data";

/** `github.com/acme/billing` → `acme/billing`. */
export const slugOf = (repository: string) => repository.replace(/^[a-z]+:\/\//i, "").split("/").slice(1).join("/").replace(/\.git$/, "");
/** `https://github.com/acme/x` → `github.com`. */
export const hostOf = (address: string) => address.replace(/^[a-z]+:\/\//i, "").split("/")[0] ?? address;
/** `acct:github.com/alice` → `github.com/alice`. */
export const accountWords = (account: string) => account.replace(/^acct:/, "");
const day = (iso: string) => {
  const d = new Date(`${iso}T12:00:00Z`);
  return Number.isNaN(d.getTime()) ? iso : d.toLocaleDateString("en-GB", { day: "numeric", month: "short", year: "numeric", timeZone: "UTC" });
};
const count = (n: number, one: string, many: string) => `${n.toLocaleString("en")} ${n === 1 ? one : many}`;

export const W = {
  what: "A team shares what its members' sessions worked on, not what was said in them: which repository, branch, files and commits a session touched, and the card it was about. It travels through one git repository on your forge, signed; there is no Haecceity server. Your prompts, the agent's answers, tool output and file contents never leave this machine.",
  reading: "Reading the team…",
  unreadable: "/team did not answer in a form this page reads.",
  joinLink: "Invited to a team? Join it",
  back: "Back",
  backTeam: "Team",
  backJoin: "Join a team",
  backPlan: "The plan",

  noRepository: { title: "A team follows work in a git repository", body: (project: string) => `This folder, ${project}, is not in one, so there is no repository to start a team for.` },
  noRemote: {
    title: "This repository has no remote",
    body: "Without a remote a team cannot tell which repository this is. Add the one your team pushes to, then open Team again:",
    command: "git remote add origin <address>",
    copy: "Copy the command",
  },
  unsupported: {
    title: (host: string) => `Teams do not work on ${host}`,
    body: (host: string) => `Teams work on GitHub and on your own Gitea. This repository is on ${host}.`,
    gitea: (host: string) => `If ${host} is a Gitea, it needs an entry in your config first (`,
    giteaLink: "On your own Gitea",
    giteaEnd: ").",
    docs: "https://github.com/rpribau/Haecceity/blob/main/docs/TEAM.md#on-your-own-gitea",
  },
  enterprise: { title: "GitHub Enterprise is not supported for teams", body: (host: string) => `This repository is on ${host}. Teams on GitHub Enterprise are not supported in 0.3.1; github.com and your own Gitea are.` },

  facts: { repository: "Repository", forge: "Forge", signed: "Signed in", signedAs: "Signed in as", notYet: "not yet", teamRepository: "Team repository", you: "You" },
  forgeName: (s: TeamStart) => (s.kind === "gitea" ? `Gitea at ${s.host ?? ""}` : "GitHub"),
  tokenIn: (name: string) => `a token in $${name}`,

  startTitle: (slug: string) => `Start a team for ${slug}`,
  signIn: { title: (host: string) => `Sign in to ${host} first`, body: "The team's files go to the forge as you. Sign in once, in a terminal:", copy: "Copy the sign-in command", again: "Check again", fine: "Check again reads this machine's sign-ins; it sends nothing." },
  ready: {
    where: "Where the team's files go",
    help: (host: string, slug: string) => `An empty repository on ${host}, beside ${slug}. Make it first on `,
    newPage: (gitea: boolean) => (gitea ? "Gitea's page for a new repository" : "GitHub's page for a new repository"),
    helpEnd: " (private is the usual choice). Look asks the forge about it; nothing is written until you confirm.",
    look: "Look at this repository",
  },
  configured: {
    title: "Join the team your config names",
    lede: (address: string, file: string) => `Your config names the team ${address} (${file}), and this machine has not joined it yet.`,
    look: "Look at this team",
    another: "Start another team instead",
    anotherSaid: "One team per person: starting another replaces team.repository (the plan says so).",
    fine: (host: string) => `Look asks ${host} about the repository; nothing is written.`,
  },

  join: {
    title: "Join a team",
    lede: "Your lead sends you the team repository's address. Joining copies it to this machine, makes a key for signing your team files, and adds one file about you to it. Nothing is sent until you choose Look, and nothing is written until you confirm.",
    signIn: (host: string) => `Sign in to ${host} first. `,
    signInWhy: "Joining pushes one file as you.",
    key: "Your lead's key fingerprint (optional)",
    keyHelp: "If your lead read you a fingerprint, type it: on Gitea, or when GitHub does not vouch for your lead's key, it is how this machine trusts it. Without it, Review asks you once.",
    placeholder: (host: string) => `https://${host}/<owner>/team-knowledge`,
    needAddress: "Type the address your lead sent you.",
    look: "Look at this team",
  },
  badAddress: "An address has no spaces and does not start with -.",
  badKey: "A fingerprint starts with SHA256: and has no spaces.",

  people: {
    title: "People in this repository ",
    chip: "from this clone's history",
    summary: (people: number, commits: number) => `${count(people, "person", "people")} in ${count(commits, "commit", "commits")} on this machine, by the name git has for them. They are not members: starting a team invites no one.`,
    more: (n: number) => `${count(n, "more name", "more names")} in the history are not listed.`,
    capped: "Only the newest 20,000 commits were read.",
    shallow: "This clone is shallow: only its own commits are counted.",
    none: "This repository has no commits yet, so nobody is listed.",
    row: (commits: number, last: string) => `${count(commits, "commit", "commits")} · last ${day(last)}`,
    showAll: (n: number) => `Show all ${n}`,
    showFewer: "Show fewer",
    ask: (forge: string) => `Ask ${forge} who can push here`,
    asking: "Asking…",
    askFine: (host: string, slug: string, as: string) => `Asks ${host} for the collaborators of ${slug}${as ? `, as ${as}` : ""}. Nothing else is sent.`,
    onForge: (forge: string) => `On ${forge} `,
    fromHost: (host: string) => `from ${host}`,
    collaborator: "collaborator",
    forgeMore: "The forge has more; it lists the first 200.",
    forgeFine: (host: string) => `Listed by ${host} just now. A login here and a name in the history are not matched to each other.`,
  },

  asking: (host: string, slug: string) => `Asking ${host} about ${slug}…`,
  plan: {
    titleStart: (name: string) => `Start the team ${name}`,
    titleJoin: (name: string) => `Join the team ${name}`,
    lede: "Nothing has been written yet. This is everything it does, in this order.",
    team: "Team repository",
    says: "What the forge says",
    saysEmpty: (role: string) => `empty; you are ${role} there`,
    saysTeam: (role: string) => `holds a team; you have ${role} access`,
    as: "As",
    linked: "Linked to",
    linkedWhat: (repos: string) => `${repos}: its sessions build work records, its issues and pull requests make the board`,
    where: (place: StepPlace, host: string) => ({ machine: "On this machine", forge: `On ${host}`, config: "In your config" })[place],
    notDone: "Not done",
    end: "End of the plan",
    confirm: (verb: Verb) => (verb === "start" ? "Start the team " : "Join the team "),
    working: (verb: Verb, host: string) => (verb === "start" ? `Starting… (pushing to ${host})` : `Joining… (pushing to ${host})`),
    readEnd: "Read the plan to its end",
  },
  found: {
    team: "Team",
    leads: "Leads",
    members: "Members",
    label: "The team, as its roster names it",
    unverified: "Named in the team's roster, not yet verified on this machine: joining checks every signature.",
  },
  blocked: {
    already: (slug: string) => `${slug} already holds a team`,
    alreadyLede: (name: string) => `The team ${name} lives there, and you are not in it.`,
    alreadyBody: "To work with it, join it. To start your own, make another empty repository.",
    join: "Join this team",
    titleStart: (slug: string) => `Cannot start a team in ${slug}`,
    titleJoin: (slug: string) => `Cannot join ${slug}`,
    make: "Make the repository on the forge ",
    nothing: "Nothing was written anywhere.",
  },
  refused: {
    titleStart: "The team was not started",
    titleJoin: "You did not join",
    onHost: (host: string) => `On ${host}`,
    nothing: "nothing was written",
    here: "On this machine",
    stays: "the key and the copy stay; they are used again next time",
    config: "Your config",
    unchanged: "unchanged",
    backTeam: "Back to Team",
    again: "Look again",
    reread: "Read the plan again",
  },
  done: {
    titleStart: (name: string) => `Team ${name} started`,
    titleJoin: (slug: string) => `You joined ${slug}`,
    ledeStart: (repos: string) => `You are its lead. Sessions in ${repos} build work records for it; you are asked before each one is published. New chats open the team; this chat goes on without it.`,
    ledeJoin: "New chats open the team; this chat goes on without it. You are asked before each work record is published.",
    commit: (commit: string, branch: string) => `commit ${commit.slice(0, 12)} on ${branch}`,
    config: "Your config",
    written: (file: string) => `${file}: team.repository`,
    notWritten: "not changed",
    notWrittenNote: "Your config was not changed. ",
    notWrittenWhy: "The team exists on the forge; the first step below is the line to add by hand.",
    next: "What to do next",
    open: "Open the page ",
    copy: "Copy",
    newChat: "New chat ",
  },
};

/** The plan command: `start|join <remote> [--lead-key …] --plan`. */
export function planArgs(verb: Verb, remote: string, leadKey = ""): string {
  return `${verb} ${remote}${leadKey ? ` --lead-key ${leadKey}` : ""} --plan`;
}

/** The confirm command: the same words, `--confirm <hash>` in place of `--plan`. */
export function confirmArgs(verb: Verb, remote: string, leadKey: string, hash: string): string {
  return `${verb} ${remote}${leadKey ? ` --lead-key ${leadKey}` : ""} --confirm ${hash}`;
}

/** What is wrong with a typed address or fingerprint (they are one word of the command each), or null. */
export function addressProblem(remote: string, leadKey: string): string | null {
  if (/\s/.test(remote) || remote.startsWith("-")) return W.badAddress;
  if (leadKey && (!leadKey.startsWith("SHA256:") || /\s/.test(leadKey))) return W.badKey;
  return null;
}
