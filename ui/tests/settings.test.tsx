// Settings (UI-DESIGN-2 §5.3, plan W5b): the section table covers every key the engine serves, search finds a row by
// its label and by its key, no value of a key-like field is ever drawn, and a save needs a person's gesture.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import { configData, settingsOptions } from "../e2e/settings-fixtures";
import { loadSettings, settingsData } from "../src/pages/settings/data";
import { saveSetting, snippetOf, SAVE_KEYS } from "../src/pages/settings/save";
import { findSettings } from "../src/pages/settings/search";
import { NOT_SHOWN, SECTIONS } from "../src/pages/settings/sections";
import { Settings } from "../src/pages/settings/Settings";
import { show } from "../src/pages/settings/Row";
import { start, controller } from "../src/start";
import { openPage, pages, type SettingsTab } from "../src/state/dialogs";
import { commandFor } from "../src/state/app";
import { emptySlot } from "../src/state/slot";
import { connection, slot, useStore } from "../src/state/store";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

// The keys the engine serves (`/config` data `settings`, S1): its scalar rows, its map prefixes and what it leaves out.
const source = readFileSync(join(process.cwd(), "..", "crates/hae-core/src/commands/config.rs"), "utf8");
const scalarBlock = source.slice(source.indexOf("const SCALARS"), source.indexOf("];", source.indexOf("const SCALARS")));
const scalars = [...scalarBlock.matchAll(/\(\s*"([a-z_.]+)",/g)].map((m) => m[1]!);
const settingsFn = source.slice(source.indexOf("fn settings(loaded"));
const prefixes = [...new Set([...settingsFn.matchAll(/format!\("([a-z_.]+)\.\{/g)].map((m) => m[1]!))];
// The engine's NOT_SHOWN keys, written by its own test (`every_config_key_is_a_row_or_not_shown`), not copied by hand.
const serverNotShown: string[] = JSON.parse(readFileSync(join(process.cwd(), "src/pages/settings/not-shown.gen.json"), "utf8"));

const rows = SECTIONS.flatMap((s) => s.rows);
const shown = rows.flatMap((r) => r.keys ?? []);
const covered = rows.flatMap((r) => r.covers ?? []);
const covers = (key: string) => shown.includes(key) || covered.some((c) => c === key || (c.endsWith(".*") && key.startsWith(c.slice(0, -1)) && !key.slice(c.length - 1).includes(".permission")) || c === key.replace(/^agent\.[^.]+\./, "agent.*."));

describe("the section table (Design §5.3.2)", () => {
  it("reads a real key list from the engine", () => {
    expect(scalars.length).toBeGreaterThan(50);
    expect(prefixes).toEqual(expect.arrayContaining(["providers", "models", "agent", "command", "mcp", "lsp.servers", "hooks"]));
    expect(serverNotShown).toEqual(expect.arrayContaining(["version", "permission", "tui.mouse"]));
  });

  it("every key the engine serves is a row, or not shown with a reason", () => {
    const missing = [...scalars, ...prefixes.map((p) => `${p}.x`), ...serverNotShown]
      .filter((k) => !covers(k) && !(k in NOT_SHOWN))
      .filter((k) => !(k.endsWith(".*.permission") && covered.includes(k)));
    expect(missing).toEqual([]);
  });

  it("the page's NOT_SHOWN is exactly the engine's, less what a row covers", () => {
    const engine = serverNotShown.filter((k) => !covers(k) && !(k.endsWith(".*.permission") && covered.includes(k))).sort();
    expect(Object.keys(NOT_SHOWN).sort()).toEqual(engine);
  });

  it("no row names a key the engine does not serve", () => {
    const stale = shown.filter((k) => !scalars.includes(k));
    expect(stale).toEqual([]);
  });

  it("every allowlisted key of S2 has a row with its control", () => {
    for (const key of SAVE_KEYS) {
      const row = rows.find((r) => r.save === key);
      expect(row, key).toBeDefined();
      expect(row!.control, key).toBeDefined();
    }
  });
});

describe("Find a setting", () => {
  it("finds a row by its label, by its config key and by its meaning", () => {
    expect(findSettings("compact long")[0]?.row.id).toBe("compaction.auto");
    expect(findSettings("knowledge.model.mode")[0]?.row.id).toBe("knowledge.model.mode");
    expect(findSettings("first byte")[0]?.section).toBe("providers");
    expect(findSettings("timeout").map((h) => h.row.id)).toEqual(expect.arrayContaining(["provider.connect_timeout_ms", "verify.timeout_ms"]));
    expect(findSettings("nothing like this")).toEqual([]);
  });
});

describe("values in words", () => {
  it("shows units, modes and key states, never a key", () => {
    expect(show("provider.connect_timeout_ms", 10000)).toBe("10 s");
    expect(show("tool_output.max_bytes", 51200)).toBe("50 KB");
    expect(show("knowledge.map_tokens", 600)).toBe("600 tokens");
    expect(show("tui.permission_mode", "accept-edits")).toBe("Accept edits");
    expect(show("tui.permission_mode", null)).toBe("Manual");
    expect(show("provider.api_key", { set: true, variable: "NVIDIA_API_KEY" })).toBe("Set");
    expect(show("knowledge.model.mode", "off")).toBe("Off");
    expect(snippetOf([["knowledge.model.mode", "off"]])).toBe(`"knowledge": { "model": { "mode": "off" } }`);
    expect(snippetOf([["tool_output.max_lines", 2000], ["tool_output.max_bytes", 51200]])).toBe(`"tool_output": { "max_lines": 2000, "max_bytes": 51200 }`);
  });
});

const frame = () => new Promise((r) => setTimeout(r, 30));

async function connect(options: MockWireOptions) {
  const mock = createMockWire(options);
  slot.setState(emptySlot); // the last test's slot belongs to its own mock wire

  await act(async () => {
    await start({
      location: { hash: `#pair=${MOCK_DEFAULTS.secret}`, pathname: "/", search: "", host: "127.0.0.1:53817" },
      history: { replaceState: () => {} },
      fetch: (async (_url: string, init: RequestInit) => {
        const { status, body } = mock.pair(String(init.body));
        return new Response(body, { status });
      }) as unknown as typeof fetch,
      socket: mockFactory(mock),
    });
    for (let i = 0; i < 50 && connection.getState().status !== "ready"; i++) await frame();
    await frame();
  });
  return mock;
}

async function settle(n = 8) {
  for (let i = 0; i < n; i++) {
    await act(async () => {
      await frame();
    });
  }
}

function Place() {
  const tab = useStore(pages, (s) => s.tab);
  return tab ? <Settings tab={tab} /> : null;
}

const PLANTED = "PLANTED-SECRET-9f8e7d";

describe("Settings against the mock wire", () => {
  afterEach(() => {
    controller?.stop();
    act(() => openPage(null));
    document.body.innerHTML = "";
  });

  it("draws no value of a key-like field, in any section, even when one is sent", async () => {
    // A server that (wrongly) sent values beside the names: the page still draws names and set / not set only.
    const leaky = structuredClone(configData);
    for (const s of leaky.settings as { key: string; value: unknown }[]) {
      if (s.key === "provider.api_key") s.value = { set: true, variable: "NVIDIA_API_KEY", value: PLANTED };
      if (s.key === "provider.headers") s.value = { Authorization: `Bearer ${PLANTED}` };
      if (s.key === "providers.nvidia") (s.value as Record<string, unknown>).api_key = { set: true, variable: "NVIDIA_API_KEY", key: PLANTED };
      if (s.key === "mcp.github") (s.value as Record<string, unknown>).headers = { Authorization: PLANTED };
    }
    await connect({ ...settingsOptions, settings: { ...settingsOptions.settings!, config: leaky } });
    act(() => openPage("settings", "overview"));
    const root = await mount(<Place />);
    await settle();
    for (const tab of SECTIONS.map((s) => s.id)) {
      act(() => openPage("settings", tab as SettingsTab));
      await settle(2);
      expect(root.textContent, tab).not.toContain(PLANTED);
      expect(root.innerHTML, tab).not.toContain(PLANTED);
    }
  });

  it("Overview says what needs the person, with origins; the rows carry their origin and the exact change", async () => {
    await connect(settingsOptions);
    act(() => openPage("settings", "overview"));
    const root = await mount(<Place />);
    await settle();
    const needs = root.querySelector('section[aria-labelledby="needs-h"]')!;
    expect(needs.textContent).toContain("openrouter has no key");
    expect(needs.textContent).toContain("Set OPENROUTER_API_KEY where hae serve runs");
    expect(needs.textContent).toContain("linear needs you to sign in");
    expect(needs.textContent).toContain("1 config warning");
    act(() => openPage("settings", "verify"));
    await settle(2);
    const row = root.querySelector('[data-row="verify.protected"]')!;
    expect(row.textContent).toContain("tests/**");
    expect(row.querySelector(".origin")?.textContent).toContain("Project");
    expect(row.querySelector(".how-text")?.textContent).toBe(`"verify": { "protected": ["tests/**"] }`);
  });

  it("a saved setting shows as the file's, with what this chat still uses; a new chat starts with it (UID-W7)", async () => {
    await connect(settingsOptions);
    act(() => openPage("settings", "permissions"));
    const root = await mount(<Place />);
    await settle();
    const row = () => root.querySelector('[data-row="tui.permission_mode"]')!;
    expect(row().querySelector(".this-chat")).toBeNull();
    // The save itself is S2's (gesture-checked in its own test); here the files change under an open chat.
    await act(async () => void (await commandFor(controller!, "config", 'set tui.permission_mode "accept-edits"')));
    await act(async () => loadSettings(controller!));
    await settle(2);
    expect(row().querySelector('[role="radio"][aria-checked="true"]')?.textContent).toBe("Accept edits");
    expect(row().querySelector(".origin")?.textContent).toContain("Your config");
    expect(row().querySelector(".this-chat")?.textContent).toBe("This chat still uses Manual");
    expect(slot.getState().mode).toBe("manual");
    const before = slot.getState().slot;
    await act(async () => controller!.newChat());
    expect(slot.getState().slot).not.toBe(before);
    expect(slot.getState().mode).toBe("accept-edits");
    await act(async () => loadSettings(controller!));
    await settle(2);
    expect(row().querySelector(".this-chat")).toBeNull();
  });

  it("an open Settings loads again from the new chat after New chat (T53-002)", async () => {
    await connect(settingsOptions);
    act(() => openPage("settings", "overview"));
    await mount(<Place />);
    await settle();
    const before = slot.getState().slot;
    // What a load sent to the chat being left looks like (the host refuses a detached slot's ops).
    act(() => settingsData.setState((s) => ({ ...s, errors: { config: "attach to the slot before sending it ops" } })));
    await act(async () => controller!.newChat());
    await settle();
    expect(slot.getState().slot).not.toBe(before);
    expect(settingsData.getState().errors).toEqual({});
  });

  it("a script's click on a control saves nothing", async () => {
    await connect(settingsOptions);
    act(() => openPage("settings", "code"));
    const root = await mount(<Place />);
    await settle();
    const lsp = root.querySelector<HTMLButtonElement>('[data-row="lsp.enabled"] [role="switch"]')!;
    expect(lsp.getAttribute("aria-checked")).toBe("false");
    act(() => lsp.click()); // not trusted
    await settle(3);
    expect(root.querySelector('[data-row="lsp.enabled"] [role="status"]')?.textContent).toContain("only a click or a key of yours");
    expect(root.querySelector('[data-row="lsp.enabled"] .origin')?.textContent).toContain("Default");
    expect((await saveSetting("lsp.enabled", true, { isTrusted: false })).saved).toBe(false);
  });
});
