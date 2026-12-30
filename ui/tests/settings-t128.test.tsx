// T128-001: a load of Settings that started before a save must not put the rows it read back over what the save
// showed. The reply of `/knowledge status`, the last command of the load, is held while the save happens.
import { afterEach, describe, expect, it } from "vitest";
import { createMockWire, MOCK_DEFAULTS } from "../e2e/mock-wire";
import { settingsOptions } from "../e2e/settings-fixtures";
import { loadSettings, settingsData } from "../src/pages/settings/data";
import { wordsFor } from "../src/pages/settings/Row";
import { change, keepIt, notes } from "../src/pages/settings/save";
import { controller, start } from "../src/start";
import { connection } from "../src/state/store";
import { type FakeSocket, mockFactory } from "./fake-socket";

const frame = () => new Promise((r) => setTimeout(r, 20));
const until = async (ok: () => boolean) => {
  for (let i = 0; i < 100 && !ok(); i++) await frame();
  expect(ok()).toBe(true);
};
const row = () => settingsData.getState().host!.rows.find((r) => r.key === "team.publish")!;
const trusted = { isTrusted: true };
const ctx = { from: "team" as const, ...wordsFor({ models: [], agents: [] }) };

afterEach(() => controller?.stop());

describe("T128-001: a load started before a save", () => {
  it("does not put the old row, or a kept notice, back on the page", async () => {
    const mock = createMockWire(settingsOptions);
    const sockets: FakeSocket[] = [];
    await start({
      location: { hash: `#pair=${MOCK_DEFAULTS.secret}`, pathname: "/", search: "", host: "127.0.0.1:53817" },
      history: { replaceState: () => {} },
      fetch: (async (_url: string, init: RequestInit) => {
        const { status, body } = mock.pair(String(init.body));
        return new Response(body, { status });
      }) as unknown as typeof fetch,
      socket: mockFactory(mock, sockets),
    });
    await until(() => connection.getState().status === "ready");
    await loadSettings(controller!);
    const socket = sockets.at(-1)!;
    const deliver = socket.deliver.bind(socket);
    let held: string | null = null;
    socket.deliver = (text) => (text.includes('"knowledge status"') && text.includes("command_reply") ? void (held = text) : deliver(text));

    const load = loadSettings(controller!);
    await until(() => held !== null);
    const since = settingsData.getState().host!.since.map((e) => e.id);
    expect(since.length).toBeGreaterThan(0);
    await keepIt(since, trusted);
    expect(await change([{ row: row(), value: "off" }], trusted, ctx)).toBe("saved");
    deliver(held!);
    await load;

    expect(row().value).toBe("off");
    expect(settingsData.getState().host!.since.map((e) => e.id).filter((id) => since.includes(id))).toEqual([]);
    expect(await change([{ row: row(), value: "ask" }], trusted, ctx)).toBe("saved"); // not refused as stale
    expect(notes.getState()["team.publish"]?.kind).toBe("saved");
  });
});
