// map-SETTINGS P5 on the real binary: a provider added in the page is confirmed, written to the person's settings file
// naming no variable, given a key that is kept in the key file bound to its address, and removed only once that key is
// removed. The home is a temporary one and the provider's address is the scripted mock's.
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { editor, expect, pair, test } from "./real-harness";

// [P11]: never shaped like a real key.
const KEY = "planted-key-7Rt4Wq9Ln2Xs";
const fileOf = (home: string) => JSON.parse(readFileSync(join(home, "config/hae/hae.jsonc"), "utf8")) as { providers?: Record<string, unknown> };

async function providers(page: Page) {
  await editor(page).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "At a glance" })).toBeVisible();
  await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Providers and keys", exact: true }).click();
  await expect(page.getByRole("table", { name: "Providers" })).toBeVisible();
}

test("P5: a provider is added, given a key bound to its address, and removed", async ({ page, serve, provider }) => {
  const address = `${provider.url}/v1`;
  await pair(page, serve);
  await providers(page);

  await page.getByRole("button", { name: "Add a provider" }).click();
  await page.getByLabel("Name").fill("lab");
  await page.getByLabel("Address").fill(address);
  await page.getByRole("button", { name: "Next" }).click();
  await expect(page.getByRole("switch", { name: "It needs a key" })).toBeChecked();
  await page.getByRole("button", { name: "Next" }).click();
  const sheet = page.getByRole("dialog");
  await expect(sheet).toContainText("Add the provider lab?");
  await expect(sheet).toContainText(new URL(provider.url).host);
  expect(fileOf(serve.home).providers).toBeUndefined();
  const yes = sheet.locator(".detail-actions .btn-primary, .detail-actions .btn-danger");
  await expect(yes).toBeEnabled();
  await yes.click();

  // Its screen: no key yet, and it says when chats reach it.
  await expect(page.getByRole("heading", { name: "lab" })).toBeVisible();
  await expect(page.locator(".st-provsheet")).toContainText("Used with no key until you save one here.");
  await expect(page.locator(".st-provsheet")).toContainText("after Haecceity starts again");
  expect(fileOf(serve.home).providers).toEqual({ lab: { base_url: address } });

  await page.getByRole("button", { name: "Add a key for lab" }).click();
  await page.locator("#setup-key").fill(KEY);
  await page.keyboard.press("Enter");
  await page.waitForTimeout(350);
  await page.getByRole("button", { name: "Save without checking" }).click();
  await expect(page.locator(".setup h2")).toHaveText("Choose a model · lab");
  const keyFile = join(serve.home, "data/hae/model-keys/keys.json");
  expect(JSON.parse(readFileSync(keyFile, "utf8"))).toMatchObject({ keys: { lab: { key: KEY, host: provider.url } } });
  expect(readFileSync(join(serve.home, "config/hae/hae.jsonc"), "utf8")).not.toContain(KEY);

  await page.getByRole("button", { name: "‹ Back" }).click();
  await page.getByRole("button", { name: "Not now" }).click();
  await providers(page);
  await page.getByRole("table", { name: "Providers" }).getByRole("button", { name: "lab", exact: true }).click();
  const remove = page.getByRole("button", { name: "Remove lab" });
  await expect(remove).toBeDisabled();
  await page.getByRole("button", { name: "Remove the key for lab" }).click();
  await page.getByRole("button", { name: "Remove the saved key for lab?" }).click();
  await expect(remove).toBeEnabled();
  expect(existsSync(keyFile)).toBe(false);
  await remove.click();
  await expect(page.getByRole("table", { name: "Providers" })).toBeVisible();
  await expect.poll(() => fileOf(serve.home).providers?.lab).toBeUndefined();
  await expect(page.getByRole("table", { name: "Providers" }).getByRole("button", { name: "lab", exact: true })).toHaveCount(0);
  expect(serve.stderr).not.toContain(KEY);
});
