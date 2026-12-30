// TK6: the Team place against the real binary (KNOWLEDGE-CORE-2 §12 row "Real binary"). A bare `file://` team
// repository, the fake GitHub as a process (`hae-fake-forge`, the Rust fixture; `HAE_FORGE_TEST_URL`), the
// scripted provider, and two homes: the lead `bob` (the CLI) and the member `alice` (`hae serve`, this page).
// The lead's directive reaches alice's next request; her session on `feat/4-…` ends with a new chat and its work
// record is published from the Team place; the board mirrors the forge (card #4 in Review: PR #5 resolves it); the
// lead sees the record; PR #5 merges on the fake forge and **Sync now** moves #4 to Done. No real host or model.
import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import { pathToFileURL } from "node:url";
import { AxeBuilder } from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { answer, calls } from "./mock-provider";
import { backToChat, BIN, expect, pair, runBinary, send, Serve, setMode, test, transcript } from "./real-harness";

const FORGE_BIN = join(dirname(BIN), "hae-fake-forge");
const ALICE_TOKEN = "gho_alice_token";
const BOB_TOKEN = "gho_bob_token";

function git(cwd: string, ...args: string[]): string {
  return execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", ...args], {
    cwd,
    env: { PATH: process.env.PATH ?? "/usr/bin:/bin", HOME: cwd },
    encoding: "utf8",
  });
}

/** The fake GitHub (or, with `--gitea`, the fake Gitea): its URL, and one command at a time on its stdin. */
class FakeForge {
  url = "";
  private proc: ChildProcess | null = null;
  private lines: AsyncIterator<string> | null = null;
  async start(...args: string[]): Promise<this> {
    this.proc = spawn(FORGE_BIN, args, { stdio: ["pipe", "pipe", "inherit"] });
    this.lines = createInterface({ input: this.proc.stdout! })[Symbol.asyncIterator]();
    this.url = (await this.lines.next()).value as string;
    return this;
  }
  async say(line: string): Promise<void> {
    this.proc!.stdin!.write(`${line}\n`);
    expect((await this.lines!.next()).value).toBe("ok");
  }
  stop(): void {
    this.proc?.kill();
  }
}

const tab = (page: Page, name: string) => page.getByRole("tab", { name: new RegExp(`^${name}`) });
const lane = (page: Page, name: string) => page.getByRole("region", { name: new RegExp(`^${name}`) });
const card = (page: Page, key: string) => page.locator(`.tcard[data-key="${key}"]`);
const CARD4 = "card:github.com/acme/billing#4";

test("a team for real: the lead's directive in the next request, a record published, the board moving with the forge", async ({ page, provider }) => {
  test.setTimeout(120_000);
  const root = mkdtempSync(join(tmpdir(), "hae-team-e2e-"));
  const forge = await new FakeForge().start();
  const bare = join(root, "team.git");
  mkdirSync(bare);
  git(bare, "init", "--bare", "-q", "-b", "main");
  const url = `file://${bare}`;
  const team = {
    team: { repository: url },
    forge: { "github.com": { token_env: "E2E_FORGE_PAT" } },
  };
  // alice's project: a repository of acme/billing on a branch named for issue #4
  const project = join(root, "billing");
  mkdirSync(project);
  git(project, "init", "-q", "-b", "main");
  git(project, "remote", "add", "origin", "https://github.com/acme/billing.git");
  writeFileSync(join(project, "README.md"), "billing\n");
  git(project, "add", ".");
  git(project, "commit", "-q", "-m", "start");
  git(project, "checkout", "-q", "-b", "feat/4-retry-webhooks");

  const bob = new Serve(provider, { noGit: true, config: team, env: { HAE_FORGE_TEST_URL: forge.url, E2E_FORGE_PAT: BOB_TOKEN } });
  const alice = new Serve(provider, { cwd: project, config: team, env: { HAE_FORGE_TEST_URL: forge.url, E2E_FORGE_PAT: ALICE_TOKEN } });
  const as = async (who: Serve, ...args: string[]) => {
    const run = await runBinary(["team", ...args], { cwd: who.project, env: who.env() });
    expect(run.code, `${args.join(" ")}: ${run.stdout}${run.stderr}`).toBe(0);
    for (const t of [ALICE_TOKEN, BOB_TOKEN]) expect(run.stdout + run.stderr).not.toContain(t);
    return run.stdout;
  };
  try {
    // ---- the lead: init, scope, a directive; the lead key on the forge
    const init = await as(bob, "init", url, "--as", "github.com/bob");
    await as(bob, "roster", "scope", "add", "repo:github.com/acme/billing");
    const pub = /ssh-ed25519 \S+/.exec(init);
    expect(pub, init).not.toBeNull();
    await forge.say(`key bob ${pub![0]}`);
    await as(bob, "directive", "new", "--title", "Retries use the shared backoff helper", "--body", "Call backoff::delay; never sleep in a loop.", "--important");
    // ---- the member joins with the lead key `init` printed (T48-002: a `file://` team repository has no forge role
    // to anchor the first lead, and the forge lists every member's key), the lead vouches her key
    const leadKey = /your lead key: (SHA256:\S+)/.exec(init);
    expect(leadKey, init).not.toBeNull();
    const joined = await as(alice, "join", url, "--as", "github.com/alice", "--name", "Alice", "--lead-key", leadKey![1]!);
    const fp = /your publishing key \((SHA256:[^)]+)\)/.exec(joined)![1]!;
    await as(bob, "roster", "add", "alice", "--key", fp);

    await alice.start();
    await pair(page, alice);
    // the engine's start sync (a turn that starts during a sync sees the state before it, §5.5)
    await send(page, "/team");
    await expect(page.locator(".team-meta").nth(1)).toContainText("Synced", { timeout: 30_000 });
    await expect(page.locator(".team-name")).toHaveText("team");
    await backToChat(page);
    await setMode(page, "accept edits");
    provider.push(
      calls(["w1", "write", { filePath: join(project, "src/backoff.rs"), content: "pub fn delay() {}\n" }]),
      answer("Retries now use the backoff helper."),
    );
    await send(page, "make the webhook retries use the backoff helper");
    await expect(transcript(page)).toContainText("Retries now use the backoff helper.");
    // the lead's directive was in this turn's system prompt, titles only
    const system = JSON.stringify((provider.requests[0] as { messages: { content: string }[] }).messages[0]!.content);
    expect(system).toContain("<team_directives");
    expect(system).toContain("Retries use the shared backoff helper");
    expect(system).not.toContain("never sleep in a loop");

    // ---- a new chat ends the session; the Team place offers its record. The answer shows before the turn ends, and a
    // command typed meanwhile is refused ("A command waits until the turn ends"): wait for the end (T132-001)
    await expect(page.getByRole("button", { name: "Stop" })).toHaveCount(0);
    await send(page, "/new");
    await send(page, "/team");
    await expect(page.getByRole("main", { name: "Team" })).toBeVisible();
    await expect(page.locator(".team-meta").first()).toContainText("alice");
    await expect(page.locator(".team-notes")).toContainText("1 session waits", { timeout: 30_000 });
    await page.getByRole("button", { name: "Publish it" }).click();
    await expect(page.locator(".team-notes")).toHaveCount(0);

    // ---- the board mirrors the forge: #4 has an open pull request (#5 resolves it)
    await tab(page, "Board").click();
    await expect(card(page, CARD4)).toBeVisible();
    await expect(lane(page, "Review").locator(`.tcard[data-key="${CARD4}"]`)).toBeVisible();

    // ---- TKL: a session on a branch that names no card; the proposer asks at the work line, Enter links it
    await page.getByRole("button", { name: "Sync now" }).click();
    await expect(page.locator(".team-meta").nth(1)).toContainText("Synced", { timeout: 30_000 });
    git(project, "checkout", "-q", "-b", "chore-webhooks");
    // the chat the first /new opened has had no turn yet: this is the new session
    await backToChat(page);
    await setMode(page, "accept edits");
    provider.push(
      calls(["w2", "write", { filePath: join(project, "src/backoff.rs"), content: "pub fn delay() {}\npub fn jitter() {}\n" }]),
      answer("Tuned."),
    );
    await send(page, "tune the retry delay");
    await expect(transcript(page)).toContainText("Tuned.");
    const question = transcript(page).locator("section.ask-card");
    await expect(question.getByRole("heading", { name: /^On card #4 / })).toBeVisible({ timeout: 30_000 });
    await page.getByRole("combobox", { name: "Message" }).focus();
    await page.keyboard.press("Tab");
    await expect(question).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(question).toHaveCount(0);
    await send(page, "/card");
    await expect(transcript(page)).toContainText(`linked: ${CARD4}`);
    await send(page, "/team");
    await tab(page, "Board").click();

    // ---- the lead receives the record; the forge merges #5; Sync now moves #4 to Done
    const sync = JSON.parse(await as(bob, "sync", "--json")) as { withheld: unknown[]; applied: number };
    expect(sync.withheld).toEqual([]);
    expect(sync.applied).toBeGreaterThan(0);
    await forge.say("merge 5");
    await page.getByRole("button", { name: "Sync now" }).click();
    await expect(lane(page, "Done").locator(`.tcard[data-key="${CARD4}"]`)).toBeVisible({ timeout: 30_000 });

    // ---- TX1: the board as a file, saved by the browser, opened from disk
    const download = page.waitForEvent("download");
    await page.getByRole("button", { name: "Export the board…" }).click();
    const file = await download;
    expect(file.suggestedFilename()).toMatch(/^hae-board-team-\d{4}-\d\d-\d\d\.html$/);
    await expect(page.locator(".board-saved")).toContainText(`wrote ${file.suggestedFilename()} (`);
    const saved = join(root, file.suggestedFilename());
    await file.saveAs(saved);
    const html = readFileSync(saved, "utf8");
    for (const t of [ALICE_TOKEN, BOB_TOKEN, "Retries now use the backoff helper", "make the webhook retries"]) expect(html).not.toContain(t);
    const copy = await page.context().newPage();
    const asked: string[] = [];
    copy.on("request", (r) => asked.push(r.url()));
    await copy.goto(pathToFileURL(saved).href);
    await expect(copy.getByRole("region", { name: /^Done/ })).toContainText("#4");
    await expect(copy.getByRole("region")).toHaveCount(5);
    expect(asked).toEqual([pathToFileURL(saved).href]);
    expect((await new AxeBuilder({ page: copy }).analyze()).violations).toEqual([]);
    await copy.close();

    // no token ever reached the page
    for (const t of [ALICE_TOKEN, BOB_TOKEN]) expect(await page.content()).not.toContain(t);
  } finally {
    await alice.stop();
    forge.stop();
    rmSync(root, { recursive: true, force: true });
    rmSync(bob.home, { recursive: true, force: true });
    rmSync(alice.home, { recursive: true, force: true });
  }
});

// GT5 (docs/design/V0.3.1.md §3.8): the same place on the fake Gitea (`hae-fake-forge --gitea`, plain loopback HTTP
// through `HAE_FORGE_TEST_URL`; the TLS path is `crates/hae/tests/team_gitea_e2e.rs`'s). The board and the Team head
// only: the lead `alice` (the CLI), the member `bob` (this page) with a scoped personal access token.
const GITEA_ALICE_TOKEN = "eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiJhbGljZSJ9.fake-gitea-alice";
const GITEA_BOB_TOKEN = "eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiJib2IifQ.fake-gitea-bob";
const GITEA_CARD4 = "card:localhost/acme/billing#4";

test("a team on a Gitea: the Team head and the board mirror the fake Gitea", async ({ page, provider }) => {
  test.setTimeout(120_000);
  const root = mkdtempSync(join(tmpdir(), "hae-team-gitea-e2e-"));
  const forge = await new FakeForge().start("--gitea");
  const bare = join(root, "team.git");
  mkdirSync(bare);
  git(bare, "init", "--bare", "-q", "-b", "main");
  const url = `file://${bare}`;
  const entry = { kind: "gitea", allow_private: true, token_env: "E2E_GITEA_PAT" };
  const team = { team: { repository: url }, forge: { localhost: entry } };
  const project = join(root, "billing");
  mkdirSync(project);
  git(project, "init", "-q", "-b", "main");
  git(project, "remote", "add", "origin", "https://localhost/acme/billing.git");
  writeFileSync(join(project, "README.md"), "billing\n");
  git(project, "add", ".");
  git(project, "commit", "-q", "-m", "start");

  const alice = new Serve(provider, { noGit: true, config: team, env: { HAE_FORGE_TEST_URL: forge.url, E2E_GITEA_PAT: GITEA_ALICE_TOKEN } });
  const bob = new Serve(provider, { cwd: project, config: team, env: { HAE_FORGE_TEST_URL: forge.url, E2E_GITEA_PAT: GITEA_BOB_TOKEN } });
  const as = async (who: Serve, ...args: string[]) => {
    const run = await runBinary(["team", ...args], { cwd: who.project, env: who.env() });
    expect(run.code, `${args.join(" ")}: ${run.stdout}${run.stderr}`).toBe(0);
    for (const t of [GITEA_ALICE_TOKEN, GITEA_BOB_TOKEN]) expect(run.stdout + run.stderr).not.toContain(t);
    return run.stdout;
  };
  try {
    const init = await as(alice, "init", url, "--as", "localhost/alice");
    await as(alice, "roster", "scope", "add", "repo:localhost/acme/billing");
    const leadKey = /your lead key: (SHA256:\S+)/.exec(init);
    expect(leadKey, init).not.toBeNull();
    const joined = await as(bob, "join", url, "--as", "localhost/bob", "--name", "Bob", "--lead-key", leadKey![1]!);
    const fp = /your publishing key \((SHA256:[^)]+)\)/.exec(joined)![1]!;
    await as(alice, "roster", "add", "bob", "--key", fp);

    await bob.start();
    await pair(page, bob);
    await send(page, "/team");
    await expect(page.getByRole("main", { name: "Team" })).toBeVisible();
    await expect(page.locator(".team-name")).toHaveText("team");
    await expect(page.locator(".team-meta").first()).toContainText("bob");
    await expect(page.locator(".team-meta").nth(1)).toContainText("Synced", { timeout: 30_000 });

    // the board mirrors the Gitea: #4 has an open pull request (#5 resolves it); the fake merges #5: Done
    await tab(page, "Board").click();
    await expect(lane(page, "Review").locator(`.tcard[data-key="${GITEA_CARD4}"]`)).toBeVisible({ timeout: 30_000 });
    await forge.say("merge 5");
    await page.getByRole("button", { name: "Sync now" }).click();
    await expect(lane(page, "Done").locator(`.tcard[data-key="${GITEA_CARD4}"]`)).toBeVisible({ timeout: 30_000 });

    // FI2: a note of bob's as an issue of acme/billing: the text shown whole, one click, then a card on the board.
    await backToChat(page);
    provider.push(answer("Retry three times before failing the export."));
    await send(page, "how should the export retry");
    await expect(transcript(page)).toContainText("before failing the export");
    await transcript(page).locator("article.turn[data-turn='1'] .msg-assistant p").first().selectText();
    await page.getByRole("toolbar", { name: "The selection" }).getByRole("button", { name: "Save a note from turn 1" }).click();
    const sheet = page.locator(".ch-dlg");
    await sheet.getByRole("button", { name: "Save the note" }).click();
    await expect(sheet).toHaveCount(0);
    await send(page, "/knowledge");
    await page.getByRole("combobox", { name: "Find in the map" }).fill("failing the export");
    await page.getByRole("listbox", { name: "Results" }).getByRole("option").filter({ hasText: "Retry three times" }).first().click();
    const inspector = page.getByRole("complementary", { name: "Selected" });
    await inspector.getByRole("button", { name: "Open an issue…" }).click();
    await expect(sheet.locator(".ch-json")).toContainText("This issue would be opened in acme/billing on localhost, as you (bob):");
    await expect(sheet.locator(".ch-json")).toContainText("Retry three times before failing the export.");
    await sheet.getByRole("button", { name: "Open the issue" }).click();
    await expect(sheet.getByRole("status")).toContainText("opened acme/billing#7", { timeout: 30_000 });
    await sheet.getByRole("button", { name: "Close" }).click();
    await expect(inspector.getByRole("button", { name: "Open an issue…" })).toHaveCount(0);
    await send(page, "/team");
    await tab(page, "Board").click();
    await page.getByRole("button", { name: "Sync now" }).click();
    await expect(page.locator('.tcard[data-key="card:localhost/acme/billing#7"]')).toBeVisible({ timeout: 30_000 });
    for (const t of [GITEA_ALICE_TOKEN, GITEA_BOB_TOKEN]) expect(await page.content()).not.toContain(t);
  } finally {
    await bob.stop();
    forge.stop();
    rmSync(root, { recursive: true, force: true });
    rmSync(alice.home, { recursive: true, force: true });
    rmSync(bob.home, { recursive: true, force: true });
  }
});

// TS2 (docs/design/V0.3.1.md §12): from the start page to the Team head, for real. alice has no team: the sidebar's
// Team opens the start page with this clone's people (git history, names only); Look asks the fake GitHub about the
// empty `acme/team-knowledge` (her role there: admin); the plan is read to its end and confirmed with a pointer; the
// push lands in a bare repository (`url.<base>.insteadOf` in her `$HOME/.gitconfig`; any other https goes to a closed
// loopback proxy), `team.repository` is written to her config file, and a new chat opens the team.
test("start a team from the page: Look, the plan, the confirm, then the Team head", async ({ page, provider }) => {
  test.setTimeout(120_000);
  const root = mkdtempSync(join(tmpdir(), "hae-team-start-e2e-"));
  const forge = await new FakeForge().start();
  await forge.say("repo acme/team-knowledge alice admin");
  const address = "https://github.com/acme/team-knowledge";
  const bare = join(root, "team.git");
  mkdirSync(bare);
  git(bare, "init", "--bare", "-q", "-b", "main");
  const project = join(root, "billing");
  mkdirSync(project);
  git(project, "init", "-q", "-b", "main");
  git(project, "remote", "add", "origin", "https://github.com/acme/billing.git");
  writeFileSync(join(project, "README.md"), "billing\n");
  git(project, "add", ".");
  execFileSync("git", ["-c", "user.name=Alice Moreau ✓ lead", "-c", "user.email=alice@example.com", "-c", "commit.gpgsign=false", "commit", "-q", "-m", "start"], {
    cwd: project,
    env: { PATH: process.env.PATH ?? "/usr/bin:/bin", HOME: root },
  });
  const alice = new Serve(provider, {
    cwd: project,
    config: { forge: { "github.com": { token_env: "E2E_FORGE_PAT" } } },
    env: { HAE_FORGE_TEST_URL: forge.url, E2E_FORGE_PAT: ALICE_TOKEN },
  });
  writeFileSync(join(alice.home, ".gitconfig"), `[http]\n\tproxy = http://127.0.0.1:9\n[url "file://${bare}"]\n\tinsteadOf = ${address}\n`);
  try {
    await alice.start();
    await pair(page, alice);
    await page.getByRole("navigation", { name: "Chats and places" }).getByRole("button", { name: "Team" }).click();
    await expect(page.getByRole("heading", { level: 2 })).toHaveText("Start a team for acme/billing");
    // the history's people: the name as git has it, as text; never the e-mail address
    await expect(page.locator(".ts-people .row-main")).toHaveText("Alice Moreau ✓ lead");
    await expect(page.locator(".ts-people")).not.toContainText("@");
    await expect(page.getByLabel("Team repository")).toHaveValue(address);
    await page.getByRole("button", { name: "Look at this repository" }).click();
    await expect(page.getByRole("heading", { level: 2 })).toHaveText("Start the team team-knowledge", { timeout: 30_000 });
    await expect(page.locator(".ts-facts")).toContainText("empty; you are admin there");
    await expect(page.locator(".ts-facts")).toContainText("github.com/acme/billing: its sessions build work records");
    await page.getByText("End of the plan").scrollIntoViewIfNeeded();
    const confirm = page.getByRole("button", { name: /^Start the team/ });
    await expect(confirm).toBeEnabled();
    await confirm.click();
    await expect(page.getByRole("heading", { level: 2 })).toHaveText("Team team-knowledge started", { timeout: 30_000 });
    await expect(page.locator(".ts-facts")).toContainText("Your settings");
    // the push reached the team repository; the roster's scope is the one working repository
    const roster = JSON.parse(git(bare, "show", "main:team/roster.json")) as { scope: { repositories: string[] } };
    expect(roster.scope.repositories).toEqual(["repo:github.com/acme/billing"]);
    // a new chat opens the team
    await page.getByRole("main", { name: "Team" }).getByRole("button", { name: /^New chat/ }).click();
    await page.getByRole("navigation", { name: "Chats and places" }).getByRole("button", { name: "Team" }).click();
    await expect(page.locator(".team-name")).toHaveText("team-knowledge", { timeout: 30_000 });
    for (const t of [ALICE_TOKEN, BOB_TOKEN]) expect(await page.content()).not.toContain(t);
  } finally {
    await alice.stop();
    forge.stop();
    rmSync(root, { recursive: true, force: true });
    rmSync(alice.home, { recursive: true, force: true });
  }
});

// CH5 (CHATS-IN-ONTOLOGY.md §7.3, §8): a note from alice's turn becomes a team card and a shared piece, both from the
// web page with a person's clicks, each shown as the exact file first. `team.chats.share: "notes"` is in alice's own
// config file (`[A11]`: no other layer may set it). The lead's home syncs both with nothing withheld, and the team
// repository holds the card and the piece with alice's words.
test("CH5: a note from a turn becomes a team card and a shared piece; the lead's sync takes both", async ({ page, provider }) => {
  test.setTimeout(120_000);
  const root = mkdtempSync(join(tmpdir(), "hae-team-e2e-"));
  const forge = await new FakeForge().start();
  const bare = join(root, "team.git");
  mkdirSync(bare);
  git(bare, "init", "--bare", "-q", "-b", "main");
  const url = `file://${bare}`;
  const team = { team: { repository: url }, forge: { "github.com": { token_env: "E2E_FORGE_PAT" } } };
  const project = join(root, "billing");
  mkdirSync(project);
  git(project, "init", "-q", "-b", "main");
  git(project, "remote", "add", "origin", "https://github.com/acme/billing.git");
  writeFileSync(join(project, "README.md"), "billing\n");
  git(project, "add", ".");
  git(project, "commit", "-q", "-m", "start");
  const bob = new Serve(provider, { noGit: true, config: team, env: { HAE_FORGE_TEST_URL: forge.url, E2E_FORGE_PAT: BOB_TOKEN } });
  const alice = new Serve(provider, { cwd: project, config: team, env: { HAE_FORGE_TEST_URL: forge.url, E2E_FORGE_PAT: ALICE_TOKEN } });
  writeFileSync(join(alice.home, "config/hae/hae.jsonc"), JSON.stringify({ provider: { base_url: provider.url }, team: { chats: { share: "notes" } } }));
  const as = async (who: Serve, ...args: string[]) => {
    const run = await runBinary(["team", ...args], { cwd: who.project, env: who.env() });
    expect(run.code, `${args.join(" ")}: ${run.stdout}${run.stderr}`).toBe(0);
    for (const t of [ALICE_TOKEN, BOB_TOKEN]) expect(run.stdout + run.stderr).not.toContain(t);
    return run.stdout;
  };
  try {
    const init = await as(bob, "init", url, "--as", "github.com/bob");
    await as(bob, "roster", "scope", "add", "repo:github.com/acme/billing");
    await forge.say(`key bob ${/ssh-ed25519 \S+/.exec(init)![0]}`);
    const leadKey = /your lead key: (SHA256:\S+)/.exec(init)![1]!;
    const joined = await as(alice, "join", url, "--as", "github.com/alice", "--name", "Alice", "--lead-key", leadKey);
    await as(bob, "roster", "add", "alice", "--key", /your publishing key \((SHA256:[^)]+)\)/.exec(joined)![1]!);

    await alice.start();
    await pair(page, alice);
    await send(page, "/team");
    await expect(page.locator(".team-meta").nth(1)).toContainText("Synced", { timeout: 30_000 });
    await backToChat(page);
    provider.push(answer("Retry three times with a doubling wait, then fail the export."));
    await send(page, "how should the export retry");
    await expect(transcript(page)).toContainText("doubling wait");

    // A note from the turn's answer, selected: the box prefilled, saved by a person's click.
    await transcript(page).locator("article.turn[data-turn='1'] .msg-assistant p").first().selectText();
    await page.getByRole("toolbar", { name: "The selection" }).getByRole("button", { name: "Save a note from turn 1" }).click();
    const sheet = page.locator(".ch-dlg");
    await expect(sheet.locator("#ch-note-area")).toHaveValue("Retry three times with a doubling wait, then fail the export.");
    await sheet.getByRole("button", { name: "Save the note" }).click();
    await expect(sheet).toHaveCount(0);

    // The note in the map: Put on the board, then Share with the team, each file read first.
    await send(page, "/knowledge");
    await page.getByRole("combobox", { name: "Find in the map" }).fill("doubling wait");
    await page.getByRole("listbox", { name: "Results" }).getByRole("option").filter({ hasText: "Retry three times" }).first().click();
    const inspector = page.getByRole("complementary", { name: "Selected" });
    await expect(inspector.locator(".kind")).toHaveText("Note · yours");
    await inspector.getByRole("button", { name: "Put on the board…" }).click();
    await expect(sheet.locator(".ch-json")).toContainText('"author": "acct:github.com/alice"');
    await sheet.getByRole("button", { name: "Put it on the board" }).click();
    await expect(sheet.getByRole("status")).toHaveText("Card created: it is on the team board.");
    await sheet.getByRole("button", { name: "Close" }).click();
    await inspector.getByRole("button", { name: "Share with the team…" }).click();
    await expect(sheet.locator(".ch-json")).toContainText('"kind": "note"');
    await expect(sheet.locator(".ch-json")).toContainText("Retry three times with a doubling wait");
    await sheet.getByRole("button", { name: "Sign and share" }).click();
    await expect(sheet).toHaveCount(0);
    await expect(page.getByRole("status", { name: "Notifications" })).toContainText("shared piece");

    // The lead's home: both read at its sync, nothing withheld; the team repository holds alice's words.
    const sync = JSON.parse(await as(bob, "sync", "--json")) as { withheld?: unknown[] };
    expect(sync.withheld ?? [], JSON.stringify(sync)).toEqual([]);
    const files = git(bare, "log", "--name-only", "--format=", "main");
    expect(files).toMatch(/^cards\/[0-9a-f-]+\.json$/m);
    expect(files).toMatch(/^people\/alice\/chat\/\d{4}\/\d{2}\/[0-9a-f-]+\.json$/m);
    const piece = files.split("\n").find((f) => f.startsWith("people/alice/chat/") && f.endsWith(".json"))!;
    expect(git(bare, "show", `main:${piece}`)).toContain("Retry three times with a doubling wait");
  } finally {
    await alice.stop();
    alice.remove();
    bob.remove();
    forge.stop();
    rmSync(root, { recursive: true, force: true });
  }
});
