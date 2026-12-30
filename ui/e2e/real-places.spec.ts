// SB5 on the real binary (SIDEBAR.md §2.2, D10): `hae serve` as the parent of its engines, and the page over it. The
// isolation is off, so that a parent serves on any free port; every home is temporary.
import { answer } from "./mock-provider";
import { connected, editor, expect, pair, send, test, transcript } from "./real-harness";

test.use({ serveOptions: { env: { HAE_ISOLATION: "off" } } });

test("started in a folder the page opens a chat there; a chat with no folder is beside it, and Ctrl+C keeps both", async ({ page, serve, provider }) => {
  provider.push(answer("The words of the project."), answer("The words of the home."));
  await pair(page, serve);
  // The bare address led to its place, and the secret after the # came along.
  await expect(page).toHaveURL(/[?&]place=[0-9a-f]{8}/);
  const chats = page.getByRole("navigation", { name: "Chats and places" });
  await expect(chats.getByRole("region", { name: "project", exact: true })).toBeVisible();
  await send(page, "Say something of the project");
  await expect(transcript(page)).toContainText("The words of the project.");

  await chats.getByRole("button", { name: "New chat", exact: true }).click();
  await expect(page).not.toHaveURL(/place=/);
  await expect(editor(page)).toBeEditable();
  await send(page, "Say something of the home");
  await expect(transcript(page)).toContainText("The words of the home.");

  // Back in the project, whose engine kept its chat.
  await chats.getByText("Say something of the project").click();
  await expect(transcript(page)).toContainText("The words of the project.");

  await serve.restart();
  await pair(page, serve);
  await chats.getByText("Say something of the home").click();
  await connected(page);
  await expect(transcript(page)).toContainText("The words of the home.");
});
