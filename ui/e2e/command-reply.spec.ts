// CB1, CB3, CB4 (V0.3.2-PART-B.md §3.1, §3.2, §3.4, §3.5): the replies of /permissions, /tasks, /context and /btw, in a real browser.
import { AxeBuilder } from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { command, installMockWire, MOCK_DEFAULTS } from "./mock-wire";

const REVOKED = "revoked: bash cargo test *; the next such call asks again";
const QUESTION = "Which file holds the waiting times?";
const replies = {
  [`btw ${QUESTION}`]: {
    text: "`crates/tamarind-export/src/wait.rs`. The three waits are the list at the top: 2, 4 and 8 seconds.",
    data: { question: QUESTION, usage: { total_tokens: 2310 } },
  },
  permissions: {
    text: "mode: manual",
    data: {
      text: "mode: manual\nrules (last match wins):\n  none",
      always: [
        { n: 1, trust: false, what: "bash cargo test *" },
        { n: 2, trust: false, what: "edit crates/tamarind-export/src/a-long-folder-name/**" },
        { n: 3, trust: true, what: 'MCP server "linear" of this project' },
      ],
    },
  },
  "permissions revoke 1": { text: REVOKED, data: { revoked: [{ n: 1, text: REVOKED }] } },
  tasks: {
    text: "running now:",
    data: {
      running: [{ agent: "explore", label: "find where the export gives up", seconds: 41 }],
      background: [
        { n: 1, command: "npm run dev", seconds: 723 },
        { n: 2, command: "python3 -m http.server 8080 --directory crates/tamarind-export/target/doc-of-a-long-name", seconds: 260 },
      ],
      subagents: { runs: 5, tokens: 31200, last: [{ agent: "explore", label: "callers of parse", status: "completed", steps: 5, seconds: 22, tokens: 9800 }] },
    },
  },
  "tasks stop 1": { text: "stopped: npm run dev", data: { stopped: [{ n: 1, text: "stopped: npm run dev" }] } },
  context: {
    text: "context: 48210 / 200000 tokens (24%)",
    data: {
      used: 48210,
      window: 200000,
      percent: 24,
      parts: [
        { id: "system", tokens: 3100 },
        { id: "memory", tokens: 410 },
        { id: "tools", tokens: 9870, count: 31 },
        { id: "mcp_tools", tokens: 2300, count: 12 },
        { id: "tool_results", tokens: 13600 },
      ],
      largest: [{ tool: "read", arg: "crates/tamarind-export/src/run.rs", tokens: 4100 }],
    },
  },
};

const send = async (page: Page, line: string) => {
  await page.getByRole("combobox", { name: "Message" }).fill(line);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
};

for (const [width, colorScheme] of [[1280, "light"], [390, "dark"]] as const)
  test(`the replies are read and pressed at ${width}, ${colorScheme}`, async ({ page }, info) => {
    await page.emulateMedia({ colorScheme });
    await page.setViewportSize({ width, height: 844 });
    await installMockWire(page, { replies, commands: [command("permissions", "rules", "engine", { takes_args: true }), command("tasks", "what runs", "engine"), command("context", "the window", "engine"), command("btw", "a side question", "engine", { takes_args: true })] });
    await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
    await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");

    await send(page, "/permissions");
    const permissions = page.getByRole("region", { name: "/permissions reply" });
    await permissions.getByRole("button", { name: "Take back: bash cargo test *" }).click();
    await expect(permissions.getByText(REVOKED)).toBeVisible();
    await expect(permissions.getByRole("button", { name: /^Take back: edit/ })).toBeFocused();
    await send(page, "/tasks");
    const tasks = page.getByRole("region", { name: "/tasks reply" });
    await tasks.getByRole("button", { name: "Stop: npm run dev" }).click();
    await expect(tasks.getByText("stopped", { exact: true })).toBeVisible();
    await expect(tasks.getByRole("button", { name: /^Stop: python3/ })).toBeFocused();
    await send(page, "/context");
    const context = page.getByRole("region", { name: "/context reply" });
    await expect(context.getByRole("row", { name: "tools (31) 9,870" })).toBeVisible();

    await send(page, `/btw ${QUESTION}`);
    const aside = page.getByRole("region", { name: "aside" });
    await expect(aside.getByText("2,310 tokens · gone when you reload the page")).toBeVisible();
    await expect(aside).toHaveCount(1);

    for (const box of [permissions, tasks, context, aside]) expect(await box.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(0);
    const found = await new AxeBuilder({ page }).include(".command-reply").withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"]).analyze();
    expect(found.violations.map((v) => `${v.id}: ${v.nodes[0]!.html}`)).toEqual([]);
    await page.screenshot({ path: info.outputPath("replies.png") });
  });

// CB2 (§3.3). The clipboard is a stand-in, so that no run changes the one of the machine.
test("/copy asks the browser inside the key's own event, and says when it refuses", async ({ page }) => {
  // the mock host answers with what it was sent
  const prompt = "Run:\n\n```sh\ncargo test\n```\n\u202edone";
  const plain = `echo: ${prompt.replace("\u202e", "")}`;
  await page.addInitScript(() => {
    const seen: [string, boolean][] = [];
    Object.assign(window, { seen, refuse: false });
    navigator.clipboard.writeText = async (text) => {
      seen.push([text, navigator.userActivation.isActive]);
      if ((window as unknown as { refuse: boolean }).refuse) throw new DOMException("no", "NotAllowedError");
    };
  });
  await installMockWire(page, { commands: [command("copy", "copy an answer", "frontend", { args: "[<n> | code]", busy: "now" })] });
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await send(page, prompt);
  await expect(page.getByRole("button", { name: "Copy the answer" })).toBeVisible();

  const reply = page.getByRole("region", { name: "/copy reply" });
  await send(page, "/copy");
  await expect(reply.last()).toContainText(`copied the last answer (${plain.length} characters); 1 control character removed`);
  await send(page, "/copy code");
  await expect(reply.last()).toContainText("copied the last code block of the last answer (10 characters)");
  await page.evaluate(() => Object.assign(window, { refuse: true }));
  await send(page, "/copy 1");
  await expect(reply.last()).toContainText("the browser did not allow it: use the Copy button");
  expect(await page.evaluate(() => (window as unknown as { seen: unknown }).seen)).toEqual([[plain, true], ["cargo test", true], [plain, true]]);
});
