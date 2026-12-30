// PG2 against the real binary: a chat is renamed from its row, one that is not open in its file and one that is open
// in another window through its engine, and every window shows it.
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { answer } from "./mock-provider";
import { connected, expect, pair, send, test, transcript } from "./real-harness";

const nav = (page: import("@playwright/test").Page) => page.getByRole("navigation", { name: "Chats and places" });

test("any chat is renamed from the sidebar, in every window and in its file", async ({ page, context, provider, serve }) => {
  provider.push(answer("about alpha"), answer("about beta"));
  await pair(page, serve);
  await send(page, "alpha topic");
  await expect(transcript(page)).toContainText("about alpha");
  await nav(page).getByRole("button", { name: "New chat" }).click();
  await send(page, "beta topic");
  await expect(transcript(page)).toContainText("about beta");
  const second = await context.newPage();
  await second.goto(page.url());
  await connected(second);
  await expect(second.locator("header .title-button")).toHaveText("beta topic");

  // Not on screen: from the menu.
  const alpha = nav(page).getByRole("listitem").filter({ hasText: "alpha topic" });
  await alpha.hover();
  await alpha.getByRole("button", { name: "More about “alpha topic”" }).click();
  await nav(page).getByRole("menuitem", { name: "Rename" }).click();
  const field = page.getByRole("textbox", { name: "The chat's name" });
  await expect(field).toBeFocused();
  await field.fill("Alpha, done");
  await field.press("Enter");
  for (const p of [page, second]) await expect(nav(p).getByRole("link", { name: "Alpha, done" })).toBeVisible();

  // Open in both windows: F2 on its row, and the other window's header follows.
  await nav(page).getByRole("link", { name: "beta topic" }).press("F2");
  await field.fill("Beta, at work");
  await field.press("Enter");
  for (const p of [page, second]) await expect(p.locator("header .title-button")).toHaveText("Beta, at work");

  const folder = join(serve.home, "data/hae/sessions");
  const titles = () => readdirSync(folder).filter((n) => n.endsWith(".json")).map((n) => (JSON.parse(readFileSync(join(folder, n), "utf8")) as { title: string }).title).sort();
  await expect.poll(titles).toEqual(["Alpha, done", "Beta, at work"]);
  await nav(page).getByRole("link", { name: "Alpha, done" }).click();
  await expect(transcript(page)).toContainText("about alpha");
  await expect(page.locator("header .title-button")).toHaveText("Alpha, done");
});
