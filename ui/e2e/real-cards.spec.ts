// The ask in place against the real binary (UI11 after UI7d, UID-W3; UI.md §11 rows 5-12, 27, 30): permission asks
// (once, for this chat, "Don't run…" with and without a reason), the plan into each mode and "Keep planning…", the
// question by option and by free text, an ask answered in a second tab, the Evidence drawer after a turn.
import type { Page } from "@playwright/test";
import { answer, calls } from "./mock-provider";
import { expect, pair, send, setMode, test, transcript } from "./real-harness";

const card = (page: Page) => transcript(page).locator("section.ask");
const lastRequest = (provider: { requests: Record<string, unknown>[] }) => JSON.stringify(provider.requests.at(-1));

test("edit ask in manual mode: the ask shows the diff, Edit once applies it, the row shows the diff", async ({
  page,
  serve,
  provider,
}) => {
  provider.push(calls(["w1", "write", { filePath: "a.txt", content: "alpha\n" }]), answer("written"));
  await pair(page, serve);
  await send(page, "write a.txt");
  await expect(card(page)).toBeVisible();
  await expect(card(page)).toContainText("alpha");
  await expect(card(page).locator(":focus")).toHaveCount(0);
  await card(page).getByRole("button", { name: "Edit once" }).click();
  await expect(card(page)).toHaveCount(0);
  await expect(transcript(page)).toContainText("written");
  const row = transcript(page).locator(".tool-row").first();
  await row.locator("summary").click();
  await expect(row.locator(".diff-add").first()).toContainText("alpha");
});

test("in place, the ask never takes the focus and a script's click answers nothing", async ({ page, serve, provider }) => {
  provider.push(calls(["b1", "bash", { command: "echo careful" }]), answer("ran it"));
  await pair(page, serve);
  await send(page, "say careful");
  await expect(card(page)).toBeVisible();
  await expect(page.getByRole("combobox", { name: "Message" })).toBeFocused();
  await card(page).getByRole("button", { name: "Run once" }).evaluate((b) => (b as HTMLButtonElement).click());
  await page.waitForTimeout(300);
  await expect(card(page)).toBeVisible();
  expect(provider.requests).toHaveLength(1); // the model was not called again: nothing ran
  await card(page).getByRole("button", { name: "Run once" }).click();
  await expect(transcript(page)).toContainText("ran it");
});

test("allow for the session: the next matching call does not ask", async ({ page, serve, provider }) => {
  provider.push(
    calls(["b1", "bash", { command: "echo one" }]),
    calls(["b2", "bash", { command: "echo two" }]),
    answer("both ran"),
  );
  await pair(page, serve);
  await send(page, "run two echoes");
  await card(page).getByRole("button", { name: /^Allow .* for this chat$/ }).click();
  await expect(transcript(page)).toContainText("both ran");
  await expect(card(page)).toHaveCount(0);
  expect(lastRequest(provider)).toContain("two");
});

test("reject with a reason: the model gets it and continues", async ({ page, serve, provider }) => {
  provider.push(calls(["b1", "bash", { command: "rm -rf build" }]), answer("ok, I will not"));
  await pair(page, serve);
  await send(page, "clean up");
  await card(page).getByRole("button", { name: "Don't run…" }).click();
  await page.getByRole("textbox", { name: /Why not/ }).fill("keep the build folder");
  await card(page).getByRole("button", { name: "Don't run", exact: true }).click();
  await expect(transcript(page)).toContainText("ok, I will not");
  expect(lastRequest(provider)).toContain("keep the build folder");
});

test("reject without a reason: the turn ends rejected", async ({ page, serve, provider }) => {
  provider.push(calls(["b1", "bash", { command: "rm -rf build" }]));
  await pair(page, serve);
  await send(page, "clean up");
  await card(page).getByRole("button", { name: "Don't run…" }).click();
  await card(page).getByRole("button", { name: "Don't run", exact: true }).click();
  await expect(card(page)).toHaveCount(0);
  await expect(transcript(page)).toContainText("rejected");
  await expect(page.getByRole("button", { name: "Send" })).toBeVisible();
});

for (const [label, word] of [
  ["Accept edits", "accept edits"],
  ["Ask each time", "manual"],
  ["Auto", "auto"],
] as const) {
  test(`plan: Then ${label}, Approve and start switches the mode and the plan runs`, async ({ page, serve, provider }) => {
    provider.push(calls(["p1", "exit_plan", { plan: "1. Write the notes\n2. Check them" }]), answer("running the plan"));
    await pair(page, serve);
    await setMode(page, "plan mode");
    await send(page, "plan the notes");
    await expect(card(page).getByRole("heading", { name: "Plan ready: 2 steps" })).toBeVisible();
    await expect(card(page)).toContainText("Write the notes");
    await card(page).getByRole("radio", { name: label }).click();
    await card(page).getByRole("button", { name: "Approve and start" }).click();
    await expect(card(page)).toHaveCount(0);
    await expect(page.getByRole("button", { name: `Mode: ${word}` })).toBeVisible();
    await expect(transcript(page)).toContainText("running the plan");
  });
}

test("plan: keep planning with feedback reaches the model", async ({ page, serve, provider }) => {
  provider.push(
    calls(["p1", "exit_plan", { plan: "1. Do everything" }]),
    calls(["p2", "exit_plan", { plan: "1. Do less" }]),
  );
  await pair(page, serve);
  await setMode(page, "plan mode");
  await send(page, "plan it");
  await card(page).getByRole("button", { name: "Keep planning…" }).click();
  await page.getByRole("textbox", { name: /What should change/ }).fill("smaller steps please");
  await card(page).getByRole("button", { name: "Send" }).click();
  await expect(card(page)).toContainText("Do less");
  expect(lastRequest(provider)).toContain("smaller steps please");
});

test("question: an option answers, then a typed answer answers", async ({ page, serve, provider }) => {
  provider.push(
    calls(["q1", "ask_user", { question: "Which channel?", options: ["Stable", "Beta"] }]),
    calls(["q2", "ask_user", { question: "Anything else?", options: ["No", "Yes"] }]),
    answer("thanks"),
  );
  await pair(page, serve);
  await send(page, "ask me");
  await expect(card(page).getByRole("heading", { name: "Which channel?" })).toBeVisible();
  await card(page).getByRole("button", { name: /Beta/ }).click();
  await expect(card(page).getByRole("heading", { name: "Anything else?" })).toBeVisible();
  expect(lastRequest(provider)).toContain("Beta");
  await card(page).getByRole("textbox", { name: "Your own answer" }).fill("Ship on Friday");
  await card(page).getByRole("button", { name: "Send" }).click();
  await expect(transcript(page)).toContainText("thanks");
  expect(lastRequest(provider)).toContain("Ship on Friday");
});

test("an ask answered in a second tab goes in both", async ({ page, context, serve, provider }) => {
  provider.push(calls(["b1", "bash", { command: "echo hi" }]), answer("done in two tabs"));
  await pair(page, serve);
  await send(page, "say hi");
  await expect(card(page)).toBeVisible();
  const second = await context.newPage();
  await second.goto(page.url());
  await expect(card(second)).toBeVisible();
  await card(second).getByRole("button", { name: "Run once" }).click();
  await expect(card(second)).toHaveCount(0);
  await expect(card(page)).toHaveCount(0);
  await expect(transcript(page)).toContainText("done in two tabs");
});
