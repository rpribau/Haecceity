// Settings, the page's core (SETTINGS-UI.md §9, §10, §6.3; package ST5): every row of the host's table has a label;
// no row shows JSON, a path or a command; one control per kind; a script's click saves nothing; a confirmed change
// waits for the host's view and its gate; a stale row shows the new value and saves nothing; each file state; Reset,
// Undo, Recent changes, "Since you last looked"; an older host keeps the values read only.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import type { SettingRow, SettingsGetResult } from "../src/gen";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import { configData, hostFixture, settingsOptions } from "../e2e/settings-fixtures";
import type { HostRowFixture } from "../e2e/settings-host";
import { loadSettings, settingsData } from "../src/pages/settings/data";
import { noWords, yesWords } from "../src/pages/settings/Confirm";
import { change, confirmPending, keepIt, notes, pending, saveSetting, undo } from "../src/pages/settings/save";
import { app } from "../src/state/app";
import { findSettings } from "../src/pages/settings/search";
import { covers, defFor, labelOf, SECTIONS } from "../src/pages/settings/sections";
import { Settings } from "../src/pages/settings/Settings";
import { wordsFor } from "../src/pages/settings/Row";
import { valueWords } from "../src/pages/settings/words";
import { start, controller } from "../src/start";
import { openPage, pages, type SettingsTab } from "../src/state/dialogs";
import { emptySlot } from "../src/state/slot";
import { connection, slot, useStore } from "../src/state/store";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

// The table of settings, read from its source (crates/hae-config/src/settings.rs, ST0): every pattern and its page flag.
const table = readFileSync(join(process.cwd(), "..", "crates/hae-config/src/settings.rs"), "utf8");
const body = table.slice(table.indexOf("pub const ROWS"), table.indexOf("#[cfg(test)]"));
// A long row is wrapped by rustfmt: `row(` then the pattern on its own line.
const patterns = body
  .split(/\brow\(\s*"/)
  .slice(1)
  .map((c) => ({ pattern: c.slice(0, c.indexOf('"')), page: c.includes(".page()") }));
// ST0's recorded transcript of the wire: a real `settings/get` answer.
const golden = readFileSync(join(process.cwd(), "..", "crates/hae-protocol/tests/wire/settings.jsonl"), "utf8")
  .split("\n")
  .filter(Boolean)
  .map((l) => JSON.parse(l) as { id?: number; result?: unknown });
const recorded = golden.find((m) => m.id === 2 && m.result)!.result as SettingsGetResult;

const rows = SECTIONS.flatMap((s) => s.rows);
const labelled = (pattern: string) => rows.some((r) => r.key === pattern || r.covers?.some((c) => covers(c, pattern)));

describe("the rows of the page (ST5: labels on the host's table)", () => {
  it("reads the whole table from its source", () => {
    expect(patterns.length).toBeGreaterThan(180);
    expect(patterns.find((p) => p.pattern === "compaction.auto")?.page).toBe(true);
    expect(patterns.find((p) => p.pattern === "hooks.*.command")?.page).toBe(true);
    expect(patterns.find((p) => p.pattern === "mcp.*.headers")?.page).toBe(false);
  });

  it("every_row_of_the_host_has_a_label: each pattern of the table is a row's key or covered by one", () => {
    expect(patterns.filter((p) => !labelled(p.pattern)).map((p) => p.pattern)).toEqual([]);
  });

  it("every row of a recorded settings/get has a label, and no row names a pattern the table does not have", () => {
    for (const r of recorded.rows) expect(labelled(r.pattern), r.pattern).toBe(true);
    const known = new Set(patterns.map((p) => p.pattern));
    expect(rows.flatMap((r) => (r.key && !known.has(r.key) ? [r.key] : []))).toEqual([]);
    expect(labelOf("model", "model")).toBe("Model for new chats");
    expect(labelOf("hooks.*.command", "hooks.fmt.command")).toBe("Hooks");
  });

  it("each section shows at most seven rows; the rest fold under More", () => {
    for (const s of SECTIONS) expect(s.rows.filter((r) => !r.more && !r.block).length, s.id).toBeLessThanOrEqual(7);
  });
});

describe("values in words", () => {
  const r = (kind: SettingRow["kind"]) => ({ kind });
  it("units, the zero word, choices and empty values; never JSON", () => {
    expect(valueWords(r({ kind: "int", min: 1000, max: 120000, unit: "ms" }), 10000)).toBe("10 s");
    expect(valueWords(r({ kind: "int", min: 4096, max: 1048576, unit: "bytes" }), 51200)).toBe("50 KB");
    expect(valueWords(r({ kind: "int", min: 0, max: 600, unit: "requests", zero: "no_limit" }), 0)).toBe("No limit");
    expect(valueWords(r({ kind: "int", min: 0, max: 8000, unit: "tokens", zero: "off" }), 0)).toBe("Off");
    expect(valueWords(r({ kind: "int", min: 0, max: 8000, unit: "tokens" }), 600)).toBe("600 tokens");
    expect(valueWords(r({ kind: "choice", values: ["manual", "auto"] }), "auto", defFor("tui.permission_mode"))).toBe("Auto");
    expect(valueWords(r({ kind: "model", nullable: true }), null, defFor("knowledge.model.model"))).toBe("The chat's model");
    expect(valueWords(r({ kind: "secret_map", max: 16 }), { Authorization: { set: true } })).toBe("Authorization");
    expect(valueWords(r({ kind: "bool" }), true)).toBe("On");
  });

  it("the confirm button names the action, and its opposite keeps what is there (P3)", () => {
    expect(yesWords("Start new chats in Auto?")).toBe("Start new chats in Auto");
    expect(noWords([{ before: "Manual", mono: false }])).toBe("Keep Manual");
    expect(noWords([{ before: null, mono: true }])).toBe("Cancel");
  });
});

describe("Find a setting", () => {
  it("finds a row by its label, by its name in the settings and by its meaning", () => {
    expect(findSettings("shorten long")[0]?.row.id).toBe("compaction.auto");
    expect(findSettings("knowledge.model.mode")[0]?.row.id).toBe("knowledge.model.mode");
    expect(findSettings("answer to start")[0]?.section).toBe("providers");
    expect(findSettings("nothing like this")).toEqual([]);
  });
});

const frame = () => new Promise((r) => setTimeout(r, 30));

async function connect(options: MockWireOptions) {
  const mock = createMockWire(options);
  slot.setState(emptySlot); // the last test's slot belongs to its own mock wire
  settingsData.setState((s) => ({ ...s, host: null, loaded: false }));
  notes.setState({});
  pending.setState({ current: null });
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

async function open(tab: SettingsTab, options: MockWireOptions = settingsOptions) {
  const mock = await connect(options);
  act(() => openPage("settings", tab));
  const root = await mount(<Place />);
  await settle();
  return { mock, root };
}

const PLANTED = "PLANTED-SECRET-9f8e7d";
const trusted = { isTrusted: true };
const hostRow = (key: string) => settingsData.getState().host!.rows.find((r) => r.key === key)!;
const ctx = () => ({ from: "memory" as SettingsTab, ...wordsFor({ models: [], agents: [] }) });
const withRows = (extra: HostRowFixture[], more: Partial<typeof hostFixture> = {}): MockWireOptions => ({ ...settingsOptions, settingsHost: { ...hostFixture, ...more, rows: [...hostFixture.rows, ...extra] } });

describe("Settings against the mock wire", () => {
  afterEach(() => {
    controller?.stop();
    act(() => openPage(null));
    document.body.innerHTML = "";
  });

  it("no_row_shows_json_a_path_or_a_command, and no value of a secret, in any section", async () => {
    const leaky = withRows([{ key: "provider.headers", kind: { kind: "secret_map", max: 16 }, value: { Authorization: { set: true } }, default: null, page: false }]);
    const config = structuredClone(configData);
    for (const s of config.settings as { key: string; value: unknown }[]) if (s.key === "provider.api_key") s.value = { set: true, variable: "NVIDIA_API_KEY", value: PLANTED };
    const { root } = await open("overview", { ...leaky, settings: { ...settingsOptions.settings!, config } });
    // Sections whose blocks are later packages' (their texts are W14, W15: ST6m, ST7b; ST6a's W10 is checked) are checked for the
    // secret only. Server and data folds "If you start Haecceity from a terminal" on purpose (§12).
    const later = new Set(["connections"]);
    for (const tab of SECTIONS.map((s) => s.id)) {
      act(() => openPage("settings", tab));
      await settle(2);
      expect(root.innerHTML, tab).not.toContain(PLANTED);
      if (later.has(tab)) continue;
      const text = [...root.querySelectorAll(".sbody > *:not(.st-more)"), ...root.querySelectorAll(".st-more > :not(summary):not(dl.facts)")].map((e) => e.textContent ?? "").join(" ");
      // Settings file names the places, for people who look for them (the approved mock).
      for (const bad of ['{"', ...(tab === "layers" ? [] : ["hae.jsonc", "~/.config"]), "in a terminal", "where hae serve runs", "export ", "Change in a file", "hae mcp", "hae serve", "hae doctor"]) expect(text, `${tab}: ${bad}`).not.toContain(bad);
      // The setting's name in the file is in Details only (Q7).
      for (const r of root.querySelectorAll("[data-row] .sl, [data-row] .sm")) expect(r.querySelector("code"), tab).toBeNull();
    }
  });

  it("one control per kind, from the host's row", async () => {
    const { root } = await open("memory", withRows([]));
    const row = (id: string) => root.querySelector(`[data-row="${id}"]`)!;
    expect(row("compaction.auto").querySelector('[role="switch"]')?.getAttribute("aria-checked")).toBe("true");
    const reserved = row("compaction.reserved_tokens").querySelector<HTMLInputElement>('input[type="number"]')!;
    expect(reserved.placeholder).toBe("Automatic");
    expect(row("compaction.reserved_tokens").textContent).toContain("tokens");
    expect(row("tool_output.max_lines").querySelector<HTMLInputElement>("input")!.value).toBe("2000");
    expect(row("tool_output.max_lines").textContent).toContain("100 to 20,000");
    // A list: its field and Add.
    expect(row("instructions").querySelector(".soon-tag")).toBeNull();
    expect(row("instructions").querySelector("input")).not.toBeNull();
    act(() => openPage("settings", "permissions"));
    await settle(2);
    const modes = row("tui.permission_mode").querySelectorAll('[role="radio"]');
    expect([...modes].map((m) => m.querySelector("b")?.textContent)).toEqual(["Manual", "Accept edits", "Plan", "Auto"]);
    expect(row("tui.permission_mode").textContent).toContain("Asks before it changes a file or runs a command.");
    act(() => openPage("settings", "providers"));
    await settle(2);
    expect([...row("provider.requests_per_minute").querySelectorAll('[role="radio"]')].map((b) => b.textContent)).toEqual(["No limit", "At most"]);
    expect(row("provider.connect_timeout_ms").textContent).toContain("1 to 120");
    // A value outside the control's range is shown as it is, with a line; Reset is there because your file sets it.
    expect(row("provider.max_retries").textContent).toContain("99 is outside what this page offers");
    expect(row("provider.max_retries").querySelector(".origin")?.textContent).toBe("Yours");
    expect([...row("provider.max_retries").querySelectorAll("button")].some((b) => b.textContent === "Reset")).toBe(true);
    act(() => openPage("settings", "models"));
    await settle(2);
    // ST6a: the model row's own control opens the model sheet (tests/settings-models.test.tsx).
    expect(row("model").querySelector('button[aria-haspopup="dialog"]')).not.toBeNull();
    expect(row("fallback_models").querySelectorAll("li").length).toBe(1);
    expect(row("fallback_models").querySelector('[aria-label^="Move"]')).not.toBeNull();
    act(() => openPage("settings", "isolation"));
    await settle(2);
    // A never row: the fact and the host's sentence; no control.
    expect(row("isolation.children").textContent).toContain("The isolation can be turned off only in your settings file, by hand.");
    expect(row("isolation.children").querySelector("[role=switch], [role=radio]")).toBeNull();
    act(() => openPage("settings", "web"));
    await settle(2);
    expect(row("web.deny_domains").querySelector('input[aria-label="Add to Never these sites"]')).not.toBeNull();
    expect(row("web.deny_domains").textContent).toContain("Applies the next time Haecceity starts");
  });

  it("a row's own control (a later package's sheet) takes the place of the generic one, with the host's row", async () => {
    await open("memory");
    const { Row } = await import("../src/pages/settings/Row");
    const seen: string[] = [];
    const Own = ({ host }: { host: SettingRow | undefined }) => (seen.push(host?.key ?? ""), <button type="button">Open the sheet</button>);
    const root = await mount(<Row id="x" section="memory" row={{ id: "compaction.auto", label: "Shorten long chats by itself", meaning: "", key: "compaction.auto", control: Own }} host={hostRow("compaction.auto")} env={{ models: [], agents: [] }} blocked={null} />);
    expect(root.querySelector("[role=switch]")).toBeNull();
    expect(root.textContent).toContain("Open the sheet");
    expect(seen).toContain("compaction.auto");
  });

  it("Details holds the setting's name, the built-in value, where it comes from and who can change it", async () => {
    const { root } = await open("memory");
    const r = root.querySelector('[data-row="compaction.auto"]')!;
    expect(r.querySelector(".st-details")).toBeNull();
    const details = [...r.querySelectorAll("button")].find((b) => b.textContent === "Details")!;
    act(() => details.click());
    expect(details.getAttribute("aria-expanded")).toBe("true");
    const dl = r.querySelector(".st-details")!.textContent!;
    expect(dl).toContain("compaction.auto");
    expect(dl).toContain("Built into Haecceity");
    expect(dl).toContain("You, from this page");
  });

  it("a_script_click_saves_nothing", async () => {
    const { mock, root } = await open("code");
    const lsp = root.querySelector<HTMLButtonElement>('[data-row="lsp.enabled"] [role="switch"]')!;
    act(() => lsp.click()); // not trusted
    await settle(3);
    expect(root.querySelector('[data-row="lsp.enabled"] [role="status"]')?.textContent).toContain("only a click or a key of yours");
    expect(mock.settingsHost!.writes).toEqual([]);
    expect((await saveSetting("lsp.enabled", true, { isTrusted: false })).saved).toBe(false);
  });

  it("a direct change is written, says when it applies, and Undo puts it back; Reset removes the key", async () => {
    const { mock, root } = await open("memory");
    await act(async () => void (await change([{ row: hostRow("compaction.auto"), value: false }], trusted, ctx())));
    await settle(3);
    expect(mock.settingsHost!.writes).toEqual([{ key: "compaction.auto", value: false, confirmed: false }]);
    const r = () => root.querySelector('[data-row="compaction.auto"]')!;
    expect(r().querySelector('[role="switch"]')?.getAttribute("aria-checked")).toBe("false");
    expect(r().querySelector(".save-note")?.textContent).toContain("Saved. New chats use it.");
    expect(r().querySelector(".origin")?.textContent).toBe("Yours");
    const entry = notes.getState()["compaction.auto"]!.entry!;
    await act(async () => void (await undo(entry, trusted, ctx())));
    await settle(3);
    expect(r().querySelector('[role="switch"]')?.getAttribute("aria-checked")).toBe("true");
    expect(r().querySelector(".save-note")?.textContent).toContain("Undone.");
    // Reset is a removal, never the default's value written down (D6).
    await act(async () => void (await change([{ row: hostRow("provider.max_retries") }], trusted, { ...ctx(), reset: true })));
    await settle(3);
    expect(mock.settingsHost!.rows.find((x) => x.key === "provider.max_retries")!.mine).toBeUndefined();
    expect(notes.getState()["provider.max_retries"]?.text).toContain("Back to the default (5)");
  });

  it("a refused private confirmation, which has no row, is said in a toast (T86-001)", async () => {
    const { mock } = await open("memory");
    mock.settingsHost!.handle = () => ({ error: [-32000, "the settings file became a link", {}] }) as never;
    pending.setState({ current: { view: { id: "x", hash: "y" } as never, rows: [], changes: [], from: "layers", at: 0 } });
    await act(async () => confirmPending(ctx()));
    expect(pending.getState().current).toBeNull();
    expect(app.getState().toasts.at(-1)?.text).toContain("the settings file became a link");
  });

  it("confirm_waits_for_the_end_300_ms_and_focus: the host's view, Cancel first, a single-use confirm", async () => {
    const { mock, root } = await open("permissions");
    await act(async () => void (await change([{ row: hostRow("tui.permission_mode"), value: "auto" }], trusted, { ...ctx(), from: "permissions" })));
    await settle(2);
    expect(mock.settingsHost!.writes).toEqual([]);
    const sheet = root.querySelector('[role="dialog"]')!;
    expect(sheet.getAttribute("aria-modal")).toBe("true");
    expect(sheet.querySelector("h2")?.textContent).toBe("Start new chats in Auto?");
    expect(sheet.textContent).toContain("In Auto, new chats run commands and change files without asking you first.");
    expect(document.activeElement?.textContent).toBe("Keep Manual");
    const yes = [...sheet.querySelectorAll("button")].find((b) => b.textContent === "Start new chats in Auto")!;
    expect(yes.disabled).toBe(true); // the end of the view was never on screen (no IntersectionObserver here)
    expect(sheet.querySelector("#st-conf-why")?.textContent).toContain("Read to the end");
    // The rest of Settings is inert while it is open.
    expect(root.querySelector<HTMLElement>(".snav")!.inert).toBe(true);
    // Escape is Cancel.
    act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    await settle(1);
    expect(pending.getState().current).toBeNull();
    expect(root.querySelector('[role="dialog"]')).toBeNull();
    // Asked again; the host refuses a confirm sooner than 300 ms, then writes once.
    await act(async () => void (await change([{ row: hostRow("tui.permission_mode"), value: "auto" }], trusted, { ...ctx(), from: "permissions" })));
    const view = pending.getState().current!.view;
    await act(async () => confirmPending(ctx()));
    expect(pending.getState().current?.refused).toBe("too_soon");
    await act(async () => void (await new Promise((r) => setTimeout(r, 320))));
    await act(async () => confirmPending(ctx()));
    await settle(3);
    expect(mock.settingsHost!.writes).toEqual([{ key: "tui.permission_mode", value: "auto", confirmed: true }]);
    expect(notes.getState()["tui.permission_mode"]?.text).toContain("It is also written in the window where Haecceity runs.");
    // The same id and hash again: refused, nothing written twice (T65-002's class).
    const again = mock.settingsHost!.handle("settings/confirm", { id: view.id, hash: view.hash }, "c1");
    expect("error" in again).toBe(true);
    expect(mock.settingsHost!.writes.length).toBe(1);
  });

  it("a_stale_row_shows_the_new_value_and_saves_nothing", async () => {
    const { mock, root } = await open("memory", { ...settingsOptions, settingsHost: { ...hostFixture, staleOnce: "compaction.auto" } });
    await act(async () => void (await change([{ row: hostRow("compaction.auto"), value: false }], trusted, ctx())));
    await settle(4);
    expect(mock.settingsHost!.writes).toEqual([]);
    const r = root.querySelector('[data-row="compaction.auto"]')!;
    expect(r.querySelector(".save-note")?.textContent).toBe("This was changed outside this page a moment ago. It now shows the new value. Choose again if you still want to change it.");
    expect(r.querySelector('[role="switch"]')?.getAttribute("aria-checked")).toBe("false"); // the hand edit
  });

  it("a never value and a bad value are refused with the host's words", async () => {
    await open("memory");
    await act(async () => void (await change([{ row: hostRow("tool_output.max_lines"), value: 5 }], trusted, ctx())));
    expect(notes.getState()["tool_output.max_lines"]?.text).toBe("Longest tool result kept in the chat takes a whole number from 100 to 20000. Nothing was saved.");
  });

  for (const [state, words] of [
    ["invalid", "Nothing can be saved until this is fixed."],
    ["loose", "Other accounts on this computer can change your settings."],
    ["link", "Haecceity does not write through links"],
    ["no_home", "Haecceity has no place on this computer where it can keep your settings"],
    ["invalid_value", "New chats use the settings Haecceity started with"],
  ] as const) {
    it(`the file state ${state} is said in words, at the top and in Needs you`, async () => {
      const { root } = await open("memory", { ...settingsOptions, settingsHost: { ...hostFixture, file: state, problem: "line 13: a comma is missing" } });
      expect(root.querySelector(".st-file-note")?.textContent).toContain(words);
      const sw = root.querySelector<HTMLButtonElement>('[data-row="compaction.auto"] [role="switch"]')!;
      expect(sw.disabled).toBe(state !== "invalid_value");
      if (state === "loose") expect([...root.querySelectorAll("button")].some((b) => b.textContent === "Make it private to me")).toBe(true);
      act(() => openPage("settings", "overview"));
      await settle(2);
      expect(root.querySelector('section[aria-labelledby="needs-h"]')?.textContent).toContain(state === "invalid" ? "Your settings cannot be read" : "");
    });
  }

  it("Overview: Since you last looked with Keep it, Recent changes with what cannot be undone", async () => {
    const { root } = await open("overview");
    const since = root.querySelector(".st-since")!;
    expect(since.textContent).toContain("At the end of a session was changed (Ask me → Publish by itself)");
    expect(since.textContent).toContain("from this page");
    const recent = root.querySelector('section[aria-labelledby="recent-h"]')!;
    expect(recent.textContent).toContain("less careful");
    expect(recent.textContent).toContain("Cannot be undone");
    expect(recent.textContent).toContain("a command");
    expect(await act(async () => keepIt([41], trusted))).toContain("Kept.");
    await settle(2);
    expect(root.querySelector(".st-since")).toBeNull();
  });

  it("an older host (no settings/*) shows the values read only, and the star still saves through /config set", async () => {
    const { root } = await open("memory", { ...settingsOptions, settingsHost: undefined });
    const r = root.querySelector('[data-row="compaction.auto"]')!;
    expect(r.querySelector("[role=switch]")).toBeNull();
    expect(r.querySelector(".sval")?.textContent).toBe("On");
    expect((await saveSetting("ui.favorite_models", ["nvidia/nemotron-3-ultra"], trusted)).saved).toBe(true);
  });

  it("an open Settings loads again from the new chat after New chat (T53-002)", async () => {
    await open("overview");
    const before = slot.getState().slot;
    act(() => settingsData.setState((s) => ({ ...s, errors: { config: "attach to the slot before sending it ops" } })));
    await act(async () => controller!.newChat());
    await settle();
    expect(slot.getState().slot).not.toBe(before);
    expect(settingsData.getState().errors).toEqual({});
    await act(async () => loadSettings(controller!));
  });
});
