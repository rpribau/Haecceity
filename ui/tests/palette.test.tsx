// The palette (UI-DESIGN-2 §5, principle 7): chats, settings and actions in groups, ↑ ↓ Enter, a project's command
// never offered (its text was chosen by the repository), model and project text as text, and the third-party
// licences of UI.md §8 still one step away (they were in Help): same origin, a new tab, no referrer.
import { act } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { CommandInfo } from "../src/gen";
import { app } from "../src/state/app";
import { pages } from "../src/state/dialogs";
import { settingsLanding } from "../src/pages/settings/search";
import { Palette, settingsResults } from "../src/views/Palette";
import { mount } from "./render-helpers";

const command = (name: string, summary: string, extra: Partial<CommandInfo> = {}): CommandInfo => ({
  name,
  aliases: [],
  summary,
  args: "",
  takes_args: false,
  group: "session",
  run: "engine",
  source: "builtin",
  project: false,
  busy: "wait",
  hidden: false,
  ...extra,
});

const COMMANDS = [
  command("status", "session status"),
  command("deploy", "deploy the app <b>now</b>", { project: true, source: "custom" }),
  command("queue", "list the queued prompts", { hidden: true }),
];

async function type(root: HTMLElement, text: string) {
  const input = root.querySelector<HTMLInputElement>('input[role="combobox"]')!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, text);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  return input;
}

async function key(input: HTMLElement, k: string) {
  await act(async () => {
    input.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true }));
  });
}

const options = (root: HTMLElement) => [...root.querySelectorAll('[role="option"]')].map((o) => o.textContent);

afterEach(() => {
  vi.restoreAllMocks();
  app.setState({ sessions: [] });
  pages.setState((s) => ({ ...s, page: "chat", tab: null }));
});

describe("Palette", () => {
  it("lists chats and actions in groups, never a project's or a hidden command, model text as text", async () => {
    app.setState({ sessions: [{ id: "s1", title: "Fix the <b>flaky</b> test", updated_ms: 1, created_ms: 1, model: "m" }] });
    const root = await mount(<Palette commands={COMMANDS} onClose={() => {}} />);
    expect(root.querySelector('[role="listbox"]')).not.toBeNull();
    const groups = [...root.querySelectorAll('[role="group"]')].map((g) => g.getAttribute("aria-labelledby"));
    expect(groups).toEqual(["palette-g-Chats", "palette-g-Do"]);
    expect(options(root)[0]).toBe("Fix the <b>flaky</b> test");
    expect(root.querySelector("b")).toBeNull();
    const input = await type(root, "de");
    expect(options(root).join(" ")).not.toContain("deploy");
    await type(root, "queued");
    expect(options(root)).toEqual([]);
    expect(root.textContent).toContain("Nothing matches");
    await type(root, "status");
    expect(options(root)).toEqual(["session status/status"]);
    expect(input.getAttribute("aria-activedescendant")).toBe("palette-0");
  });

  it("moves with the arrows and opens with Enter, then asks to close", async () => {
    const onClose = vi.fn();
    const root = await mount(<Palette commands={[]} onClose={onClose} />);
    const input = await type(root, "settings");
    expect(options(root)[0]).toBe("Settings");
    await key(input, "ArrowDown");
    await key(input, "ArrowUp");
    expect(input.getAttribute("aria-activedescendant")).toBe("palette-0");
    await key(input, "Enter");
    expect(onClose).toHaveBeenCalledOnce();
    expect(pages.getState()).toMatchObject({ page: "settings", tab: "overview" });
  });

  it("keeps the highlighted row while chats arrive above it, so Enter opens what the person saw (UID-W7)", async () => {
    const onClose = vi.fn();
    const root = await mount(<Palette commands={[]} onClose={onClose} />);
    const input = await type(root, "settings");
    expect(options(root)[0]).toBe("Settings");
    // The server's chat search answers after a pause: a chat that matches goes above the actions (the store
    // notifies on the next frame).
    await act(async () => {
      app.setState({ sessions: [{ id: "s9", title: "settings rework", updated_ms: 1, created_ms: 1, model: "m" }] });
      await new Promise((r) => setTimeout(r, 40));
    });
    expect(options(root)[0]).toBe("settings rework");
    const active = input.getAttribute("aria-activedescendant")!;
    expect(root.querySelector(`#${active}`)?.textContent).toBe("Settings");
    await key(input, "Enter");
    expect(pages.getState()).toMatchObject({ page: "settings", tab: "overview" });
  });

  it("finds a Settings section by its name and its id, and lands on it", async () => {
    expect(settingsResults("mcp")[0]?.label).toBe("Connections (MCP servers)");
    expect(settingsResults("")).toEqual([]);
    settingsResults("keys")[0]!.run();
    expect(pages.getState()).toMatchObject({ page: "settings", tab: "providers" });
  });

  it("finds a setting row by its config key and lands on that row (W5b)", () => {
    const hit = settingsResults("compaction.auto").find((r) => r.where === "compaction.auto");
    expect(hit).toBeDefined();
    hit!.run();
    expect(pages.getState()).toMatchObject({ page: "settings", tab: "memory" });
    expect(settingsLanding.getState()).toEqual({ section: "memory", row: "compaction.auto" });
  });

  it("opens the third-party licences at /licenses.txt in a new tab without a referrer", async () => {
    const open = vi.spyOn(window, "open").mockReturnValue(null);
    const root = await mount(<Palette commands={[]} onClose={() => {}} />);
    const input = await type(root, "licences");
    await key(input, "Enter");
    expect(open).toHaveBeenCalledWith("/licenses.txt", "_blank", "noopener,noreferrer");
  });
});
