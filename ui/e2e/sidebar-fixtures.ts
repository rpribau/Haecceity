// The projects and chats of the approved mock (ui-mock-3/sidebar-data.js) behind PlacesHost, and the two ways into a page:
// the app's window and `hae serve`. For sidebar.spec.ts and sidebar-places.test.tsx.
import type { Page } from "@playwright/test";
import type { PlacesListResult } from "../src/gen";
import { folderHost, HOSTILE } from "./chooser-fixtures";
import { MOCK_DEFAULTS, type MockSession } from "./mock-wire";
import { PlacesHost, placesSockets, PlacesWindow, type PlaceFixture } from "./places-host";

const [H, D] = [60, 24 * 60];
const NOW = Date.now();
/** `m`: how long ago, in minutes. */
const chat = (id: string, title: string, m: number): MockSession => ({ id, title, updated_ms: NOW - m * 60_000, history: [{ role: "user", content: title }] as never });

export const ID = { tamarind: "3fa9c1d2", harbour: "0b77e1aa", notes: "5c21d0e4", warehouse: "9a8b7c6d", web: "11112222", web2: "33334444", gone: "deadbeef", hostile: "0bad0bad" };

export const tamarind = (): PlaceFixture => ({
  id: ID.tamarind,
  name: "tamarind",
  path: "~/code/tamarind",
  sessions: [
    chat("t1", "Retry budget for uploads", 4),
    chat("t2", "Why does the upload client hang on 429?", 3 * H),
    chat("t3", "Move the ceiling into tamarind.toml", D + 2 * H),
    chat("t4", "Make the client again from the schema", 2 * D),
    chat("t5", "Shorter log lines for the command line", 4 * D),
    chat("t6", "What changed in the schema since March", 9 * D),
    chat("t7", "Read the crash report from the nightly run", 12 * D),
  ],
});
export const harbour = (): PlaceFixture => ({
  id: ID.harbour,
  name: "harbour-maps",
  path: "~/code/harbour-maps",
  sessions: [chat("h1", "Tide tables for the winter", 50), chat("h2", "Labels overlap at the smallest zoom", D), chat("h3", "Pick a licence for the chart data", 6 * D)],
});
export const notes = (): PlaceFixture => ({
  id: ID.notes,
  name: "field-notes",
  path: "~/Documents/field-notes",
  sessions: [chat("n1", "Put the bird counts in one table", 3 * D), chat("n2", "Spelling of the place names", 20 * D)],
});
export const loose = (): PlaceFixture => ({
  id: "-",
  sessions: [
    chat("l1", "Sort the invoices by month", 25),
    chat("l2", "Which port is in use on this machine?", D),
    chat("l3", "A shorter letter to the landlord", 3 * D),
    chat("l4", "What is a good name for a boat?", 5 * D),
    chat("l5", "Convert the recipe to grams", 8 * D),
  ],
});
/** Two hundred chats. */
export const warehouse = (): PlaceFixture => ({
  id: ID.warehouse,
  name: "warehouse",
  path: "~/code/warehouse",
  sessions: Array.from({ length: 200 }, (_, i) => chat(`w${i}`, `${["Test", "Simplify", "Review", "Rename"][i % 4]} the ${["invoice export", "order queue", "price table", "stock count", "tax rules"][i % 5]} ${i}`, 10 + i * i * 6)),
});
const small = (id: string, name: string, path: string, titles: string[], from: number, more: Partial<PlaceFixture> = {}): PlaceFixture => ({ id, name, path, sessions: titles.map((t, i) => chat(`${id}${i}`, t, from + i * 2 * D)), ...more });
export const web = () => small(ID.web, "web", "~/work/web", ["Dark colours for the header", "The menu does not close on a phone"], 2 * H);
export const web2 = () => small(ID.web2, "web", "~/garden-club/web", ["Dates of the spring walks"], 2 * D);
export const gone = () => small(ID.gone, "almanac", "~/code/almanac", ["Moon phases for next year", "Print sizes"], 14 * D, { gone: true });

export const few = (): PlaceFixture[] => [loose(), tamarind(), harbour(), notes()];
export const twelve = (): PlaceFixture[] => [
  loose(),
  tamarind(),
  warehouse(),
  harbour(),
  web(),
  web2(),
  notes(),
  small("44440001", "recipes", "~/Documents/recipes", ["Scale the bread to six loaves", "One index for all of them"], 5 * D),
  small("44440002", "dotfiles", "~/code/dotfiles", ["One prompt for both shells"], 7 * D),
  small("44440003", "choir-schedule", "~/code/choir-schedule", ["Rehearsals clash in May", "Send the list as a calendar"], 9 * D),
  small("44440004", "ledger", "~/work/ledger", ["Round to cents once, at the end"], 13 * D),
  gone(),
  small(ID.hostile, HOSTILE, `~/Downloads/${HOSTILE}`, ["What is in this folder?"], 40 * D),
];

/** Any folder the page asks for becomes a project on top, as the engine does it. */
export function withFolders(host: PlacesHost): PlacesHost {
  const list = (): PlacesListResult => host.list();
  host.folders = {
    list: (params) => folderHost(list()).request("folders/list", params),
    open(path) {
      const had = host.fixtures.find((f) => f.path === path);
      if (had) return had.id;
      host.fixtures.splice(1, 0, { id: "0000000a", name: path.split("/").at(-1)!, path, sessions: [] });
      return "0000000a";
    },
  };
  return host;
}

/** Opens the page in the app's window over these places. */
export async function openApp(page: Page, host: PlacesHost, search = ""): Promise<PlacesWindow> {
  const win = new PlacesWindow(host);
  await page.exposeFunction("haeSays", (m: string) => win.ipc(m));
  await page.addInitScript(() => {
    const w = globalThis as unknown as { ipc: unknown; haePlaces: boolean; haeSays(m: string): void };
    w.ipc = { postMessage: (m: string) => w.haeSays(m) };
    w.haePlaces = true;
  });
  await page.route("**/rx", async (route) => {
    const { status, headers, body } = await win.rx();
    await route.fulfill({ status, headers, body }).catch(() => {});
  });
  await page.route("**/start?p=*", (route) => route.fulfill({ status: win.start(new URL(route.request().url()).searchParams.get("p")!) }));
  await page.goto(`/${search}`);
  return win;
}

/** Opens the page of `hae serve` over these places, with the page's own chooser. */
export async function openWeb(page: Page, host: PlacesHost, search = ""): Promise<void> {
  const { factory } = placesSockets(withFolders(host));
  await page.route("**/pair", (route) => route.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ token: MOCK_DEFAULTS.token }) }));
  await page.routeWebSocket(/\/ws(\?|$)/, (ws) => {
    const socket = factory(ws.url());
    const early: string[] = [];
    socket.onopen = () => early.splice(0).forEach((m) => socket.send(m));
    socket.onmessage = (e) => ws.send(String(e.data));
    socket.onclose = (e) => void ws.close({ code: e.code, reason: e.reason });
    ws.onMessage((m) => ((socket as { readyState?: number }).readyState === 1 ? socket.send(String(m)) : void early.push(String(m))));
  });
  await page.goto(`/${search}#pair=${MOCK_DEFAULTS.secret}`);
}
