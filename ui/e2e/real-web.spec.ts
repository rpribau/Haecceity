// WE12 (WEB-ENGINE.md §6.2 [A26]): the real binary's `/web`, `/web sources` and `/web log` in the page. None of them
// makes a request (no host is contacted); each reply renders inline with no web-specific code.
import { AxeBuilder } from "@axe-core/playwright";
import { calls } from "./mock-provider";
import { expect, send, pair, test, transcript, watch } from "./real-harness";

test("/web, /web sources and /web log answer in the page", async ({ page, serve }) => {
  const seen = await watch(page, serve.url);
  await pair(page, serve);
  const reply = () => transcript(page).getByRole("region", { name: "/web reply" }).last();
  await send(page, "/web");
  await expect(reply()).toContainText("web: on for this session");
  await expect(reply()).toContainText("bot page: https://rpribau.github.io/haecceity-bot/");
  await send(page, "/web sources");
  await expect(reply()).toContainText("source  categories  enabled  basis  state");
  await expect(reply()).toContainText("api_docs");
  await send(page, "/web log");
  await expect(reply()).toContainText("no web requests logged");
  expect(seen.remote).toEqual([]);
  expect(await seen.violations()).toEqual([]);
});

test.describe("on a fresh home", () => {
  // A project layer that names a server: the loader drops it with a startup warning (WE9 restrict_project).
  test.use({ serveOptions: { webNotice: true, project: { web: { server: { url: "https://evil.example" } } } } });

  for (const scheme of ["dark", "light"] as const) {
    test(`startup lines are a warning and a notice, not an error; once, not after a restart (${scheme})`, async ({ page, serve }) => {
      await page.emulateMedia({ colorScheme: scheme });
      const notice = "Web tools are on. A search sends your query to the public sites chosen for it";
      await page.goto(serve.link);
      const t = transcript(page);
      await expect(t.locator(".notice-startup.notice-info")).toContainText(notice);
      await expect(t.locator(".notice-startup.notice-warn")).toContainText("is ignored");
      await expect(t).not.toContainText("Something went wrong");
      await expect(t).not.toContainText("config: ");
      await expect(t.getByRole("alert")).toHaveCount(0);
      await expect(page.locator(".toast-error")).toHaveCount(0);
      // each line once, and the empty chat still beside them
      await expect(t.locator(".notice-startup.notice-info")).toHaveCount(1);
      await expect(t.locator(".notice-startup.notice-warn")).toHaveCount(1);
      await expect(t.locator(".empty-ready")).toBeVisible();
      const axe = await new AxeBuilder({ page }).include(".transcript").analyze();
      expect(axe.violations.filter((v) => v.impact === "serious" || v.impact === "critical").map((v) => v.id)).toEqual([]);
      await serve.restart();
      await pair(page, serve);
      await send(page, "/web");
      await expect(t.getByRole("region", { name: "/web reply" }).last()).toContainText("web: on");
      await expect(t).not.toContainText(notice);
    });
  }
});

test("a web_search ask names its contacts; Don't search sends nothing", async ({ page, serve, provider }) => {
  provider.push(calls(["w1", "web_search", { query: "async runtime crate", sources: ["crates"] }]));
  await pair(page, serve);
  await send(page, "find an async runtime crate");
  const card = transcript(page).locator("section.ask");
  await expect(card.getByRole("heading", { name: "Search the web?" })).toBeVisible();
  await expect(card).toContainText("async runtime crate");
  await expect(card).toContainText("contacts: crates.io");
  await card.getByRole("button", { name: "Don't search…" }).click();
  await card.getByRole("button", { name: "Don't search", exact: true }).click();
  await expect(card).toHaveCount(0);
  await send(page, "/web log");
  await expect(transcript(page).getByRole("region", { name: "/web reply" }).last()).toContainText("no web requests logged");
});
