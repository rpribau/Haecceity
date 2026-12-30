// Settings › Connections (SETTINGS-UI.md §9.4, package ST6m) against the mock wire's pretend host: the rows have labels;
// no text of the section or its sheets sends a person to a file, a variable or a terminal (W14, W15); Add a server's
// three ways and forms check what they can and send nothing on a script's submit; the host's confirmation of an added
// server writes once, after its confirm; a server's sheet draws the host's rows (its program as a fact, the tools it
// offers, required, the waits), Remove for the person's own server only, and changes nothing of a project's.
import { act } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import { settingsOptions } from "../e2e/settings-fixtures";
import { loadSettings, settingsData } from "../src/pages/settings/data";
import { askAgain, change, changeSecret, confirmPending, notes, pending } from "../src/pages/settings/save";
import { Settings } from "../src/pages/settings/Settings";
import { wordsFor } from "../src/pages/settings/Row";
import { connections } from "../src/pages/settings/rows/connections";
import { EMPTY_DRAFT, entryRow, openServers, serverView } from "../src/pages/settings/tools/servers";
import { start, controller } from "../src/start";
import { openPage, pages } from "../src/state/dialogs";
import { emptySlot } from "../src/state/slot";
import { connection, slot, useStore } from "../src/state/store";
import { type FakeSocket, mockFactory } from "./fake-socket";
import { ErrorCode } from "../src/wire/client";
import { mount } from "./render-helpers";

// A script's click counts as the person's where a test says so (T135-002).
const hand = vi.hoisted(() => ({ real: false }));
vi.mock("../src/dialogs/gesture", async (load) => ({ ...(await load<typeof import("../src/dialogs/gesture")>()), trustedOk: (e: { isTrusted: boolean }) => hand.real || e.isTrusted }));

const frame = () => new Promise((r) => setTimeout(r, 30)); // a store tells its listeners at most once a frame
async function settle(n = 8) {
  for (let i = 0; i < n; i++) await act(async () => void (await frame()));
}

const sockets: FakeSocket[] = [];

async function connect(options: MockWireOptions) {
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
      socket: mockFactory(mock, sockets),
    });
    for (let i = 0; i < 50 && connection.getState().status !== "ready"; i++) await frame();
    await frame();
  });
  return mock;
}

function Place() {
  const tab = useStore(pages, (s) => s.tab);
  return tab ? <Settings tab={tab} /> : null;
}

async function open() {
  const mock = await connect(settingsOptions);
  act(() => openPage("settings", "connections"));
  const root = await mount(<Place />);
  await settle();
  return { mock, root };
}

const button = (root: Element, text: RegExp | string) => [...root.querySelectorAll("button")].find((b) => (typeof text === "string" ? b.textContent?.trim() === text : text.test(b.textContent ?? "")));
const typeIn = (input: HTMLInputElement, value: string) => {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
};
const trusted = { isTrusted: true };
const ctx = () => ({ from: "connections" as const, ...wordsFor({ models: [], agents: [] }) });
const BAD = ["hae mcp", "in a terminal", "hae serve", "where hae serve runs", "export ", "Change in a file", "~/.config", "hae.jsonc", "mcp.json", '{"', "{env:"];
const bodyText = (root: Element) => root.querySelector(".sbody")!.textContent ?? "";

describe("Connections (ST6m)", () => {
  afterEach(() => {
    hand.real = false;
    controller?.stop();
    act(() => openPage(null));
    document.body.innerHTML = "";
  });

  it("its rows: the list, Add a server, the registry's switch, and its address under More", () => {
    expect(connections.rows.map((r) => r.label)).toEqual(["Servers", "Add a server", "Look for servers in the registry", "The registry's address"]);
    expect(connections.rows.find((r) => r.key === "mcp_catalog.url")?.more).toBe(true);
  });

  it("no text of the section, a server's sheet or Add a server names a command, a file or a variable", async () => {
    const { root } = await open();
    const check = (where: string) => {
      const text = bodyText(root);
      for (const bad of BAD) expect(text, `${where}: ${bad}`).not.toContain(bad);
    };
    check("the list");
    expect(bodyText(root)).toContain("It asks you to sign in.");
    expect(root.querySelector('[data-row="mcp_catalog.enabled"] [role="switch"]')?.getAttribute("aria-checked")).toBe("true");
    for (const name of ["github", "linear", "docs"]) {
      act(() => openServers("server", name));
      await settle(2);
      check(`the sheet of ${name}`);
    }
    act(() => openServers("add"));
    await settle(2);
    check("the three ways");
    for (const how of ["address", "program"] as const) {
      act(() => openServers(how));
      await settle(2);
      check(how);
    }
  });

  it("a server's name opens its sheet: its address as a fact, the tools it offers, required, the waits under More, Remove", async () => {
    const { root } = await open();
    const link = [...root.querySelectorAll<HTMLButtonElement>(".st-link")].find((b) => b.textContent === "github")!;
    act(() => link.click()); // opening a sheet is not a change: any click
    await settle(2);
    expect(root.querySelector("h2")?.textContent).toBe("github");
    expect(document.activeElement?.textContent).toBe("github");
    expect(root.querySelector('[data-row="srv-what"] code')?.textContent).toBe("https://api.githubcopilot.com/…");
    expect([...root.querySelectorAll('[data-row="srv-tools"] [role="radio"]')].map((b) => b.textContent)).toEqual(["All", "Only these", "All but these"]);
    expect(root.querySelector('[data-row="srv-required"] [role="switch"]')?.getAttribute("aria-label")).toBe("Stop the chat when it cannot start");
    const more = root.querySelector(".st-more")!;
    expect(more.querySelector('[data-row="srv-wait-start"] input')).not.toBeNull();
    expect(more.querySelector('[data-row="srv-wait-start"]')?.textContent).toContain("Yours");
    const signIn = [...root.querySelectorAll("details")].find((d) => d.querySelector("summary")?.textContent === "How the sign-in registers")!;
    expect(signIn.querySelector('[data-row="srv-oauth"] input')).not.toBeNull();
    expect(button(root, "Remove github")).toBeDefined();
    // The tools: a choice, ticks from the tools it reported, Save; a script's click saves nothing.
    act(() => button(root, "Only these")!.click());
    await settle(1);
    const ticks = [...root.querySelectorAll<HTMLInputElement>('[data-row="srv-tools"] input[type="checkbox"]')];
    expect(ticks.length).toBe(2);
    act(() => button(root, "Save")!.click());
    await settle(1);
    expect(root.querySelector('[data-row="srv-tools"] [role="alert"]')?.textContent).toBe("Choose at least one tool.");
    act(() => ticks[0]!.click());
    act(() => button(root, "Save")!.click());
    await settle(3);
    expect(notes.getState()["mcp.github.include"]?.text).toContain("only a click or a key of yours");
    act(() => button(root, "‹ Connections")!.click());
    await settle(1);
    expect(serverView.getState().screen).toBeNull();
  });

  it("a project's server is shown, not changed: no control, no Remove", async () => {
    const { root } = await open();
    act(() => openServers("server", "docs"));
    await settle(2);
    expect(root.querySelector(".lede")?.textContent).toContain("set by this project");
    expect(root.querySelector('[data-row="srv-what"] code')?.textContent).toBe("docs-server --stdio");
    expect(root.querySelector('[data-row="srv-required"] [role="switch"]')).toBeNull();
    expect(button(root, /^Remove/)).toBeUndefined();
  });

  it("What it needs to sign in (ST7a): names with Set or Not set; a script types no secret, and the value stays nowhere", async () => {
    const { mock, root } = await open();
    act(() => openServers("server", "linear"));
    await settle(2);
    const row = () => root.querySelector('[data-row="srv-needs"]')!;
    expect(row().textContent).toContain("Each is typed once and kept as a secret, never shown again.");
    expect(row().querySelector(".st-item")!.textContent).toBe("X-TeamNot setAdd its valueRemove");
    act(() => button(row(), "Add its value")!.click());
    await settle(1);
    const field = row().querySelector<HTMLInputElement>('input[type="password"]')!;
    expect(document.activeElement).toBe(field);
    act(() => button(row(), "Save as a secret")!.click()); // nothing typed
    await settle(1);
    expect(row().querySelector('[role="alert"]')!.textContent).toBe("Type its value.");
    act(() => typeIn(field, "planted-unit-secret"));
    act(() => button(row(), "Save as a secret")!.click()); // a script's click
    await settle(2);
    expect(row().querySelector('[role="status"]')!.textContent).toContain("only a click or a key of yours");
    expect(mock.settingsHost!.secrets).toEqual([]);
    expect(field.value).toBe("");
    expect(document.documentElement.outerHTML).not.toContain("planted-unit-secret");
    expect(JSON.stringify([notes.getState(), pending.getState(), settingsData.getState()])).not.toContain("planted-unit-secret");
    // A project's server: its names, no field and no button.
    act(() => openServers("server", "docs"));
    await settle(2);
    expect(row().querySelectorAll("button, input")).toHaveLength(0);
  });

  it("a secret from a person's gesture: a known name at once, a new one after the host's confirmation, removed", async () => {
    const { mock } = await open();
    const row = () => settingsData.getState().host!.rows.find((r) => r.key === "mcp.linear.headers")!;
    await act(async () => void (await changeSecret(row(), "X-Team", "planted-unit-secret", trusted, "connections")));
    await settle(4);
    expect(row().unset).toEqual([]);
    expect(notes.getState()["mcp.linear.headers"]).toEqual({ kind: "saved", text: expect.stringContaining("Kept as a secret. It is never shown again.") });
    await act(async () => void (await changeSecret(row(), "X-New", "planted-unit-secret", trusted, "connections")));
    const view = pending.getState().current!;
    expect(view.view.title).toBe("Give linear a new header?");
    expect(JSON.stringify(pending.getState())).not.toContain("planted-unit-secret");
    expect(mock.settingsHost!.secrets).toHaveLength(1);
    await new Promise((r) => setTimeout(r, 320));
    await act(async () => void (await confirmPending(ctx())));
    await settle(4);
    expect(mock.settingsHost!.secrets.map((s) => s.name)).toEqual(["X-Team", "X-New"]);
    expect(row().value).toEqual(["X-Team", "X-New"]);
    await act(async () => void (await changeSecret(row(), "X-Team", undefined, trusted, "connections")));
    await settle(4);
    expect(row().value).toEqual(["X-New"]);
    // Expired: the page has no value to ask again with, and says so.
    await act(async () => void (await changeSecret(row(), "X-Late", "planted-unit-secret", trusted, "connections")));
    await act(async () => void (await askAgain(trusted, ctx())));
    expect(pending.getState().current).toBeNull();
    expect(notes.getState()["mcp.linear.headers"]?.text).toBe("Nothing was saved. Type the value again.");
  });

  it("Add a server: the three ways, the form's checks, a script's submit sends nothing", async () => {
    const { mock, root } = await open();
    act(() => button(root, "Add a server")!.click());
    await settle(2);
    expect([...root.querySelectorAll(".st-way b")].map((b) => b.textContent)).toEqual(["From the registry", "At an address", "A program on this computer"]);
    act(() => button(root, /^At an address/)!.click());
    await settle(2);
    expect(document.activeElement?.textContent).toBe("A server at an address");
    const submit = () => act(() => button(root, "Next")!.click()); // a script's click: checked, then refused
    submit();
    expect(root.querySelector('[role="alert"]')?.textContent).toBe("Give it a name.");
    act(() => typeIn(root.querySelector<HTMLInputElement>("#srv-name")!, "github"));
    submit();
    expect(root.querySelector('[role="alert"]')?.textContent).toBe("Another server is called github. Choose another name.");
    act(() => typeIn(root.querySelector<HTMLInputElement>("#srv-name")!, "wiki"));
    act(() => typeIn(root.querySelector<HTMLInputElement>("#srv-url")!, "ftp://x"));
    submit();
    expect(root.querySelector('[role="alert"]')?.textContent).toBe("An address starts with https://.");
    act(() => typeIn(root.querySelector<HTMLInputElement>("#srv-url")!, "https://mcp.wiki.example.com/mcp"));
    submit();
    await settle(3);
    expect(root.querySelector('[role="alert"]')?.textContent).toContain("only a click or a key of yours");
    expect(mock.settingsHost!.writes).toEqual([]);
    expect(pending.getState().current).toBeNull();
    // The program: its arguments one per field.
    act(() => openServers("program"));
    await settle(2);
    expect(root.querySelector("label[for=srv-program]")?.textContent).toBe("The program");
    act(() => button(root, "Add an argument")!.click());
    await settle(1);
    expect(root.querySelector('input[aria-label="Argument 1"]')).not.toBeNull();
    act(() => root.querySelector<HTMLButtonElement>('[aria-label="Remove argument 1"]')!.click());
    await settle(1);
    expect(root.querySelector('input[aria-label="Argument 1"]')).toBeNull();
  });

  it("an added server is the host's confirmation, written once on its confirm; a removal is direct", async () => {
    const { mock } = await open();
    const data = settingsData.getState();
    await act(async () => void (await change([{ row: entryRow(data, "wiki"), value: { type: "remote", url: "https://mcp.wiki.example.com/mcp" } }], trusted, ctx())));
    await settle(2);
    expect(mock.settingsHost!.writes).toEqual([]);
    expect(pending.getState().current?.view.title).toBe("Add the server wiki?");
    await act(async () => void (await new Promise((r) => setTimeout(r, 320))));
    await act(async () => confirmPending(ctx()));
    await settle(3);
    expect(mock.settingsHost!.writes).toEqual([{ key: "mcp.wiki", value: { type: "remote", url: "https://mcp.wiki.example.com/mcp" }, confirmed: true }]);
    await act(async () => void (await change([{ row: entryRow(settingsData.getState(), "github") }], trusted, ctx())));
    await settle(2);
    expect(mock.settingsHost!.writes.at(-1)).toEqual({ key: "mcp.github", value: undefined, confirmed: false });
    expect(pending.getState().current).toBeNull();
  });

  it("Remove, refused: the note that adding the server left does not close the sheet, and the refusal is said (T135-002)", async () => {
    const { root } = await open();
    act(() => notes.setState({ "mcp.github": { kind: "saved", text: "Saved. New chats use it." } }));
    act(() => openServers("server", "github"));
    await settle(2);
    const socket = sockets.at(-1)!;
    const deliver = socket.deliver.bind(socket);
    const sent = () => socket.sent.map((f) => JSON.parse(f) as { id: unknown; method?: string }).find((f) => f.method === "settings/set");
    socket.deliver = (text) => ((JSON.parse(text) as { id?: unknown }).id === sent()?.id && sent() ? undefined : deliver(text));
    hand.real = true;
    act(() => button(root, "Remove github")!.click());
    await settle(3);
    expect(serverView.getState().name).toBe("github"); // no answer yet
    deliver(JSON.stringify({ jsonrpc: "2.0", id: sent()!.id, error: { code: ErrorCode.SettingsRefused, message: "settings: stale", data: { reason: "stale" } } }));
    await settle(3);
    expect(serverView.getState().name).toBe("github");
    expect(root.querySelector(".page-error")?.textContent).toContain("changed outside this page");
  });

  it("a change right after another is sent once the page has read what the first one saved (T135-002)", async () => {
    await connect(settingsOptions);
    await act(async () => void (await loadSettings(controller!)));
    const socket = sockets.at(-1)!;
    const deliver = socket.deliver.bind(socket);
    const reads = () => socket.sent.filter((f) => f.includes('"settings/get"')).map((f) => (JSON.parse(f) as { id: unknown }).id);
    const writes = () => socket.sent.filter((f) => f.includes('"settings/set"')).length;
    const before = reads().length;
    let held: string | null = null;
    socket.deliver = (text) => (reads().slice(before).includes((JSON.parse(text) as { id?: unknown }).id) ? void (held = text) : deliver(text));
    const row = (key: string) => settingsData.getState().host!.rows.find((r) => r.key === key)!;

    const first = change([{ row: row("mcp.github.required"), value: true }], trusted, ctx());
    const second = change([{ row: entryRow(settingsData.getState(), "github") }], trusted, ctx());
    expect(await first).toBe("saved");
    await settle(3);
    expect(held).not.toBeNull();
    expect(writes()).toBe(1);
    deliver(held!);
    expect(await second).not.toBe("refused");
    expect(writes()).toBe(2);
  });
});
