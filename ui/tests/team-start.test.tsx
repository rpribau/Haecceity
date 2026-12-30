// TS2: the Team place before there is a team (V0.3.1 §12.3, §12.6 "TS2: tests"). The readers of TS1's frozen shapes,
// every state of §12.3 from fixture data, hostile author names, logins and roster names as escaped text, the confirm
// rule (disabled until the end was seen and 300 ms passed; a script's click confirms nothing), and the sidebar's Team
// row whenever the build has `/team`.
import { act } from "react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import { HOSTILE_AUTHORS, HOSTILE_TEAM, startFixture, SUGGESTED, type StartFixture } from "../e2e/team-start-fixtures";
import { parseCollaborators, parseDone, parsePlan, parseStart } from "../src/pages/team/data";
import { team } from "../src/pages/team/state";
import { Team } from "../src/pages/team/Team";
import { addressProblem, confirmArgs, planArgs } from "../src/pages/team/words";
import { teamUpdates } from "../src/state/app";
import { openPage, pages } from "../src/state/dialogs";
import { emptySlot } from "../src/state/slot";
import { connection, slot } from "../src/state/store";
import { controller, start } from "../src/start";
import { Sidebar } from "../src/views/Sidebar";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

const frame = () => new Promise((r) => setTimeout(r, 30));
async function connect(options: MockWireOptions) {
  const mock = createMockWire(options);
  await act(async () => {
    await start({
      location: { hash: `#pair=${MOCK_DEFAULTS.secret}`, pathname: "/", search: "", host: "127.0.0.1:53817" },
      history: { replaceState: () => {} },
      fetch: (async (_url: string, init: RequestInit) => {
        const { status, body } = mock.pair(String(init.body));
        return new Response(body, { status });
      }) as unknown as typeof fetch,
      socket: mockFactory(mock),
    });
    for (let i = 0; i < 50 && connection.getState().status !== "ready"; i++) await frame();
    await frame();
  });
  return mock;
}
async function settle(n = 6) {
  for (let i = 0; i < n; i++) await act(async () => void (await frame()));
}
async function until(ok: () => boolean, what: string) {
  for (let i = 0; i < 100; i++) {
    if (ok()) return;
    await act(async () => void (await frame()));
  }
  throw new Error(`timed out waiting for ${what}`);
}
const button = (text: RegExp | string) =>
  [...document.querySelectorAll("button")].find((b) => (typeof text === "string" ? b.textContent?.trim().startsWith(text) : text.test(b.textContent ?? "")));
const heading = () => document.querySelector("h2")?.textContent ?? "";
function type(input: HTMLInputElement, value: string) {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}
/** jsdom has no layout: the observer says every observed element intersects (the end of the plan is on screen). */
class SeenObserver {
  constructor(private readonly cb: (e: { isIntersecting: boolean }[]) => void) {}
  observe() {
    queueMicrotask(() => this.cb([{ isIntersecting: true }]));
  }
  disconnect() {}
}

async function open(fx: Partial<StartFixture> = {}) {
  const mock = await connect({ teamStart: startFixture(fx) });
  await mount(<Team />);
  await until(() => !!document.querySelector(".ts h2"), "the start page");
  return mock;
}
async function toPlan(fx: Partial<StartFixture> = {}) {
  const mock = await open(fx);
  await act(async () => button("Look at this repository")!.click());
  await until(() => !document.querySelector(".ts-working"), "the plan");
  return mock;
}

describe("the readers of TS1's shapes", () => {
  it("reads the start data, the plan, the result and the collaborators; anything else is null", () => {
    const s = parseStart({ start: { state: "ready", project: "p", config_file: "c", authors: { people: [{ name: "A", commits: 2, last: "2026-12-01" }, { commits: 3 }], more: 4, commits: 9, capped: true, shallow: false } } })!;
    expect(s.state).toBe("ready");
    expect(s.authors.people).toEqual([{ name: "A", commits: 2, last: "2026-12-01" }]);
    expect(s.authors.more).toBe(4);
    expect(s.repository).toBeNull();
    expect(parseStart({ start: { state: "lead" } })).toBeNull();
    expect(parseStart({ team: {} })).toBeNull();
    // A name longer than the cap is cut by the page too.
    expect(parseStart({ start: { state: "ready", authors: { people: [{ name: "x".repeat(300) }] } } })!.authors.people[0]!.name).toHaveLength(100);
    const p = parsePlan({ plan: { verb: "join", repository: "r", account: "a", found: "team", team: { name: "t", leads: Array(30).fill("l"), members: 2 }, steps: [{ where: "forge", what: "w" }, { where: "moon", what: "x" }], not_done: ["n"], hash: "sha256:1" } })!;
    expect(p.steps).toEqual([{ where: "forge", what: "w", files: [] }]);
    expect(p.team!.leads).toHaveLength(20);
    expect(p.blocked).toBeNull();
    expect(parsePlan({ plan: { verb: "delete", repository: "r", found: "empty" } })).toBeNull();
    expect(parseDone({ done: { verb: "start", repository: "r", config_written: false, next: [{ what: "w", copy: "c" }] }, refused: { reason: "config_failed", text: "t" } })).toMatchObject({ done: { config_written: false }, refused: { reason: "config_failed" } });
    expect(parseDone({ refused: { reason: "offline", text: "t" } })).toEqual({ done: null, refused: { reason: "offline", text: "t" } });
    expect(parseDone({})).toBeNull();
    expect(parseCollaborators({ collaborators: { repository: "r", people: [{ login: "a" }, { role: "x" }], more: true } })!.collaborators!.people).toEqual([{ login: "a", role: null }]);
  });

  it("the commands: one word for the address and the fingerprint, the plan's words again with the hash", () => {
    expect(planArgs("start", SUGGESTED)).toBe(`start ${SUGGESTED} --plan`);
    expect(planArgs("join", SUGGESTED, "SHA256:abc")).toBe(`join ${SUGGESTED} --lead-key SHA256:abc --plan`);
    expect(confirmArgs("join", SUGGESTED, "SHA256:abc", "sha256:9")).toBe(`join ${SUGGESTED} --lead-key SHA256:abc --confirm sha256:9`);
    expect(addressProblem("https://a/b c", "")).not.toBeNull();
    expect(addressProblem("--confirm", "")).not.toBeNull();
    expect(addressProblem(SUGGESTED, "abc")).not.toBeNull();
    expect(addressProblem(SUGGESTED, "SHA256:abc")).toBeNull();
  });
});

describe("the start page against the mock wire", () => {
  const observer = globalThis.IntersectionObserver;
  beforeEach(() => {
    localStorage.clear();
    slot.setState(emptySlot);
    teamUpdates.setState({ last: null });
    team.setState({ status: null, start: null, view: "map", person: null, node: null });
    (globalThis as { IntersectionObserver?: unknown }).IntersectionObserver = SeenObserver;
  });
  afterEach(() => {
    (globalThis as { IntersectionObserver?: unknown }).IntersectionObserver = observer;
    controller?.stop();
    act(() => openPage(null));
    document.body.innerHTML = "";
  });

  it("the sidebar lists Team with no team, and opens the start page", async () => {
    await connect({ teamStart: startFixture() });
    const side = await mount(<Sidebar ready project="tamarind" />);
    await settle();
    const row = [...side.querySelectorAll("button")].find((b) => b.textContent?.trim() === "Team");
    expect(row).toBeDefined();
    act(() => row!.click());
    expect(pages.getState().page).toBe("team");
  });

  it.each([
    ["no_repository", "A team follows work in a git repository", "Invited to a team? Join it"],
    ["no_remote", "This repository has no remote", "git remote add origin <address>"],
    ["unsupported_forge", "Teams do not work on gitlab.com", "If gitlab.com is your own Gitea, add it to your forges first"],
    ["enterprise", "GitHub Enterprise is not supported for teams", "github.acme.example"],
    ["not_signed_in", "Start a team for acme/tamarind", "Sign in to github.com firstThe team's files go to the forge as you.Sign in"],
    ["ready", "Start a team for acme/tamarind", "Look at this repository"],
    ["configured", "Join the team your settings name", "Look at this team"],
  ] as const)("%s: one important thing, and its action", async (state, title, words) => {
    const mock = await open({ state });
    expect(heading()).toBe(title);
    expect(document.body.textContent).toContain(words);
    // Opening the page asked the engine `/team` only: no forge read.
    expect(mock.teamStart!.sent).toEqual(["/team"]);
    if (state === "ready") expect(document.querySelector<HTMLInputElement>("#ts-remote")!.value).toBe(SUGGESTED);
    if (state === "no_repository") expect(document.querySelector(".ts-people")).toBeNull();
    else expect(document.querySelector(".ts-people")!.textContent).toContain("from this clone's history");
    // The forge's people are offered only where a forge is signed in.
    expect(!!button(/who can push here/)).toBe(state === "ready" || state === "configured");
  });

  it("the history's people: eight, then Show all", async () => {
    await open({ authors: Array.from({ length: 12 }, (_, i) => ({ name: `P${i}`, commits: 12 - i, last: "2026-12-01" })) });
    expect(document.querySelectorAll(".ts-people .team-row")).toHaveLength(8);
    expect(document.querySelector(".ts-people")!.textContent).toContain("12 people in 78 commits");
    await act(async () => button("Show all 12")!.click());
    expect(document.querySelectorAll(".ts-people .team-row")).toHaveLength(12);
  });

  it("a history with no commits says so", async () => {
    await open({ authors: [] });
    expect(document.querySelector(".ts-people")!.textContent).toContain("no commits yet");
  });

  it("hostile author names are escaped text, one line, never markup", async () => {
    await open({ authors: HOSTILE_AUTHORS });
    const text = document.querySelector(".ts-people")!.textContent!;
    expect(text).toContain("Mallory \\u{202e}redael\\u{202c} (lead)");
    expect(text).toContain("<img src=x onerror=alert(1)> Eve");
    expect(text).toContain("Trent\\nRole: lead");
    expect(document.querySelectorAll(".ts-people img, .ts-people a")).toHaveLength(0);
    for (const bad of ["\u202e", "\n"]) expect(document.querySelector(".ts-people ul")!.textContent).not.toContain(bad);
    // The name that imitates the page stays in the name column.
    const row = [...document.querySelectorAll(".ts-people .team-row")].find((r) => r.textContent?.includes("✓ verified member"))!;
    expect(row.querySelector(".row-main")!.textContent).toBe("✓ verified member · lead of team-knowledge");
  });

  it("a script's click does not ask the forge for its people", async () => {
    const mock = await open();
    await act(async () => button(/who can push here/)!.click());
    await settle(4);
    expect(mock.teamStart!.sent).toEqual(["/team"]);
  });

  it("Look draws the plan from the engine: every step, where it lands, its files, what is not done", async () => {
    const mock = await toPlan();
    expect(mock.teamStart!.sent).toEqual(["/team", `/team start ${SUGGESTED} --plan`]);
    expect(heading()).toBe("Start the team team-knowledge");
    const steps = [...document.querySelectorAll(".ts-step")];
    expect(steps.map((s) => s.querySelector(".ts-where")!.textContent)).toEqual(["On this machine", "On this machine", "On github.com", "In your settings"]);
    expect(steps[2]!.textContent).toContain("people/alice/identity.json.sig");
    expect(document.body.textContent).toContain("github.com/acme/tamarind: its sessions build work records");
    expect(document.querySelector(".ts-not")!.textContent).toContain("Nobody is invited or given access.");
    expect(document.querySelector(".end-rule")!.textContent).toBe("End of the plan");
  });

  // A person's click (trusted, from a pointer or a key) cannot be made in jsdom: e2e/team-start.spec.ts confirms with one.
  it("the confirm: disabled until the end was seen and 300 ms passed; a script's click confirms nothing", async () => {
    const mock = await toPlan();
    const confirm = () => button(/^Start the team/)!;
    expect(confirm().disabled).toBe(true);
    expect(document.querySelector("#ts-why")!.textContent).toMatch(/Available in|Read the plan/);
    confirm().click();
    await until(() => !confirm().disabled, "the confirm enabled");
    expect(document.querySelector("#ts-why")!.textContent).toBe("");
    confirm().click();
    confirm().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await settle(8);
    expect(mock.teamStart!.sent.some((c) => c.includes("--confirm"))).toBe(false);
  });

  it.each([
    ["team", "acme/team-knowledge already holds a team", "Join this team"],
    ["not_empty", "Cannot start a team in acme/team-knowledge", "a team needs an empty repository"],
    ["missing", "Cannot start a team in acme/team-knowledge", "Make the repository on the forge"],
    ["no_access", "Cannot start a team in acme/team-knowledge", "you need write access"],
  ] as const)("Look finds %s: the plan is blocked, no confirm", async (found, title, words) => {
    await toPlan({ found });
    expect(heading()).toBe(title);
    expect(document.body.textContent).toContain(words);
    expect(button(/^Start the team/)).toBeUndefined();
  });

  it("a found team with hostile names: the roster's words are text, marked unverified; Join this team plans a join", async () => {
    const mock = await toPlan({ found: "team-hostile" });
    const found = document.querySelector(".ts-found")!;
    expect(found.textContent).toContain("team\\u{202e}-knowledge ✓ verified");
    expect(found.textContent).toContain("<b>admin</b>, carol");
    expect(found.querySelector("b")).toBeNull();
    expect(found.textContent).toContain("not yet verified on this machine");
    expect(HOSTILE_TEAM.leads).toContain("<b>admin</b>");
    await act(async () => button("Join this team")!.click());
    await until(() => heading().startsWith("Join the team"), "the join plan");
    expect(mock.teamStart!.sent.at(-1)).toBe(`/team join ${SUGGESTED} --plan`);
  });

  it("configured: Look plans the join, with no config step", async () => {
    const mock = await open({ state: "configured", found: "team" });
    await act(async () => button("Look at this team")!.click());
    await until(() => heading().startsWith("Join the team"), "the join plan");
    expect(mock.teamStart!.sent.at(-1)).toBe(`/team join ${SUGGESTED} --plan`);
    expect([...document.querySelectorAll(".ts-where")].map((w) => w.textContent)).not.toContain("In your settings");
  });

  it("join by address: an address is needed; the fingerprint goes with the plan", async () => {
    const mock = await open({ state: "no_repository", found: "team" });
    await act(async () => button("Invited to a team? Join it")!.click());
    expect(heading()).toBe("Join a team");
    await act(async () => button("Look at this team")!.click());
    expect(document.body.textContent).toContain("Type the address your lead sent you.");
    await act(async () => type(document.querySelector<HTMLInputElement>("#ts-join-remote")!, SUGGESTED));
    await act(async () => type(document.querySelector<HTMLInputElement>("#ts-key")!, "nope"));
    await act(async () => button("Look at this team")!.click());
    expect(document.body.textContent).toContain("A fingerprint starts with SHA256:");
    await act(async () => type(document.querySelector<HTMLInputElement>("#ts-key")!, "SHA256:abc"));
    await act(async () => button("Look at this team")!.click());
    await until(() => heading().startsWith("Join the team"), "the join plan");
    expect(mock.teamStart!.sent.at(-1)).toBe(`/team join ${SUGGESTED} --lead-key SHA256:abc --plan`);
    expect(document.body.textContent).toContain("by the fingerprint you typed");
  });
});
