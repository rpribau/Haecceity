// 0.3.1 FR4 (V0.3.1.md §5.6) on the real binary: `hae serve` with no key for the main model starts, says so in one
// line, and the page opens on the set-up. The reading of the project ends; a planted key is typed for the scripted
// provider (the `nvidia` row, whose address is the mock), checked and saved; a model is chosen; the first chat
// answers without restarting the server. Then no frame the server sent, no stderr line, no log, trace or session
// file, no DOM, `localStorage` or console message holds any part of the key; the key file holds it, 0600; Remove
// takes the entry away.
import { readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { answer } from "./mock-provider";
import { editor, expect, pair, test, transcript } from "./real-harness";

// [P11]: never shaped like a real key.
const KEY = "planted-key-5Gm2Hc8Jv4Dp";

test.use({ serveOptions: { config: { provider: { api_key: null } }, env: { HAE_LOG: "trace" } } });

function files(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? files(join(dir, e.name)) : e.isFile() ? [join(dir, e.name)] : []));
}

test("no key: the page opens on the set-up; a key saved there serves the first chat with no restart, and is nowhere else", async ({ page, serve, provider }) => {
  expect(serve.stderr).toContain("No key for nvidia: the page opens on the set-up.");
  // Something to read (the reading starts with the first setup/status, after pairing).
  for (let i = 0; i < 120; i++) writeFileSync(join(serve.project, `m${i}.rs`), `pub fn f${i}() -> u32 { ${i} }\n`);
  const sent: string[] = [];
  const received: string[] = [];
  const console: string[] = [];
  page.on("console", (m) => console.push(m.text()));
  page.on("websocket", (ws) => {
    ws.on("framesent", (f) => sent.push(String(f.payload)));
    ws.on("framereceived", (f) => received.push(String(f.payload)));
  });
  await pair(page, serve);
  await expect(page.locator(".place")).toHaveAccessibleName("Set-up");
  const h2 = page.locator(".setup h2");
  await expect(h2).toHaveText("Choose how to talk to a model");
  // The reading moves to its end (no number that was not counted on the way).
  await expect(page.locator(".setup .lede").first()).toContainText("Haecceity has read project", { timeout: 30_000 });
  await expect(page.getByRole("status", { name: "Reading project" })).toHaveCount(0);

  await page.locator(".setup-row", { hasText: "NVIDIA" }).click();
  await expect(h2).toHaveText("A key for NVIDIA");
  await page.locator("#setup-key").fill(KEY);
  await page.keyboard.press("Enter");
  const host = new URL(provider.url).host;
  await expect(h2).toHaveText(`Check this key with http://${host}?`);
  await expect(page.locator(".setup .note")).toContainText("not NVIDIA's own address");
  await page.waitForTimeout(350);
  await page.getByRole("button", { name: /^Check/ }).click();
  await expect(h2).toHaveText("Choose a model · NVIDIA");
  // The mock gives its list to anyone: saved, and said plainly that this proves nothing.
  await expect(page.locator(".setup .note")).toContainText("Not proved.");
  await expect(page.getByRole("radio", { checked: true })).toContainText("nvidia/nemotron-3-ultra-550b-a55b");
  await page.getByRole("button", { name: /Use for new chats/ }).click();
  await expect(h2).toHaveText("Ready");
  await page.getByRole("button", { name: /Start the first chat/ }).click();
  await expect(page.locator(".place")).toHaveCount(0);

  provider.push(answer("The key works from the file."));
  await editor(page).fill("hello");
  await editor(page).press("Enter");
  await expect(transcript(page)).toContainText("The key works from the file.");

  // The key crossed the wire once, toward the server, and came back in nothing.
  expect(sent.filter((f) => f.includes(KEY))).toHaveLength(1);
  expect(JSON.parse(sent.find((f) => f.includes(KEY))!).method).toBe("setup/key_set");
  for (const f of received) expect(f).not.toContain(KEY);
  for (const line of console) expect(line).not.toContain(KEY);
  const inPage = await page.evaluate((key) => {
    const where: string[] = [];
    if (new XMLSerializer().serializeToString(document).includes(key)) where.push("html");
    for (const input of document.querySelectorAll("input")) if (input.value.includes(key)) where.push("input");
    for (let i = 0; i < localStorage.length; i++) if (localStorage.getItem(localStorage.key(i)!)?.includes(key)) where.push(`localStorage ${localStorage.key(i)}`);
    return where;
  }, KEY);
  expect(inPage).toEqual([]);
  expect(serve.stderr).not.toContain(KEY);
  const keyFile = join(serve.home, "data/hae/model-keys/keys.json");
  expect(readFileSync(keyFile, "utf8")).toContain(KEY);
  expect(statSync(keyFile).mode & 0o777).toBe(0o600);
  const logs = files(join(serve.home, "state"));
  expect(logs.length).toBeGreaterThan(0);
  for (const f of files(serve.home)) if (f !== keyFile) expect(readFileSync(f).includes(KEY), f).toBe(false);

  // Remove takes the entry away (Settings › Providers and keys; it asks once).
  await editor(page).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Providers and keys", exact: true }).click();
  const table = page.getByRole("table", { name: "Providers" });
  // ST6a (§9.2): where the key comes from in words; the key file is not named.
  const nvidia = table.getByRole("row").filter({ hasText: /^NVIDIA/ });
  await expect(nvidia).toContainText("Saved here on");
  await expect(table).not.toContainText("keys.json");
  await nvidia.getByRole("button", { name: "Remove the key for NVIDIA" }).click();
  await nvidia.getByRole("button", { name: "Remove the saved key for NVIDIA?" }).click();
  await expect(nvidia).not.toContainText("Saved here on");
  await expect(nvidia).toContainText("No key yet");
  const left = (() => {
    try {
      return readFileSync(keyFile, "utf8");
    } catch {
      return "";
    }
  })();
  expect(left).not.toContain(KEY);
});

// ST-A (SETTINGS-UI-AUDIT.md §4.0): a model id Haecceity has no profile for, typed in the set-up's model step, is
// saved by the real engine; the page shows no line to put in a file, and the person's config file holds it.
test("a model with no measured profile, typed in the set-up, is saved with no file to edit", async ({ page, serve }) => {
  await pair(page, serve);
  const h2 = page.locator(".setup h2");
  await expect(h2).toHaveText("Choose how to talk to a model");
  await page.locator(".setup-row", { hasText: "NVIDIA" }).click();
  await page.locator("#setup-key").fill(KEY);
  await page.keyboard.press("Enter");
  await page.waitForTimeout(350);
  await page.getByRole("button", { name: /^Check/ }).click();
  await expect(h2).toHaveText("Choose a model · NVIDIA");
  await expect(page.locator(".setup .lede")).toHaveText("Any model id is accepted. Settings › Models changes it later.");
  await page.getByRole("searchbox").fill("someone/unmeasured-model-7b");
  await expect(page.getByRole("radio", { checked: true })).toHaveText("Use “someone/unmeasured-model-7b”not in the list");
  await page.getByRole("button", { name: /Use for new chats/ }).click();
  await expect(h2).toHaveText("Ready");
  await expect(page.locator(".turn-error-cmd")).toHaveCount(0);
  expect(readFileSync(join(serve.home, "config/hae/hae.jsonc"), "utf8")).toContain('"someone/unmeasured-model-7b"');
});
