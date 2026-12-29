// T118 (test-RT118, docs/bugs/T118-round.md): the page's fixes of T89-013 (a second change while the first is on its
// way) and T92-006 (a server's secret field: no form, no password manager, dropped when the tab was hidden for a
// minute) tried with sequences and shapes their own tests do not use, against the mock wire. A finding is an
// `it.fails` with its number in the title.
import { act } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import { settingsOptions } from "../e2e/settings-fixtures";
import { settingsData } from "../src/pages/settings/data";
import { wordsFor } from "../src/pages/settings/Row";
import { change, notes, pending } from "../src/pages/settings/save";
import { Settings } from "../src/pages/settings/Settings";
import { EMPTY_DRAFT, openServers, serverView } from "../src/pages/settings/tools/servers";
import { controller, start } from "../src/start";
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

afterEach(() => {
  vi.restoreAllMocks();
  controller?.stop();
  act(() => openPage(null));
  document.body.innerHTML = "";
});

describe("T89-013 by other sequences: quick changes of one row", () => {
  // fix-T89s: one write at a time per row; a later change waits and the latest wins; the same change as the one on its
  // way is dropped. Each sequence below is sent without waiting for any answer; the row must end at the last choice.
  for (const seq of [
    ["dark", "light", "dark"],
    ["dark", "light", "system"],
    ["dark", "light", "dark", "light"],
    ["light", "dark", "light", "dark", "light"],
  ]) {
    it(`${seq.join(" → ")} ends at ${seq[seq.length - 1]}`, async () => {
      await open("permissions");
      const row = hostRow("tui.theme");
      await act(async () => {
        await Promise.all(seq.map((value) => change([{ row, value }], trusted, ctx)));
      });
      await settle(4);
      const note = notes.getState()["tui.theme"];
      expect({ value: hostRow("tui.theme").value, note: note?.kind }).toEqual({ value: seq[seq.length - 1], note: "saved" });
    });
  }
});

describe("T92-006 by the rule it has no test of: a hidden tab drops the typed value", () => {
  async function typing() {
    const { root } = await open("connections");
    act(() => openServers("server", "linear"));
    await settle(2);
    const add = [...root.querySelectorAll<HTMLButtonElement>('[data-row="srv-needs"] button')].find((b) => b.textContent === "Add its value")!;
    act(() => add.click());
    await settle(1);
    const field = root.querySelector<HTMLInputElement>('[data-row="srv-needs"] input[type="password"]')!;
    field.value = "planted-T118-typed";
    return root;
  }
  function hide(state: "hidden" | "visible") {
    Object.defineProperty(document, "visibilityState", { configurable: true, get: () => state });
    Object.defineProperty(document, "hidden", { configurable: true, get: () => state === "hidden" });
    act(() => void document.dispatchEvent(new Event("visibilitychange")));
  }
  const fieldIn = (root: Element) => root.querySelector<HTMLInputElement>('[data-row="srv-needs"] input[type="password"]');

  it("hidden for more than a minute: the value is gone when the tab comes back", async () => {
    const root = await typing();
    const now = Date.now();
    const clock = vi.spyOn(Date, "now").mockReturnValue(now);
    hide("hidden");
    clock.mockReturnValue(now + 61_000);
    hide("visible");
    await settle(1);
    const field = fieldIn(root);
    expect(field?.value ?? "").not.toContain("planted-T118-typed");
  });

  it("measured: hidden twice for 40 s each (80 s in all)", async () => {
    const root = await typing();
    const now = Date.now();
    const clock = vi.spyOn(Date, "now").mockReturnValue(now);
    hide("hidden");
    clock.mockReturnValue(now + 40_000);
    hide("visible");
    clock.mockReturnValue(now + 41_000);
    hide("hidden");
    clock.mockReturnValue(now + 81_000);
    hide("visible");
    await settle(1);
    // Measured, not asserted: the rule as written counts each hide on its own (the provider key's field does the same).
    console.log(`T118 (T92-006) hidden 40 s twice: the value ${fieldIn(root)?.value ? "stays" : "is gone"}`);
  });

  it("hidden for 10 s: the value stays (the rule does not drop a value too soon)", async () => {
    const root = await typing();
    const now = Date.now();
    const clock = vi.spyOn(Date, "now").mockReturnValue(now);
    hide("hidden");
    clock.mockReturnValue(now + 10_000);
    hide("visible");
    await settle(1);
    expect(fieldIn(root)?.value).toBe("planted-T118-typed");
  });
});
