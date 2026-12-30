// P4 (map-SETTINGS §4): code helpers, skills and plugins, connections and the terminal's keys, one case a row, named by
// its key: a row that saves writes the person's change (a script's click writes nothing), one that asks draws the
// host's confirmation and writes nothing before it, a read-only one has no control. Then the sheets, the forms, the
// keys and installing a skill. No host, GitHub or skills.sh is contacted: the host and `skills/install` are pretend.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import { configData, hostFixture, settingsOptions } from "../e2e/settings-fixtures";
import type { HostRowFixture } from "../e2e/settings-host";
import { BUILT_IN_SERVERS } from "../src/pages/settings/code/LanguageServers";
import { loadSettings, settingsData } from "../src/pages/settings/data";
import { notes, pending } from "../src/pages/settings/save";
import { Settings } from "../src/pages/settings/Settings";
import { closeSheet } from "../src/pages/settings/sheet";
import { ACTIONS, knownKeys, pressed } from "../src/pages/settings/terminal/Keys";
import { openServers, serverView } from "../src/pages/settings/tools/servers";
import { controller, start } from "../src/start";
import { openPage, type SettingsTab } from "../src/state/dialogs";
import { emptySlot } from "../src/state/slot";
import { connection, slot } from "../src/state/store";
import type { SkillInstallParams, SkillInstallResult } from "../src/gen";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

let trustAll = true;
vi.mock("../src/dialogs/gesture", async (orig) => {
  const real = await orig<typeof import("../src/dialogs/gesture")>();
  return { ...real, trustedOk: () => trustAll, pointerOk: () => trustAll };
});

const installs: SkillInstallParams[] = [];
let answer: (p: SkillInstallParams) => Promise<SkillInstallResult> = () => Promise.reject(new Error("not set"));
const sets: unknown[] = [];
vi.mock("../src/wire/client", async (orig) => {
  const real = await orig<typeof import("../src/wire/client")>();
  return {
    ...real,
    skillInstall: (_c: unknown, p: SkillInstallParams) => (installs.push(p), answer(p)),
    settingsSet: (c: Parameters<typeof real.settingsSet>[0], p: Parameters<typeof real.settingsSet>[1]) => (sets.push(p.changes), real.settingsSet(c, p)),
  };
});

const text = { kind: "text", max: 2000 } as const;
const int = (min: number, max: number, unit: "ms" | "none" = "ms") => ({ kind: "int", min, max, unit }) as const;
const list = { kind: "list", max: 64, item_max: 256 } as const;
const bool = { kind: "bool" } as const;
const mine = <T extends HostRowFixture>(r: T): T => ({ origin: "user", mine: r.value, ...r });
const confirmed = <T extends HostRowFixture>(r: T): T => ({ class: "confirmed", ...r });
const path = (key: string) => key.split(".");

const hook = (name: string, field: string, value: HostRowFixture["value"], kind: HostRowFixture["kind"], extra: Partial<HostRowFixture> = {}): HostRowFixture =>
  ({ key: `hooks.${name}.${field}`, pattern: `hooks.*.${field}`, path: ["hooks", name, field], kind, value, default: field === "enabled" ? true : null, origin: "user", mine: value, class: "confirmed", ...extra }) as HostRowFixture;
const hookRows = (name: string, over: Partial<HostRowFixture> = {}) => [
  hook(name, "event", "pre_tool", { kind: "choice", values: ["session_start", "pre_tool", "post_tool", "turn_end"] }, over),
  hook(name, "command", "cargo fmt", text, over),
  hook(name, "tools", ["edit"], list, over),
  hook(name, "timeout_ms", 30000, int(1000, 3_600_000), { class: "direct", ...over }),
  hook(name, "enabled", true, bool, over),
];
const oauth = (field: string, value: HostRowFixture["value"], kind: HostRowFixture["kind"]) => confirmed({ key: `mcp.docs.oauth.${field}`, pattern: `mcp.*.oauth.${field}`, path: ["mcp", "docs", "oauth", field], kind, value, default: null }) as HostRowFixture;

const rows: HostRowFixture[] = [
  { key: "lsp.enabled", kind: bool, value: true, default: true },
  { key: "lsp.wait_ms", kind: int(1000, 60_000), value: 5000, default: 5000 },
  ...hookRows("fmt"),
  ...hookRows("theirs", { origin: "project", mine: undefined }),
  mine({ key: "lsp.servers.zls.enabled", pattern: "lsp.servers.*.enabled", kind: bool, value: true, default: true }),
  confirmed(mine({ key: "lsp.servers.zls.command", pattern: "lsp.servers.*.command", kind: { kind: "words", max: 32 }, value: ["zls"], default: null })),
  mine({ key: "lsp.servers.zls.extensions", pattern: "lsp.servers.*.extensions", kind: list, value: ["zig"], default: null }),
  { key: "lsp.servers.zls.env", pattern: "lsp.servers.*.env", kind: { kind: "secret_map", max: 32 }, value: ["ZLS_TOKEN"], default: null, class: "never", why: "This version shows a language server's variables and does not change them.", unset: [] },
  { key: "lsp.servers.zls.initialization", pattern: "lsp.servers.*.initialization", kind: { kind: "opaque" }, value: { a: { b: 1 } }, default: null, class: "never", why: "This value has parts this page does not edit." },
  confirmed({ key: "skills.paths", kind: list, value: [], default: [] }),
  confirmed({ key: "plugins.paths", kind: list, value: [], default: [] }),
  confirmed({ key: "plugins.disabled", kind: list, value: ["off-one", "gone"], default: [], mine: ["off-one", "gone"], origin: "user", classOf: (old, next) => ((old as string[]).some((x) => !(next as string[]).includes(x)) ? "confirmed" : "direct") }),
  { key: "mcp.docs.type", pattern: "mcp.*.type", path: path("mcp.docs.type"), kind: text, value: "remote", default: null, origin: "mcp_list", class: "never" },
  { key: "mcp.docs.url", pattern: "mcp.*.url", path: path("mcp.docs.url"), kind: text, value: "https://docs.example/…", default: null, origin: "mcp_list", class: "never" },
  oauth("client_id", null, text),
  oauth("client_metadata_url", null, { kind: "text", max: 2048 }),
  oauth("callback_port", null, int(1024, 65535, "none")),
  oauth("scope", null, { kind: "text", max: 512 }),
  { key: "mcp.docs.timeout_ms", pattern: "mcp.*.timeout_ms", path: path("mcp.docs.timeout_ms"), kind: int(1000, 3_600_000), value: 20000, default: null, class: "never", why: "An older setting for both waits. Wait to start and Wait for a tool are used first." },
  { key: "mcp_catalog.enabled", kind: bool, value: true, default: true },
  confirmed({ key: "mcp_catalog.url", kind: { kind: "text", max: 2048 }, value: null, default: null }),
  { key: "tui.keybinds", kind: { kind: "map", max: 128 }, value: {}, default: {}, applies: "next_start" },
];

const field = (name: string, kind: HostRowFixture["kind"], cls: "direct" | "confirmed" | "never" = "direct") => ({ name, kind, class: cls, required: name === "command" });
const options: MockWireOptions = {
  ...settingsOptions,
  settings: {
    ...settingsOptions.settings!,
    config: {
      ...configData,
      extensions: [
        { kind: "hook", name: "theirs", origin: "project", status: "needs approval" },
        { kind: "plugin", name: "good", origin: "user", status: "ok" },
        { kind: "plugin", name: "off-one", origin: "user", status: "disabled" },
      ],
    },
  },
  settingsHost: {
    ...hostFixture,
    rows,
    maps: [{ key: "lsp.servers", path: ["lsp", "servers"], ids: ["zls"], fields: [field("enabled", bool), field("command", { kind: "words", max: 32 }, "confirmed"), field("extensions", list), field("env", { kind: "secret_map", max: 32 }, "never"), field("initialization", { kind: "opaque" }, "never")], id: "name", add: "confirmed", page: true }],
    entries: [{ map: "hooks", rows: () => [], view: (name) => ({ title: `Add the hook ${name}?`, means: ["It runs on this computer."], lines: [] }) }],
  },
};

const frame = () => new Promise((r) => setTimeout(r, 30));
async function settle(n = 4) {
  for (let i = 0; i < n; i++) await act(async () => void (await frame()));
}

async function open(tab: SettingsTab) {
  const wire = createMockWire(options);
  slot.setState(emptySlot);
  settingsData.setState((s) => ({ ...s, host: null, loaded: false }));
  notes.setState({});
  pending.setState({ current: null });
  closeSheet();
  serverView.setState((s) => ({ ...s, screen: null, name: null }));
  sets.length = 0;
  installs.length = 0;
  await act(async () => {
    await start({
      location: { hash: `#pair=${MOCK_DEFAULTS.secret}`, pathname: "/", search: "", host: "127.0.0.1:53817" },
      history: { replaceState: () => {} },
      fetch: (async (_url: string, init: RequestInit) => {
        const { status, body } = wire.pair(String(init.body));
        return new Response(body, { status });
      }) as unknown as typeof fetch,
      socket: mockFactory(wire),
    });
    for (let i = 0; i < 50 && connection.getState().status !== "ready"; i++) await frame();
    openPage("settings", tab);
    await loadSettings(controller!);
  });
  const root = await mount(<Settings tab={tab} />);
  await settle();
  return { wire, root, writes: () => wire.settingsHost!.writes };
}

const button = (el: Element, name: string) => [...el.querySelectorAll("button")].find((b) => (b.getAttribute("aria-label") ?? b.textContent?.trim()) === name)!;
const click = async (el: Element) => {
  act(() => (el as HTMLElement).click());
  await settle();
};
const type = (el: Element, value: string) =>
  act(() => {
    const proto = el instanceof HTMLSelectElement ? HTMLSelectElement : HTMLInputElement;
    Object.getOwnPropertyDescriptor(proto.prototype, "value")!.set!.call(el, value);
    el.dispatchEvent(new Event(el instanceof HTMLSelectElement ? "change" : "input", { bubbles: true }));
  });
const enter = async (el: Element) => {
  act(() => void el.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
  await settle();
};
const row = (root: Element, id: string) => root.querySelector<HTMLElement>(`[data-row="${id}"]`)!;
const field1 = (root: Element, id: string) => row(root, id).querySelector("input")!;
const typeEnter = async (root: Element, id: string, value: string) => {
  type(field1(root, id), value);
  await enter(field1(root, id));
};
const addTo = async (root: Element, id: string, label: string, value: string) => {
  type(row(root, id).querySelector(`input[aria-label="Add to ${label}"]`)!, value);
  await click(button(row(root, id), "Add"));
};
const sheetOf = async (root: Element, name: string) => click([...root.querySelectorAll<HTMLButtonElement>(".st-link")].find((b) => b.textContent === name)!);
const hooksSheet = (root: Element) => sheetOf(root, "fmt");
const zlsSheet = (root: Element) => sheetOf(root, "zls");
const serverSheet = async () => {
  act(() => openServers("server", "docs"));
  await settle();
};

afterEach(() => {
  controller?.stop();
  trustAll = true;
  act(() => openPage(null));
  document.body.innerHTML = "";
});

interface Case {
  tab: SettingsTab;
  key: string;
  go?: (root: Element) => Promise<unknown>;
  act: (root: Element) => Promise<unknown>;
  value: unknown;
}

const saves: Case[] = [
  { tab: "code", key: "lsp.wait_ms", act: (r) => typeEnter(r, "lsp.wait_ms", "9"), value: 9000 },
  { tab: "code", key: "hooks.fmt.timeout_ms", go: hooksSheet, act: (r) => typeEnter(r, "hook-timeout", "90"), value: 90000 },
  { tab: "code", key: "lsp.servers.zls.enabled", go: zlsSheet, act: (r) => click(row(r, "lsp-enabled").querySelector('[role="switch"]')!), value: false },
  { tab: "code", key: "lsp.servers.zls.extensions", go: zlsSheet, act: (r) => addTo(r, "lsp-extensions", "File endings", "zon"), value: ["zig", "zon"] },
  { tab: "terminal", key: "tui.keybinds", act: async (r) => {
    await click(button(r, "Change the keys for Send"));
    await click(button(r, "Type it instead"));
    type(r.querySelector('input[aria-label="Keys for Send"]')!, "ctrl+enter");
    await click(button(r, "Save"));
  }, value: { input_submit: "ctrl+enter" } },
];

const asks: Case[] = [
  { tab: "code", key: "hooks.fmt.event", go: hooksSheet, act: (r) => click(button(row(r, "hook-event"), "When a chat starts")), value: "session_start" },
  { tab: "code", key: "hooks.fmt.command", go: hooksSheet, act: (r) => typeEnter(r, "hook-command", "make fmt"), value: "make fmt" },
  { tab: "code", key: "hooks.fmt.tools", go: hooksSheet, act: (r) => addTo(r, "hook-tools", "Only around these tools", "write"), value: ["edit", "write"] },
  { tab: "code", key: "hooks.fmt.enabled", go: hooksSheet, act: (r) => click(row(r, "hook-enabled").querySelector('[role="switch"]')!), value: false },
  { tab: "skills", key: "skills.paths", act: (r) => addTo(r, "skills.paths", "More skill folders", "~/my-skills"), value: ["~/my-skills"] },
  { tab: "skills", key: "plugins.paths", act: (r) => addTo(r, "plugins.paths", "More plugin folders", "~/my-plugins"), value: ["~/my-plugins"] },
  { tab: "skills", key: "plugins.disabled", act: (r) => click(button(r, "Use the plugin off-one")), value: ["gone"] },
  { tab: "connections", key: "mcp.docs.oauth.client_id", go: serverSheet, act: (r) => typeEnter(r, "srv-oauth", "my-app"), value: "my-app" },
  { tab: "connections", key: "mcp.docs.oauth.client_metadata_url", go: serverSheet, act: (r) => typeEnter(r, "srv-oauth-meta", "https://app.example/meta.json"), value: "https://app.example/meta.json" },
  { tab: "connections", key: "mcp.docs.oauth.callback_port", go: serverSheet, act: (r) => typeEnter(r, "srv-oauth-port", "8765"), value: 8765 },
  { tab: "connections", key: "mcp.docs.oauth.scope", go: serverSheet, act: (r) => typeEnter(r, "srv-oauth-scope", "read"), value: "read" },
  { tab: "connections", key: "mcp_catalog.url", act: (r) => typeEnter(r, "mcp_catalog.url", "https://registry.example"), value: "https://registry.example" },
];

describe("saves: a person's change is written, a script's is not", () => {
  it.each(saves)("$key", async (c) => {
    const { root, writes } = await open(c.tab);
    await c.go?.(root);
    trustAll = false;
    await c.act(root);
    expect(writes()).toEqual([]);
    trustAll = true;
    await c.act(root);
    expect(writes()).toEqual([{ key: c.key, value: c.value, confirmed: false }]);
  });
});

describe("asks: the host's confirmation, and nothing written before it", () => {
  it.each(asks)("$key", async (c) => {
    const { root, writes } = await open(c.tab);
    await c.go?.(root);
    trustAll = false;
    await c.act(root);
    expect([writes(), pending.getState().current]).toEqual([[], null]);
    trustAll = true;
    await c.act(root);
    expect(writes()).toEqual([]);
    expect(pending.getState().current?.changes).toMatchObject([{ row: { key: c.key }, value: c.value }]);
  });
});

describe("read only: no control, and why", () => {
  it("lsp.servers.*.command: a program already set is shown, not changed in place", async () => {
    const { root } = await open("code");
    await zlsSheet(root);
    expect(row(root, "lsp-command").textContent).toContain("remove it and add it again");
    expect(row(root, "lsp-command").querySelector("input")).toBeNull();
  });

  it("lsp.servers.*.env and lsp.servers.*.initialization: shown with their sentences", async () => {
    const { root } = await open("code");
    await zlsSheet(root);
    expect(row(root, "lsp-env").textContent).toContain("ZLS_TOKEN");
    expect(row(root, "lsp-env").textContent).toContain("does not change them");
    expect(row(root, "lsp-init").textContent).toContain("This value has parts this page does not edit.");
    for (const id of ["lsp-env", "lsp-init"]) expect(row(root, id).querySelector(".sc input, .sc button")).toBeNull();
  });

  it("mcp.*.timeout_ms: only when set, with the sentence of the two waits", async () => {
    const { root } = await open("connections");
    await serverSheet();
    expect(row(root, "srv-wait-old").textContent).toContain("used first");
    expect(row(root, "srv-wait-old").querySelector(".sc input")).toBeNull();
  });

  it("no row of P4 says it is not in the page yet", async () => {
    for (const tab of ["code", "skills", "connections", "terminal"] as const) {
      const { root } = await open(tab);
      expect(root.querySelector(".soon-tag"), tab).toBeNull();
      controller?.stop();
      document.body.innerHTML = "";
    }
  });
});

describe("hooks and language servers", () => {
  it("a project's hook is listed with Review and is not opened", async () => {
    const { root } = await open("code");
    const li = [...root.querySelectorAll('[aria-label="Hooks"] li')].find((x) => x.textContent!.includes("theirs"))!;
    expect(li.textContent).toContain("It waits in Review.");
    expect(li.querySelector(".st-link")).toBeNull();
    expect(button(li, "Review theirs")).toBeDefined();
  });

  it("a new hook is sent whole on Next, and the form says it runs with no further question", async () => {
    const { root } = await open("code");
    await click(button(root, "Add a hook"));
    expect(root.textContent).toContain("runs with no further question");
    await click(button(root, "Next"));
    expect(root.querySelector('[role="alert"]')?.textContent).toContain("a name");
    type(root.querySelector("#hook-name")!, "fmt");
    await click(button(root, "Next"));
    expect(root.querySelector('[role="alert"]')?.textContent).toContain("already");
    type(root.querySelector("#hook-name")!, "check");
    type(root.querySelector("#hook-command")!, "make check");
    type(root.querySelector("#hook-tools")!, "edit, write");
    await click(button(root, "Next"));
    expect(sets.at(-1)).toEqual([{ path: ["hooks", "check"], h: "absent", value: { event: "pre_tool", command: "make check", tools: ["edit", "write"] } }]);
    expect(pending.getState().current?.view.title).toBe("Add the hook check?");
  });

  it("a new language server needs a program and file endings, and is sent as words", async () => {
    const { root } = await open("code");
    await click(button(root, "Add a language server"));
    type(root.querySelector("#lsp-name")!, "nil");
    type(root.querySelector("#lsp-program")!, "nil");
    await click(button(root, "Next"));
    expect(root.querySelector('[role="alert"]')?.textContent).toContain("file endings");
    type(root.querySelector("#lsp-endings")!, ".nix, ncl");
    await click(button(root, "Next"));
    expect(sets.at(-1)).toEqual([{ path: ["lsp", "servers", "nil"], h: "absent", value: { command: ["nil"], extensions: ["nix", "ncl"] } }]);
  });

  it("a built-in server is on until turned off, and turning it off writes its switch alone", async () => {
    const { root } = await open("code");
    const sw = button(root, "Use gopls");
    expect(sw.getAttribute("aria-checked")).toBe("true");
    await click(sw);
    expect(sets.at(-1)).toEqual([{ path: ["lsp", "servers", "gopls", "enabled"], h: "absent", value: false }]);
  });

  it("Remove closes the server's sheet, also once the list no longer holds it", async () => {
    const { root } = await open("code");
    await zlsSheet(root);
    await click(button(root, "Remove zls"));
    // The host's next answer no longer holds it, and then the write is said.
    act(() => settingsData.setState((s) => ({ ...s, host: { ...s.host!, rows: s.host!.rows.filter((r) => !r.key.startsWith("lsp.servers.zls.")), maps: s.host!.maps.map((m) => ({ ...m, ids: [] })) } })));
    act(() => notes.setState({ "lsp.servers.zls": { kind: "saved" } as never }));
    await settle();
    expect(row(root, "lsp-enabled")).toBeNull();
    expect(button(root, "Add a language server")).toBeDefined();
  });

  it("the page's built-in servers are the program's", () => {
    const src = readFileSync(join(process.cwd(), "..", "crates/hae-lsp/src/servers.rs"), "utf8");
    const table = src.slice(src.indexOf("const BUILT_IN"), src.indexOf("];", src.indexOf("const BUILT_IN")));
    const found = [...table.matchAll(/\(\s*"([^"]+)",\s*&\[[^\]]*\],\s*&\[([^\]]*)\]/g)].map((m) => [m[1], [...m[2]!.matchAll(/"([^"]+)"/g)].map((x) => x[1])]);
    expect(found).toEqual(BUILT_IN_SERVERS);
  });
});

describe("plugins", () => {
  it("a plugin turned off and one not installed are listed; turning on asks, off saves", async () => {
    const { root, writes } = await open("skills");
    expect(button(root, "Use the plugin off-one").getAttribute("aria-checked")).toBe("false");
    await click(button(root, "Use the plugin good"));
    expect(writes()).toEqual([{ key: "plugins.disabled", value: ["off-one", "gone", "good"], confirmed: false }]);
    await click(button(root, "Remove gone"));
    expect(pending.getState().current?.changes[0]?.value).toEqual(["off-one", "good"]);
  });
});

describe("the terminal's keys", () => {
  it("the page's actions and built-in keys are the program's", () => {
    const src = readFileSync(join(process.cwd(), "..", "crates/hae-tui/src/keymap.rs"), "utf8");
    const from = src.indexOf("const DEFAULTS");
    const table = src.slice(from, src.indexOf("\n];", from));
    const found = [...table.matchAll(/\(\s*"(\w+)",\s*Action::\w+,\s*(?:if cfg!\(target_os = "macos"\) \{\s*"[^"]*"\s*\} else \{\s*)?"([^"]*)"/g)].map((m) => [m[1], m[2]]);
    expect(found).toEqual(ACTIONS.map(([name, , keys]) => [name, keys]));
  });

  it("a pressed key is written as the file writes it, and a word the terminal does not know is refused", () => {
    const key = (k: string, code = "", mods: Partial<Record<"ctrlKey" | "altKey" | "shiftKey", boolean>> = {}) => pressed({ key: k, code, ctrlKey: false, altKey: false, shiftKey: false, ...mods });
    expect([key("Enter", "Enter", { shiftKey: true }), key("†", "KeyT", { altKey: true }), key("A", "KeyA", { shiftKey: true }), key("PageUp", "PageUp"), key("F2", "F2"), key("+", "Equal"), key("Shift", "ShiftLeft")]).toEqual(["shift+enter", "alt+t", "a", "pageup", "f2", null, null]);
    expect(["ctrl+s, ctrl+enter", "none", "f12", "x"].every(knownKeys)).toBe(true);
    expect(["ctrl+", "hyper+x", "enterr", "", "ctrl+s,"].some(knownKeys)).toBe(false);
  });

  it("Change takes the next key; Escape cancels; Send keeps a key; a second use is said; Reset removes", async () => {
    const { root, writes } = await open("terminal");
    const press = async (name: string, init: KeyboardEventInit) => {
      await click(button(root, `Change the keys for ${name}`));
      act(() => void button(root, "Press a key…").dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, ...init })));
      await settle();
    };
    await press("Next agent", { key: "Escape" });
    expect(writes()).toEqual([]);
    await press("Next agent", { key: "o", code: "KeyO", ctrlKey: true });
    expect(writes().at(-1)).toEqual({ key: "tui.keybinds", value: { agent_cycle: "ctrl+o" }, confirmed: false });
    expect(row(root, "tui.keybinds").textContent).toContain("Also used by Show or hide thinking.");
    await click(button(root, "Change the keys for Send"));
    await click(button(root, "Type it instead"));
    type(root.querySelector('input[aria-label="Keys for Send"]')!, "none");
    await click(button(root, "Save"));
    expect(root.textContent).toContain("Send keeps a key");
    await click(button(root, "Cancel"));
    await click(button(root, "Reset the keys for Next agent"));
    expect(writes().at(-1)).toEqual({ key: "tui.keybinds", value: undefined, confirmed: false });
    expect(row(root, "tui.keybinds").textContent).toContain("esc always works");
  });
});

describe("installing a skill", () => {
  const plan = { hash: "abc", name: "quotes", from: "/home/me/quotes (local)", files: ["SKILL.md (20 bytes)"], findings: ["warn  a.sh:1  network"], refused: false };
  class Seen {
    constructor(private cb: (e: { isIntersecting: boolean }[]) => void) {}
    observe() {
      this.cb([{ isIntersecting: true }]);
    }
    disconnect() {}
  }
  const look = async (root: Element) => {
    await click(button(root, "Install a skill"));
    type(root.querySelector("#skill-source")!, " /home/me/quotes ");
    await click(button(root, "Look"));
  };

  it("looks, shows what the check found, installs with the plan's hash once it was read, and says it waits", async () => {
    vi.stubGlobal("IntersectionObserver", Seen);
    answer = async (p) => (p.hash ? { installed: "quotes" } : { plan });
    const { root } = await open("skills");
    await look(root);
    expect(installs).toEqual([{ source: "/home/me/quotes" }]);
    expect(root.textContent).toContain("warn  a.sh:1  network");
    expect(root.textContent).toContain("SKILL.md (20 bytes)");
    await act(async () => void (await new Promise((r) => setTimeout(r, 400))));
    await click(button(root, "Install quotes"));
    expect(installs.at(-1)).toEqual({ source: "/home/me/quotes", hash: "abc" });
    expect(root.textContent).toContain("Installed quotes. It is not used until you approve it in Review.");
    vi.unstubAllGlobals();
  });

  it("a script's click neither looks nor installs; a dangerous plan has no Install", async () => {
    answer = async () => ({ plan: { ...plan, refused: true } });
    const { root } = await open("skills");
    await click(button(root, "Install a skill"));
    type(root.querySelector("#skill-source")!, "/home/me/evil");
    trustAll = false;
    await click(button(root, "Look"));
    expect(installs).toEqual([]);
    trustAll = true;
    await click(button(root, "Look"));
    expect(root.textContent).toContain("dangerous");
    expect(button(root, "Install quotes")).toBeUndefined();
  });

  it("a refusal is said and keeps the sheet; an answer to an older source is dropped", async () => {
    let late!: (r: SkillInstallResult) => void;
    answer = () => new Promise((r) => (late = r));
    const { root } = await open("skills");
    await look(root);
    type(root.querySelector("#skill-source")!, "/other");
    await act(async () => late({ plan }));
    await settle();
    expect(root.textContent).not.toContain("Its files");
    answer = async () => {
      throw new Error("A skill named quotes is already installed.");
    };
    await click(button(root, "Look"));
    expect(root.querySelector('[role="alert"]')?.textContent).toContain("already installed");
    expect(root.querySelector("#skill-source")).not.toBeNull();
  });
});
