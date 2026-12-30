// Settings P4 (map-SETTINGS.md §4) on the real binary: a hook a person adds in the page is in their file and runs
// after the next chat's edit; turned off in the page, it does not. Temporary home, scripted provider.
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import ts from "typescript";
import { answer, calls } from "./mock-provider";
import { backToChat, editor, expect, pair, send, setMode, test, transcript } from "./real-harness";

async function openSection(page: Page, name: string) {
  await backToChat(page);
  await editor(page).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "At a glance" })).toBeVisible();
  const nav = page.getByRole("navigation", { name: "Settings" });
  const item = nav.getByRole("button", { name, exact: true });
  if (!(await item.isVisible())) await nav.locator("details.st-more-nav summary").click();
  await item.click();
  await expect(page.locator("#set-h")).toHaveText(name);
}

test("P4: a hook added in the page runs after the next chat's edit; turned off, it does not", async ({ page, serve, provider }) => {
  const file = () => ts.parseConfigFileTextToJson("hae.jsonc", readFileSync(join(serve.home, "config/hae/hae.jsonc"), "utf8")).config;
  const marker = join(serve.project, "hook-ran");
  /** A new chat whose one tool call writes a file. */
  const edit = async (name: string) => {
    await backToChat(page);
    const before = page.url();
    await send(page, "/new");
    await expect.poll(() => page.url()).not.toBe(before);
    await setMode(page, "accept edits");
    provider.push(calls([name, "write", { filePath: join(serve.project, `${name}.txt`), content: "x\n" }]), answer(`wrote ${name}`));
    await send(page, `write ${name}`);
    await expect(transcript(page)).toContainText(`wrote ${name}`);
    expect(existsSync(join(serve.project, `${name}.txt`))).toBe(true);
  };

  await pair(page, serve);
  await openSection(page, "Code helpers");
  await page.getByRole("button", { name: "Add a hook" }).click();
  await page.getByRole("textbox", { name: "Name" }).pressSequentially("mark");
  await page.getByRole("combobox", { name: "When it runs" }).selectOption("post_tool");
  await page.getByRole("textbox", { name: "Command" }).pressSequentially("echo ran > hook-ran");
  await page.getByRole("textbox", { name: /^Only around these tools/ }).pressSequentially("write, edit");
  await page.getByRole("button", { name: "Next" }).click();

  // The host shows the command and writes nothing before the confirmation.
  const sheet = page.getByRole("dialog");
  await expect(sheet).toContainText("echo ran > hook-ran");
  expect(file().hooks).toBeUndefined();
  const yes = sheet.locator(".detail-actions .btn-primary, .detail-actions .btn-danger");
  await expect(yes).toBeEnabled();
  await yes.click();
  await expect(sheet).toBeHidden();
  await expect.poll(() => file().hooks).toEqual({ mark: { event: "post_tool", command: "echo ran > hook-ran", tools: ["write", "edit"] } });

  await edit("first");
  await expect.poll(() => existsSync(marker)).toBe(true);
  rmSync(marker);

  await openSection(page, "Code helpers");
  await page.getByRole("button", { name: "Open mark" }).click();
  await page.getByRole("switch", { name: "Turned on" }).click();
  await expect.poll(() => file().hooks.mark.enabled).toBe(false);

  await edit("second");
  expect(existsSync(marker)).toBe(false);
});

test("P4: a skill installed from a folder in the page is kept and waits in Review", async ({ page, serve }) => {
  const folder = join(serve.home, "demo-notes");
  mkdirSync(folder);
  writeFileSync(join(folder, "SKILL.md"), "---\nname: demo-notes\ndescription: A fixture skill.\n---\nWrite notes.\n");
  await pair(page, serve);
  await openSection(page, "Skills and plugins");
  await page.getByRole("button", { name: "Install a skill" }).click();
  await page.getByRole("textbox", { name: "Where it is" }).pressSequentially(folder);
  await page.getByRole("button", { name: "Look" }).click();
  await expect(page.getByRole("list", { name: "Its files" })).toContainText("SKILL.md");
  const install = page.getByRole("button", { name: "Install demo-notes" });
  await install.scrollIntoViewIfNeeded();
  await expect(install).toBeEnabled();
  await install.click();
  await expect(page.getByRole("status").filter({ hasText: "Installed demo-notes. It is not used until you approve it in Review." })).toBeVisible();
  expect(existsSync(join(serve.home, "data/hae/skills-hub/demo-notes/SKILL.md"))).toBe(true);
  await page.getByRole("button", { name: "Review it" }).click();
  const shown = page.getByRole("main", { name: "Review" });
  await expect(shown.getByRole("heading", { name: "Installed skill “demo-notes”" })).toBeVisible();
  await expect(shown.getByRole("button", { name: "Approve and remember" })).toBeVisible();
});
