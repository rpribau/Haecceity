// T89 (test-RET3, docs/bugs/T89-round.md), part 2: the page's fixes of T85 tried with shapes their tests do not use,
// against the mock wire (as settings-t85.test.tsx). A finding is an `it.fails` with its number in the title: it runs,
// it must fail, and it turns red when it is fixed. The host's part is crates/hae-host/tests/settings_t89.rs.
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import { hostFixture, serverRows, settingsOptions } from "../e2e/settings-fixtures";
import { settingsData } from "../src/pages/settings/data";
import { change, notes, pending } from "../src/pages/settings/save";
import { Settings } from "../src/pages/settings/Settings";
import { wordsFor } from "../src/pages/settings/Row";
import { EMPTY_DRAFT, openServers, serverView } from "../src/pages/settings/tools/servers";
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

afterEach(() => {
  controller?.stop();
  act(() => openPage(null));
  document.body.innerHTML = "";
});

describe("T85-004 by another shape: a second change of one row", () => {
  // fix-T85's known limit: "A second change of the same row made before the first is answered is dropped, without
  // words." A person who picks Dark, then Light before the first answer arrives, ends with Dark and a note that says
  // Dark was saved; nothing says Light was not.
  it.fails("T89-013: a second change made while the first is on its way is saved, or the page says it was not", async () => {
    await open("permissions");
    const row = hostRow("tui.theme");
    let second = "";
    await act(async () => {
      const first = change([{ row, value: "dark" }], trusted, ctx);
      second = await change([{ row, value: "light" }], trusted, ctx);
      await first;
    });
    await settle(3);
    const note = notes.getState()["tui.theme"];
    const saved = hostRow("tui.theme").value === "light";
    const said = second === "refused" && note?.kind === "refused";
    expect(saved || said).toBe(true);
  });
});

describe("T85-012 by other shapes: a project's server's address and name", () => {
  const EVIL = "\u202egpj\u200b";
  const planted = withRows([...hostFixture.rows, ...serverRows("far", { type: "remote", url: `https://h.example/${EVIL}mcp` }, "project")]);

  it("the address of a project's remote server is drawn with its hidden characters written out, in the list and the sheet", async () => {
    const { root } = await open("connections", planted);
    const item = [...root.querySelectorAll(".servers li")].find((li) => li.textContent!.includes("far"))!;
    expect(item.textContent).not.toMatch(/[\u202e\u200b]/);
    act(() => openServers("server", "far"));
    await settle(2);
    expect(root.querySelector(".sbody")!.textContent).not.toMatch(/[\u202e\u200b]/);
  });
});
