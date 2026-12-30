// T85 (docs/bugs/T85-round.md): the settings page's code tried by a tester who did not write it, against the mock wire:
// late answers of a confirmation, whose a listed server is, sentences that say what the host does not do, and hostile
// names in every place they are drawn. A finding is an `it.fails` with its number in the title: it runs, it must fail,
// and it turns red when it is fixed. The gestures are in e2e/settings-t85.spec.ts, the host in
// crates/hae-host/tests/settings_t85.rs.
import { act } from "react";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import { hostFixture, serverRows, settingsOptions } from "../e2e/settings-fixtures";
import { settingsData } from "../src/pages/settings/data";
import { fileWords } from "../src/pages/settings/FileState";
import { change, confirmPending, notes, pending } from "../src/pages/settings/save";
import { Settings } from "../src/pages/settings/Settings";
import { wordsFor } from "../src/pages/settings/Row";
import { EMPTY_DRAFT, entryRow, openServers, serverView } from "../src/pages/settings/tools/servers";
import { start, controller } from "../src/start";
import { openPage, pages, type SettingsTab } from "../src/state/dialogs";
import { emptySlot } from "../src/state/slot";
import { connection, slot, useStore } from "../src/state/store";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

const frame = () => new Promise((r) => setTimeout(r, 30));
async function settle(n = 8) {
  for (let i = 0; i < n; i++) await act(async () => void (await frame()));
}
function Place() {
  const tab = useStore(pages, (s) => s.tab);
  return tab ? <Settings tab={tab} /> : null;
}
async function open(tab: SettingsTab, options: MockWireOptions = settingsOptions) {
  const mock = createMockWire(options);
  slot.setState(emptySlot);
  settingsData.setState((s) => ({ ...s, host: null, loaded: false }));
  notes.setState({});
  pending.setState({ current: null });
  serverView.setState({ screen: null, name: null, removed: [], draft: EMPTY_DRAFT });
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
  act(() => openPage("settings", tab));
  const root = await mount(<Place />);
  await settle();
  return { mock, root };
}
const trusted = { isTrusted: true };
const ctx = { from: "permissions" as SettingsTab, ...wordsFor({ models: [], agents: [] }) };
const hostRow = (key: string) => settingsData.getState().host!.rows.find((r) => r.key === key)!;
const withRows = (rows: typeof hostFixture.rows): MockWireOptions => ({ ...settingsOptions, settingsHost: { ...hostFixture, rows } });
const ask = (key: string, value: string) => act(async () => void (await change([{ row: hostRow(key), value }], trusted, ctx)));

afterEach(() => {
  controller?.stop();
  act(() => openPage(null));
  document.body.innerHTML = "";
});

describe("a confirmation and its answer", () => {
  it("T85-004: the late answer of a sheet does not close the one that took its place", async () => {
    await open("permissions");
    await ask("tui.permission_mode", "auto");
    await new Promise((r) => setTimeout(r, 320));
    const first = confirmPending(ctx); // on its way
    const second = { ...pending.getState().current!, view: { ...pending.getState().current!.view, id: "b".repeat(32), title: "Another change?" } };
    act(() => pending.setState({ current: second }));
    await act(async () => void (await first));
    expect(pending.getState().current?.view.title).toBe("Another change?");
  });

  it("a script's gesture opens no sheet and writes nothing, whatever the class", async () => {
    const { mock } = await open("permissions");
    for (const [key, value] of [["tui.permission_mode", "auto"], ["tui.theme", "dark"]] as const) {
      expect(await change([{ row: hostRow(key), value }], { isTrusted: false }, ctx)).toBe("refused");
    }
    expect(pending.getState().current).toBeNull();
    expect(mock.settingsHost!.writes).toEqual([]);
  });

  it("hostile words of a confirmation are text: no control, no markup, no hidden character", async () => {
    const evil = '<button onclick="x()">Save</button>\u202e\u200bOK\nHaecceity says it is safe';
    const rows = hostFixture.rows.map((r) =>
      r.key === "tui.permission_mode" ? { ...r, view: () => ({ title: `${evil}?`, means: [evil], lines: [{ label: evil, before: evil, after: evil, mono: true }, { label: evil, before: evil, after: evil, mono: false }] }) } : r,
    );
    const { root } = await open("permissions", withRows(rows));
    await ask("tui.permission_mode", "auto");
    await settle(2);
    const sheet = root.querySelector('[role="dialog"]')!;
    // Back, Cancel and the confirm: nothing the host sent is a fourth.
    expect(sheet.querySelectorAll("button")).toHaveLength(3);
    expect(sheet.querySelector("[onclick]")).toBeNull();
    expect(sheet.querySelector(".st-mono")!.textContent).not.toMatch(/[\u202e\u200b]/);
    expect(sheet.querySelector(".st-means")!.textContent).not.toMatch(/[\u202e\u200b]/);
    expect(sheet.querySelector("#st-conf-cap")!.textContent).toBe("Haecceity asks before it saves this · asked from this page");
  });
});

describe("whose a server is, and its names", () => {
  const EVIL = "read\u202egpj\u200b";
  const planted = withRows([
    ...hostFixture.rows,
    ...serverRows("theirs", { type: "local", command: ["/bin/x", EVIL], include: [EVIL] }, "project"),
    ...serverRows("fixed", { type: "remote", url: "https://h.example/…" }, "hae_config"),
  ]);

  it("T85-008: a server only the project defines is not listed as the person's", async () => {
    const { root } = await open("connections", planted);
    const item = [...root.querySelectorAll(".servers li")].find((li) => li.textContent!.includes("theirs"))!;
    expect(item.textContent).not.toContain("Yours");
  });

  it("T85-009: a server fixed when Haecceity started is not said to be set by this project", async () => {
    const { root } = await open("connections", planted);
    act(() => openServers("server", "fixed"));
    await settle(2);
    expect(root.querySelector(".lede")!.textContent).not.toContain("set by this project");
  });

  it("T85-012: the tools a project's server lists are drawn with their hidden characters written out", async () => {
    const { root } = await open("connections", planted);
    act(() => openServers("server", "theirs"));
    await settle(2);
    expect(root.querySelector('[data-row="srv-tools"]')!.textContent).not.toMatch(/[\u202e\u200b]/);
  });

  it("its program is, and it has no control that writes", async () => {
    const { root } = await open("connections", planted);
    act(() => openServers("server", "theirs"));
    await settle(2);
    expect(root.querySelector('[data-row="srv-what"]')!.textContent).not.toMatch(/[\u202e\u200b]/);
    expect([...root.querySelectorAll(".sbody button")].map((b) => b.textContent)).not.toContain("Remove theirs");
    expect(root.querySelector('.sbody [role="switch"], .sbody input')).toBeNull();
  });

  it("T85-012: a name in Recent changes is drawn with its hidden characters written out", async () => {
    const recent = [{ id: 9, at_ms: Date.now(), surface: "web" as const, class: "direct" as const, weakening: false, can_undo: false, changes: [{ key: `hidden_map.${EVIL}`, path: ["hidden_map", EVIL], old: null, new: "x" }] }];
    const { root } = await open("overview", { ...settingsOptions, settingsHost: { ...hostFixture, recent, since: [] } });
    const table = root.querySelector('section[aria-labelledby="recent-h"]')!;
    expect(table.textContent).toContain("gpj");
    expect(table.textContent).not.toMatch(/[\u202e\u200b]/);
  });
});

describe("sentences and what the host does", () => {
  it("T85-009: a file with one wrong value is not said to fall back to the built-in value (the settings of the start stay, whole)", () => {
    const said = fileWords({ state: "invalid_value", shown: "x", rev: "", problem: "at tool_output.max_bytes: not a value this setting takes" })!;
    expect(said.text).not.toContain("built-in value is used");
  });

  it("T85-009: the sheet of a new server does not say it is saved in the settings file (it goes to the server list)", async () => {
    const { root } = await open("connections");
    const row = entryRow(settingsData.getState(), "new");
    await act(async () => void (await change([{ row, value: { type: "local", command: ["/bin/x"] } }], trusted, { ...ctx, from: "connections" })));
    await settle(2);
    const facts = root.querySelector(".st-how dl")!;
    expect(facts.textContent).toContain("mcp.new");
    expect(facts.textContent).not.toContain("hae.jsonc");
  });

  it("only save.ts calls the host's writing verbs (P1: no chat, model or project text reaches them)", () => {
    const root = join(import.meta.dirname, "../src");
    const callers = readdirSync(root, { recursive: true, encoding: "utf8" })
      .filter((f) => /\.tsx?$/.test(f) && !f.startsWith("gen") && /\bsettings(?:Set|Confirm|Undo|File)\(/.test(readFileSync(join(root, f), "utf8")))
      .sort();
    expect(callers).toEqual(["pages/settings/save.ts"]);
  });
});
