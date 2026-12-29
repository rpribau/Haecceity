// Sessions and pairing against the real binary (UI11; UI.md §11 rows 2, 17, 31, 43, 44): the list, the palette's
// search, the open chat's state, rename, reopening an old session, a server restart (the pairing ends; a new link pairs and the saved session
// reopens), the reused link, and a reload that keeps the pairing.
import { answer, stall } from "./mock-provider";
import { expect, pair, send, Serve, connected, test, transcript } from "./real-harness";

const sessions = (page: import("@playwright/test").Page) => page.getByRole("navigation", { name: "Chats and places" });

test("the link is single use; a reload stays paired; a second browser gets the refusal in words", async ({
  page,
  browser,
  serve,
}) => {
  await pair(page, serve);
  await page.goto(serve.url);
  await connected(page);
  const other = await browser.newContext();
  const stranger = await other.newPage();
  await stranger.goto(serve.link);
  await expect(stranger.getByRole("main").getByRole("heading", { name: "That link was already used" })).toBeVisible();
  await stranger.goto(serve.url);
  await expect(stranger.getByRole("heading", { name: "Open the link from your terminal" })).toBeVisible();
  await other.close();
});

test("sessions: list, search, rename, reopen an old one", async ({ page, serve, provider }) => {
  provider.push(answer("about alpha"), answer("about beta"));
  await pair(page, serve);
  await send(page, "alpha topic");
  await expect(transcript(page)).toContainText("about alpha");
  await sessions(page).getByRole("button", { name: "New chat" }).click();
  await expect(transcript(page)).not.toContainText("about alpha");
  await send(page, "beta topic");
  await expect(transcript(page)).toContainText("about beta");
  await expect(sessions(page)).toContainText("alpha topic");
  await expect(sessions(page)).toContainText("beta topic");

  // the palette finds a chat by its words (the server searches) and opens it
  await page.keyboard.press("ControlOrMeta+k");
  const palette = page.getByRole("dialog", { name: "Go to anything" });
  await palette.getByRole("combobox").fill("alpha");
  await expect(palette.getByRole("group", { name: "Chats" }).getByRole("option")).toHaveCount(1);
  await expect(palette.getByRole("group", { name: "Chats" }).getByRole("option")).toContainText("alpha topic");
  await page.keyboard.press("Escape");

  await page.locator("header .title-button").click();
  await page.getByRole("textbox", { name: "Chat title" }).fill("Beta work");
  await page.keyboard.press("Enter");
  await expect(sessions(page)).toContainText("Beta work");

  await sessions(page).getByRole("link", { name: /alpha topic/ }).click();
  await expect(transcript(page)).toContainText("about alpha");
  await expect(transcript(page)).not.toContainText("about beta");
});

test("the open chat's row says it is running while its turn runs, and nothing once it ends", async ({ page, serve, provider }) => {
  provider.push(answer("first answer"), stall("still thinking"));
  await pair(page, serve);
  await send(page, "state topic");
  await expect(transcript(page)).toContainText("first answer");
  const row = sessions(page).getByRole("link", { name: /state topic/ });
  await expect(row).toBeVisible();
  await expect(row).not.toContainText("running");
  await send(page, "and again");
  await expect(row).toContainText("running");
  await expect(row.locator(".state-dot.state-running")).toHaveAttribute("title", "running");
  // The row says "running" before the model request arrives: a release then ends nothing (T115-003).
  await provider.requested(2);
  provider.release();
  await expect(row).not.toContainText("running");
});

test("a server restart ends the pairing; a new link pairs and the saved session reopens", async ({
  page,
  serve,
  provider,
}) => {
  provider.push(answer("kept across restarts"));
  await pair(page, serve);
  await send(page, "remember me");
  await expect(transcript(page)).toContainText("kept across restarts");
  const oldLink = serve.link;
  expect(await serve.restart()).toBe(serve);
  expect(serve.link).not.toBe(oldLink);
  await expect(page.getByText("This browser's pairing ended (hae serve restarted?). Open a new link.")).toBeVisible();
  await pair(page, serve);
  await sessions(page).getByRole("link", { name: /remember me/ }).click();
  await expect(transcript(page)).toContainText("kept across restarts");
});

test("a second hae serve in another project (same user): another port, only its project's sessions", async ({
  page,
  browser,
  serve,
  provider,
}) => {
  provider.push(answer("first project answer"));
  await pair(page, serve);
  await send(page, "first project prompt");
  await expect(transcript(page)).toContainText("first project answer");
  const second = await new Serve(provider, { home: serve.home, projectName: "other" }).start();
  try {
    expect(second.port).not.toBe(serve.port);
    const context = await browser.newContext();
    const other = await context.newPage();
    await pair(other, second);
    await expect(other.getByRole("heading", { name: "other", level: 2 })).toBeVisible();
    await expect(sessions(other)).not.toContainText("first project prompt");
    await context.close();
  } finally {
    await second.stop();
    second.remove();
  }
});

// T86-002: until the new chat is open the slot on screen is the old one, which the page has left: the message waits.
test("T86-002: a message sent right after New chat reaches the new chat", async ({ page, serve, provider }) => {
  await pair(page, serve);
  provider.push(answer("heard you"));
  await send(page, "/new");
  await send(page, "are you there");
  await expect(transcript(page)).toContainText("heard you");
});
