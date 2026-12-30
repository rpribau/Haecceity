// Visual regression of what visual.spec.ts has no scene of (fix-UI5): the sidebar with projects and No folder, a chat
// with no folder and its asks, the folder chooser, the update line, and the settings sheets of P1 to P5.
import { expect, test, type Page } from "@playwright/test";
import type { PermissionRequest } from "../src/gen";
import { aboutOptions, BUILD } from "./about-build";
import { UPDATES } from "./about-fixtures";
import { AppWindow, openInApp } from "./app-window";
import { bashAsk, waitingOn } from "./ask-fixtures";
import { installMockWire, MOCK_DEFAULTS, type MockWireOptions } from "./mock-wire";
import { PlacesHost } from "./places-host";
import { settingsOptions } from "./settings-fixtures";
import { p1Fixture } from "./settings-p1-fixtures";
import { p2Options } from "./settings-p2-fixtures";
import { p3Options } from "./settings-p3-fixtures";
import { p5Fixture } from "./settings-p5-fixtures";
import { few, loose, openWeb } from "./sidebar-fixtures";

const HOME = "/Users/alice";
const folder = (dir: string, once?: string): PermissionRequest => ({
  ...bashAsk,
  id: `f-${dir}`,
  permission: "external_directory",
  patterns: [`${dir}/*`],
  always: once ? [] : [`${dir}/*`],
  metadata: { filepath: dir, parentDir: dir, ...(once && { once }) } as never,
});
const command: PermissionRequest = { ...bashAsk, patterns: ["mv january.pdf 2026-01/"], always: ["mv *"], metadata: { command: "mv january.pdf 2026-01/", workdir: `${HOME}/Documents/invoices` } as never };

const ready = (page: Page) => expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
const narrow = (page: Page) => page.viewportSize()!.width <= 860;
const sidebar = async (page: Page) => {
  if (narrow(page)) await page.getByRole("button", { name: "Chats and places" }).click();
};

async function places(page: Page, fixtures = few()) {
  await openWeb(page, new PlacesHost(fixtures));
  await ready(page);
  await expect(page.locator(".sb-head").first()).toBeAttached();
}
/** The chat with no folder alone, asking. */
const asking = (request: PermissionRequest, words: string) => async (page: Page) => {
  const chats = loose();
  await openWeb(page, new PlacesHost([{ ...chats, options: { ...chats.options, script: waitingOn(request, "list"), replies: { pwd: { text: "", data: { project_root: null, cwd: HOME } } } } }]));
  await expect(page.locator("section.ask")).toContainText(words);
};

/** One section of Settings, then what `then` opens in it. */
const settings = (options: MockWireOptions, section: string, then?: (page: Page) => Promise<unknown>) => async (page: Page) => {
  await installMockWire(page, options);
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await ready(page);
  await page.getByRole("combobox", { name: "Message" }).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  const nav = page.getByRole("navigation", { name: "Settings" });
  if (!(await nav.getByRole("button", { name: section, exact: true }).isVisible())) await nav.locator("details.st-more-nav > summary").click();
  await nav.getByRole("button", { name: section, exact: true }).click();
  await expect(page.getByRole("heading", { level: 2 })).toHaveText(section);
  await then?.(page);
};
const press = (name: string | RegExp) => (page: Page) => page.getByRole("button", { name, exact: typeof name === "string" }).click();

const SCENES: Record<string, (page: Page) => Promise<unknown>> = {
  "sidebar-projects": async (page) => (await places(page), await sidebar(page)),
  "chat-no-folder": (page) => places(page, [loose()]),
  "ask-folder": asking(folder(`${HOME}/Documents/invoices`), "Look into this folder?"),
  "ask-keys": asking(folder(`${HOME}/.ssh`, "keys"), "Look into the folder of your keys?"),
  "ask-home": asking(folder(HOME, "home"), "not what is inside the folders"),
  "ask-command": asking(command, "In ~/Documents/invoices"),
  "folder-chooser": async (page) => {
    await places(page);
    await sidebar(page);
    await page.getByRole("button", { name: "Open a folder…" }).first().click();
    await expect(page.getByRole("dialog").getByRole("option").first()).toBeVisible();
  },
  "update-line": async (page) => {
    await openInApp(page, new AppWindow(() => aboutOptions(BUILD, UPDATES.new)));
    await ready(page);
    await sidebar(page);
    await expect(page.locator(".update-line")).toContainText("0.3.3 is out");
  },
  "p1-provider": settings({ ...settingsOptions, setup: { ready: "all" }, settingsHost: p1Fixture() } as MockWireOptions, "Providers and keys", async (page) => {
    await page.getByRole("table", { name: "Providers" }).getByRole("button", { name: "NVIDIA", exact: true }).click();
    await expect(page.locator(".st-provsheet")).toBeVisible();
  }),
  "p2-permissions": settings(p2Options, "Permissions"),
  "p2-isolation": settings(p2Options, "Isolation"),
  "p3-agents": settings(p3Options, "Agents and commands"),
  "p3-agent": settings(p3Options, "Agents and commands", press("Open reviewer")),
  "p4-new-hook": settings(settingsOptions, "Code helpers", press("Add a hook")),
  "p4-new-server": settings(settingsOptions, "Code helpers", press("Add a language server")),
  "p5-add-provider": settings({ ...settingsOptions, setup: { ready: "all" }, settingsHost: p5Fixture() } as MockWireOptions, "Providers and keys", press("Add a provider")),
};

for (const scheme of ["dark", "light"] as const) {
  test.describe(scheme, () => {
    test.use({ colorScheme: scheme });
    for (const [width, height] of [[1440, 900], [390, 844]] as const) {
      for (const [name, reach] of Object.entries(SCENES)) {
        test(`${name} at ${width}`, async ({ page }) => {
          await page.setViewportSize({ width, height });
          await reach(page);
          await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
          await page.mouse.move(0, 0);
          await page.evaluate(() => document.fonts.ready);
          await expect(page).toHaveScreenshot(`${name}-${scheme}-${width}.png`, { animations: "disabled", caret: "hide", maxDiffPixelRatio: 0.01 });
        });
      }
    }
  });
}
