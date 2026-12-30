// SB7: the pool of the page in a browser (SIDEBAR.md §2.3): one WebSocket a place, `?place=` in the address.
import { afterEach, beforeEach, expect, it } from "vitest";
import { placesSockets, type PlacesHost } from "../e2e/places-host";
import { MOCK_DEFAULTS } from "../e2e/mock-wire";
import { places } from "../src/state/places";
import { connection, slot } from "../src/state/store";
import { Controller } from "../src/state/app";
import type { Choosing } from "../src/views/FolderChooser";
import { HARBOUR, reset, TAMARIND, threePlaces, toasts, until } from "./places-helpers";

const [T, H] = [TAMARIND!, HARBOUR!];
let host: PlacesHost;
let c: Controller;
let sockets: ReturnType<typeof placesSockets>;
let address: (string | undefined)[];
let timers: (() => void)[];
let chosen: Choosing | null = null;

async function open(search = "", prepare = (_: PlacesHost) => {}): Promise<void> {
  host = threePlaces();
  prepare(host);
  sockets = placesSockets(host);
  [address, timers] = [[], []];
  c = new Controller({ url: "ws://127.0.0.1:1/ws", token: MOCK_DEFAULTS.token, socket: sockets.factory, search, choose: (o) => (chosen = o), setSession: (id, place) => (address = [id, place]), setTimer: (run) => timers.push(run) });
  await c.connect();
}
const inits = () => host.lines.filter((l) => JSON.parse(l.line).method === "initialize").map((l) => l.place);

beforeEach(reset);
afterEach(() => c.stop());

it("a chat of the address opens in its own place, and the address follows", async () => {
  await open("?session=ses_tam");
  expect(slot.getState().sessionId).toBe("ses_tam");
  expect(address).toEqual(["ses_tam", T]);
  expect(inits()).toEqual(["-", T]);
  expect(connection.getState().project!.name).toBe("tamarind");
  await c.newChat("-");
  expect(address).toEqual([slot.getState().sessionId, undefined]);
  expect(places.getState().noFolder).toBe(true);
});

it("the address's place is used for a chat that is on no list, and only when it is on the list", async () => {
  await open(`?session=ses_never&place=${H}`);
  expect(places.getState().shown).toBe(H);
  expect(slot.getState().sessionId).not.toBe("ses_never");
  c.stop();
  reset();
  await open("?place=ffffffff");
  expect(places.getState().shown).toBe("-");
  expect(inits()).toEqual(["-"]);
});

it("a place that cannot open at the start gives a chat with no folder, and says why", async () => {
  await open("?session=ses_tam", (h) => (h.refuse[T] = { end: "full" }));
  expect(places.getState().shown).toBe("-");
  expect(connection.getState().status).toBe("ready");
  expect(toasts()[0]).toContain("Four projects are working");
});

it("a lost server is one reconnect for every place, with the chat of the project on screen", async () => {
  await open("?session=ses_tam");
  for (const place of [T, "-"]) sockets.close(place, 1006);
  await until("the banner", () => connection.getState().status === "reconnecting");
  await until("one timer", () => timers.length === 1);
  timers[0]!();
  await until("it is back", () => connection.getState().status === "ready");
  expect(timers).toHaveLength(1);
  expect(inits()).toEqual(["-", T, "-", T]);
  expect(slot.getState()).toMatchObject({ slot: `${T}:s1`, sessionId: "ses_tam" });
});

it("a project whose engine died is started again by the person only", async () => {
  await open("?session=ses_tam");
  sockets.close(T, 1011, "stopped");
  await until("the end", () => connection.getState().status === "stopped");
  expect(timers).toEqual([]);
  await c.startAgain();
  expect(connection.getState().status).toBe("ready");
  expect(slot.getState().sessionId).toBe("ses_tam");
});

it("what only the home engine answers goes to it, from a chat of a project", async () => {
  await open("?session=ses_tam");
  c.openFolder();
  expect(chosen).toMatchObject({ browse: true, places: { machine: "marlin" } });
  // The chooser asks through the controller: the project on screen has no such methods.
  chosen!.done({ ...(await chosen!.client.request<{ id: string }>("places/open", { path: "~/code/harbour" })), name: "harbour", path: "~/code/harbour" });
  await until("the project", () => places.getState().shown === H);
  expect(host.lines.filter((l) => l.line.includes('"places/open"')).map((l) => l.place)).toEqual(["-"]);
  expect(host.lines.filter((l) => l.line.includes('"places/')).every((l) => l.place === "-")).toBe(true);
});
