// TM4 on the real binary (TERMINAL-PANE.md §12.4): a shell of a temporary HOME under the chat, through the real
// pseudo-terminal, socket and policies. On one of `hae serve`'s own sixteen ports: with the
// isolation on, it offers terminals nowhere else (D2, TM3b).
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { answer } from "./mock-provider";
import { connected, editor, expect, pair, send, test, transcript, watch } from "./real-harness";

test.use({ serveOptions: { ownPort: true } });

const PROMPT = "ready> ";
const dock = (page: Page) => page.getByRole("region", { name: "Terminal", exact: true });
const screen = (page: Page) => page.frameLocator("iframe.tm-frame:not(.tm-behind)");
const rows = (page: Page) => screen(page).locator(".xterm-rows");
const typing = (page: Page) => screen(page).getByRole("textbox");
const run = async (page: Page, line: string) => {
  await page.keyboard.type(line);
  await page.keyboard.press("Enter");
};
/** The lines on the screen, without the blank ends. */
const lines = async (page: Page) => (await rows(page).locator(":scope > div").allInnerTexts()).map((l) => l.replace(/\u00a0/g, " ").trimEnd());

test.beforeEach(({ serve }) => writeFileSync(join(serve.home, ".profile"), `PS1='${PROMPT}'\n`));

async function opened(page: Page): Promise<void> {
  await page.keyboard.press("Control+`");
  const ask = page.getByRole("dialog", { name: "Open a terminal on this computer?" });
  await ask.getByRole("button", { name: "Open terminal" }).click();
  await expect(rows(page)).toContainText(PROMPT.trim());
  await expect(typing(page)).toBeFocused();
}

test("echo, vim, a resize, exit; and no policy is broken", async ({ page, serve }) => {
  const seen = await watch(page, serve.url);
  const said: string[] = [];
  page.on("console", (m) => /Content.Security.Policy|Trusted/i.test(m.text()) && said.push(m.text()));
  await pair(page, serve);
  await opened(page);
  await expect.poll(() => serve.stderr).toContain("a paired browser opened a terminal, a shell of your account.");
  await run(page, "echo $((40+2)) here; pwd");
  await expect.poll(() => lines(page)).toContain("42 here");
  expect((await lines(page)).some((l) => l.endsWith("/project"))).toBe(true);

  await run(page, "stty size");
  const size = async () => (await lines(page)).findLast((l) => /^\d+ \d+$/.test(l));
  await expect.poll(size).toBeTruthy();
  const before = await size();
  await page.setViewportSize({ width: 1000, height: 900 });
  await expect
    .poll(async () => {
      await run(page, "clear; stty size");
      await page.waitForTimeout(200);
      return size();
    })
    .not.toBe(before);
  const [high, wide] = (await size())!.split(" ").map(Number);
  expect(await rows(page).locator(":scope > div").count()).toBe(high);
  await run(page, "clear; printf '%*s|\\n' $(($(stty size | cut -d' ' -f2) - 1)) x");
  // a line as long as the terminal is wide fills one row
  await expect.poll(async () => (await lines(page)).find((l) => /x\|$/.test(l) && !l.includes("printf"))?.length).toBe(wide);

  await run(page, "vim -u NONE -i NONE -n");
  await expect.poll(async () => (await lines(page)).filter((l) => l === "~").length).toBeGreaterThan(3);
  await page.keyboard.type("ihello from vim");
  await page.keyboard.press("Escape");
  await expect(rows(page)).toContainText("hello from vim");
  await run(page, ":q!");
  await expect.poll(async () => (await lines(page)).filter((l) => l === "~").length).toBe(0);

  await run(page, "exit 3");
  await expect(dock(page).locator(".tm-foot")).toContainText("This terminal ended (exit 3).");
  await dock(page).getByRole("button", { name: "Start a new one here" }).click();
  await expect(typing(page)).toBeFocused();
  await expect(rows(page)).toContainText(PROMPT.trim());

  expect(seen.remote).toEqual([]);
  for (const f of page.frames()) expect(await f.evaluate(() => (window as unknown as { violations: string[] }).violations)).toEqual([]);
  expect(said).toEqual([]);
});

test("a reload brings it back with its output, a second tab takes it, and back", async ({ page, serve, context }) => {
  await pair(page, serve);
  await opened(page);
  await run(page, "echo kept-$((1+1))");
  await expect.poll(() => lines(page)).toContain("kept-2");
  await page.reload();
  await connected(page);
  await expect.poll(() => lines(page)).toContain("kept-2");
  await screen(page).locator(".xterm-screen").click();
  await run(page, "echo after-$((2+2))");
  await expect.poll(() => lines(page)).toContain("after-4");

  const other = await context.newPage();
  await other.goto(serve.url);
  await connected(other);
  await expect(dock(other)).toBeHidden(); // another page's terminal does not open the dock
  await other.keyboard.press("Control+`");
  await dock(other).getByRole("button", { name: "Show it here" }).click();
  await expect.poll(() => lines(other)).toContain("after-4");
  await expect(dock(page).getByText("This terminal is showing in another tab.")).toBeVisible();
  await run(other, "echo there-$((3+3))");
  await expect.poll(() => lines(other)).toContain("there-6");
  await other.close();
  await dock(page).getByRole("button", { name: "Show it here" }).click();
  await expect.poll(() => lines(page)).toContain("there-6");
});

test("what a program prints can only draw: no clipboard, no answer it chose, no hidden link (R8)", async ({ page, serve, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await pair(page, serve);
  await opened(page);
  await typing(page).evaluate(() => navigator.clipboard.writeText("mine"));
  // each reads what the emulator answers within half a second, and prints it as text
  writeFileSync(
    join(serve.project, "ask.sh"),
    `stty raw -echo min 0 time 5
ask() { printf "$2"; r=$(dd bs=200 count=1 2>/dev/null | od -An -c | tr -d ' \\n'); printf '%s=[%s]\\r\\n' "$1" "$r"; }
ask clipboard '\\033]52;c;ZXZpbA==\\007'
ask clipread '\\033]52;c;?\\007'
ask title '\\033]0;evil;id\\007\\033[21t'
ask icon '\\033]1;evil\\007\\033[20t'
ask cursor '\\033[6n'
stty sane
printf '\\033]8;;https://real.example/x\\007https://bank.example\\033]8;;\\007\\r\\n'
echo done-asking
`,
  );
  await run(page, "clear; sh ./ask.sh");
  await expect.poll(() => lines(page), { timeout: 20_000 }).toContain("done-asking");
  const got = await lines(page);
  for (const name of ["clipboard", "clipread", "title", "icon"]) expect(got).toContain(`${name}=[]`);
  // the control: this one the emulator does answer, so the four above were asked for real
  expect(got.find((l) => l.startsWith("cursor="))).toMatch(/^cursor=\[033\[\d+;\d+R\]$/);
  expect(got.at(-1) === PROMPT.trim() || got.includes(PROMPT.trim())).toBe(true);
  expect(await typing(page).evaluate(() => navigator.clipboard.readText())).toBe("mine");

  const link = screen(page).locator(".xterm-rows > div", { hasText: "bank.example" }).last();
  const at = { position: { x: 60, y: 7 }, force: true };
  await link.hover(at);
  await link.click({ ...at, modifiers: ["ControlOrMeta"] });
  const ask = page.getByRole("dialog", { name: "Open this link?" });
  await expect(ask).toContainText("https://real.example/x");
  await expect(ask).not.toContainText("bank.example");
  await ask.getByRole("button", { name: "Cancel" }).click();
  // The focus is back about 20 ms after the click (measured, TM5.md): before a person's next key, not before this test's.
  await expect(typing(page)).toBeFocused();

  // the answers in a replay are not typed into the shell of now
  await run(page, "clear; printf '\\033[6n\\033[c'; sleep 1; clear; echo asked");
  await page.waitForTimeout(1500);
  await page.keyboard.press("Control+u");
  await page.reload();
  await connected(page);
  await expect.poll(() => lines(page)).toContain("asked");
  await screen(page).locator(".xterm-screen").click();
  await run(page, "echo clean-$((5+5))");
  await expect.poll(() => lines(page)).toContain("clean-10");
});

test("a flood is drawn to its end and Ctrl+C stops one", async ({ page, serve }) => {
  await pair(page, serve);
  await opened(page);
  await run(page, "i=0; while [ $i -lt 40 ]; do seq 100000 120000; i=$((i+1)); done; echo all-$((7*7))");
  await expect.poll(() => lines(page), { timeout: 40_000 }).toContain("all-49");
  await run(page, "yes");
  await expect.poll(async () => (await lines(page)).filter((l) => l === "y").length).toBeGreaterThan(3);
  await page.keyboard.press("Control+c");
  await run(page, "clear; echo stopped-$((8*8))");
  await expect.poll(() => lines(page), { timeout: 20_000 }).toContain("stopped-64");
});

test("TM5: a proposed command waits at the prompt, greyed while a program runs; its output goes to the model as an attachment", async ({ page, serve, provider }) => {
  provider.push(answer("Run this:\n\n```sh\necho put-$((6*7)); sleep 3\n```\n"), answer("It is 42."));
  await pair(page, serve);
  await opened(page);
  await send(page, "What do I run?");
  const put = transcript(page).getByRole("button", { name: "Put in terminal" });
  await expect(put).not.toHaveAttribute("aria-disabled");
  await put.click();
  await expect(typing(page)).toBeFocused();
  await expect(rows(page)).toContainText("echo put-$((6*7)); sleep 3");
  await page.waitForTimeout(500);
  expect(await lines(page)).not.toContain("put-42"); // not run
  await page.keyboard.press("Enter");
  await expect.poll(() => lines(page)).toContain("put-42");
  await expect(put).toHaveAttribute("title", /^Your terminal is running a program/);
  await expect(put).not.toHaveAttribute("aria-disabled", { timeout: 10_000 });

  await screen(page).locator(".xterm-rows > div", { hasText: /^put-42/ }).click({ clickCount: 3, position: { x: 20, y: 7 }, force: true });
  await dock(page).getByRole("button", { name: "Send to chat" }).click();
  await page.getByRole("dialog", { name: "Send this to the chat?" }).getByRole("button", { name: "Attach" }).click();
  await expect(page.locator(".att-chip")).toContainText(/terminal-1\.txt 6 B/);
  await expect(editor(page)).toBeFocused();
  await send(page, "What is it?");
  await expect(transcript(page)).toContainText("It is 42.");
  const got = JSON.stringify(provider.requests.at(-1));
  expect(got).toContain("terminal-1.txt");
  expect(got).toContain("put-42");
});
