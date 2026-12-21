// WE12 (WEB-ENGINE.md §6.2 [A26]): `/web`, `/web log` and `/web sources` answer with text and data, and the page
// shows each reply inline with no web-specific code; network text in a reply is escaped.
import { expect, test, type Page } from "@playwright/test";
import { installMockWire, MOCK_DEFAULTS } from "./mock-wire";

async function open(page: Page) {
  await installMockWire(page, { pace: 40, web: true });
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
}

const editor = (page: Page) => page.getByRole("combobox", { name: "Message" });
const main = (page: Page) => page.getByRole("main", { name: "Transcript" });

async function run(page: Page, line: string) {
  await editor(page).fill(line);
  await editor(page).press("Enter");
}

test("/web, /web sources and /web log render inline; a control character in the log is escaped", async ({ page }) => {
  await open(page);
  await editor(page).fill("/we");
  const popup = page.getByRole("listbox", { name: "Commands" });
  await expect(popup.getByRole("option", { name: /\/web/ })).toContainText("the web engine");
  await editor(page).fill("");
  await run(page, "/web");
  const status = main(page).getByRole("region", { name: "/web reply" }).last();
  await expect(status).toContainText("web: on for this session");
  await expect(status).toContainText("bot page: https://rpribau.github.io/haecceity-bot/");
  await run(page, "/web sources");
  await expect(main(page).getByRole("region", { name: "/web reply" }).last()).toContainText("wikipedia  reference  yes  api_docs  ok");
  await run(page, "/web log");
  const log = main(page).getByRole("region", { name: "/web reply" }).last();
  await expect(log).toContainText("last 1 of 1 requests");
  await expect(log).toContainText("evil");
  expect(await log.textContent()).not.toContain("\u001b");
});
