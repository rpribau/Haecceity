// ST6d on the real binary (SETTINGS-UI.md §9.6, [A11]): "Add your own Gitea" with its certificate, from the page only.
// The certificate file is the test root of crates/hae-tools/tests/fixtures/; the host checks it, keeps its own copy and
// shows its fingerprint in the confirmation; the settings file and the copy are read back. Nothing is contacted.
import { readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, pair, test, editor } from "./real-harness";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../../crates/hae-tools/tests/fixtures/tls-root.pem");
const fileOf = (home: string) => JSON.parse(readFileSync(join(home, "config/hae/hae.jsonc"), "utf8"));

test("Add your own Gitea with its certificate: confirmed with the fingerprint, the copy kept, the file read back", async ({ page, serve }) => {
  await pair(page, serve);
  await editor(page).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "At a glance" })).toBeVisible();
  await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Team and forges", exact: true }).click();
  await page.getByRole("button", { name: "Add your own Gitea" }).click();
  await page.getByLabel("Its address").fill("Git.Lab.Lan");
  await page.getByRole("button", { name: "Next" }).click();
  await page.getByRole("button", { name: "Next" }).click();
  await page.locator('input[type="file"]').setInputFiles(ROOT);
  await expect(page.getByText("tls-root.pem · 1 certificate")).toBeVisible();
  await page.getByRole("button", { name: "Add git.lab.lan" }).click();

  const sheet = page.getByRole("dialog", { name: "Add your own Gitea at git.lab.lan?" });
  await expect(sheet).toBeVisible();
  await expect(sheet).toContainText("The certificate's fingerprint (SHA-256)");
  await expect(sheet).toContainText(/([0-9A-F]{2}:){31}[0-9A-F]{2}/);
  await expect(sheet).not.toContainText("BEGIN CERTIFICATE");
  expect(fileOf(serve.home).forge).toBeUndefined();
  const yes = sheet.locator(".detail-actions .btn-primary, .detail-actions .btn-danger");
  await expect(yes).toBeEnabled();
  await yes.click();
  await expect(sheet).toBeHidden();

  const entry = fileOf(serve.home).forge["git.lab.lan"];
  expect(entry.kind).toBe("gitea");
  expect(entry.allow_private).toBe(true);
  const copies = join(serve.home, "config/hae/forge-ca");
  expect(readdirSync(copies)).toHaveLength(1);
  expect(entry.ca_file).toBe(join(copies, readdirSync(copies)[0]!));
  expect(readFileSync(entry.ca_file, "utf8")).toBe(readFileSync(ROOT, "utf8"));
  expect(statSync(entry.ca_file).mode & 0o777).toBe(0o600);
  expect(statSync(copies).mode & 0o777).toBe(0o700);
  await expect(page.getByRole("list", { name: "Forges" })).toContainText("git.lab.lan");
  // The settings log names the copy, never the certificate's text.
  const log = readFileSync(join(serve.home, "state/hae/settings-log.jsonl"), "utf8");
  expect(log).toContain("forge-ca");
  expect(log).not.toContain("BEGIN CERTIFICATE");
});
