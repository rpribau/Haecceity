// SB8 (SIDEBAR.md §5.3, §8.1): the projects in the sidebar and Go to anything over the places store, without a wire:
// what stands where. The keys, the mouse and the drawing are e2e/sidebar.spec.ts's.
import { act } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const open = vi.hoisted(() => vi.fn());
vi.mock("../src/dialogs/PlaceSheets", () => ({ openPlaceSheet: open, PlaceSheetHost: () => null }));

import { PlacesHost, type PlaceFixture } from "../e2e/places-host";
import { few, gone, harbour, ID, loose, tamarind, twelve, web, web2 } from "../e2e/sidebar-fixtures";
import type { ChatState } from "../src/gen";
import { NO_PLACES, places, type PlacesState } from "../src/state/places";
import { slot } from "../src/state/store";
import { placeChats, placeProjects } from "../src/views/Palette";
import { Sidebar } from "../src/views/Sidebar";
import { reset } from "./places-helpers";
import { mount } from "./render-helpers";

beforeEach(() => {
  reset();
  open.mockClear();
});

const state = (fixtures: PlaceFixture[], more: Partial<PlacesState> = {}): PlacesState => ({
  ...NO_PLACES,
  many: true,
  noFolder: true,
  list: new PlacesHost(fixtures).list(),
  folders: { machine: "marlin", browse: true },
  live: { "-": { state: "awake", detail: "", chats: {} } },
  ...more,
});
const awake = (chats: Record<string, ChatState>) => ({ state: "awake" as const, detail: "", chats });
const draw = async (s: PlacesState, shows = "") => {
  places.setState(s);
  slot.setState({ sessionId: shows });
  const root = await mount(<Sidebar ready />);
  const section = (name: string) => root.querySelector<HTMLElement>(`section[aria-label="${name}"]`)!;
  const rows = (name: string) => [...section(name).querySelectorAll(".session-title")].map((t) => t.textContent);
  return { root, section, rows, press: (el: Element | null) => act(async () => (el as HTMLElement).click()) };
};
const byLabel = (root: Element, label: string) => root.querySelector(`[aria-label="${label}"]`);

describe("what stands in the sidebar", () => {
  it("the projects in their order, five chats of each, three with no folder, and that section last", async () => {
    const { root, rows, section } = await draw(state(few()));
    expect([...root.querySelectorAll(".session-scroll > section")].map((s) => s.getAttribute("aria-label"))).toEqual(["tamarind", "harbour-maps", "field-notes", "No folder"]);
    expect([rows("tamarind").length, rows("harbour-maps").length, rows("No folder").length]).toEqual([5, 3, 3]);
    expect(section("tamarind").querySelector(".sb-more")!.textContent).toBe("2 more");
    expect(section("No folder").querySelector(".sb-more")!.textContent).toBe("2 more");
    expect(section("harbour-maps").querySelector(".sb-more")).toBeNull();
  });

  it("more_shows_twenty", async () => {
    const { rows, section, press } = await draw(state(twelve()));
    const more = () => section("warehouse").querySelector(".sb-more .side-row")!;
    expect(more().textContent).toBe("195 more");
    await press(more());
    expect([rows("warehouse").length, more().textContent]).toEqual([25, "175 more"]);
  });

  it("one more chat takes the room of “1 more”", async () => {
    const six = { ...tamarind(), sessions: tamarind().sessions!.slice(0, 6) };
    const { rows, section } = await draw(state([loose(), six]));
    expect([rows("tamarind").length, section("tamarind").querySelector(".sb-more")]).toEqual([6, null]);
  });

  it("the_open_chat_is_never_behind_more, nor one that waits or runs; a failed one can be", async () => {
    const live = { "-": awake({}), [ID.warehouse]: awake({ w150: "waiting", w160: "running", w170: "failed" }) };
    const { root, section } = await draw(state(twelve(), { live, shown: ID.warehouse, noFolder: false }), "w199");
    const ids = [...section("warehouse").querySelectorAll("a")].map((a) => a.getAttribute("href"));
    expect(ids.slice(5)).toEqual(["?session=w150", "?session=w160", "?session=w199"]);
    expect(root.querySelector('a[aria-current="page"]')!.getAttribute("href")).toBe("?session=w199");
    expect(section("warehouse").querySelector(".sb-more")!.textContent).toBe("192 more");
  });

  it("a_folded_project_says_what_waits, before what runs or failed", async () => {
    const fixtures = () => [loose(), { ...tamarind(), folded: true }, { ...harbour(), folded: true }];
    const live = { "-": awake({}), [ID.tamarind]: awake({ t1: "failed", t2: "running", t7: "waiting" }), [ID.harbour]: awake({ h1: "failed" }) };
    const { rows, section } = await draw(state(fixtures(), { live, shown: ID.harbour, noFolder: false }), "h2");
    expect([rows("tamarind"), rows("harbour-maps")]).toEqual([[], []]);
    expect(section("tamarind").querySelector("h2")!.textContent).toContain("waits for you");
    expect(section("harbour-maps").querySelector("h2")!.textContent).toContain("failed");
    expect(section("tamarind").querySelector(".sb-here")).toBeNull();
    expect(section("harbour-maps").querySelector(".sb-here")).not.toBeNull();
  });

  it("two folders of one name say where they stand; a gone one starts no chat; a hostile name is written out", async () => {
    const { root, section } = await draw(state([loose(), web(), web2(), gone(), twelve().at(-1)!]));
    expect(section("web, in work")).not.toBeNull();
    expect(section("web, in garden-club")).not.toBeNull();
    expect(byLabel(section("almanac, folder not found"), "New chat in almanac")).toBeNull();
    expect(root.textContent).toContain("photos\\u{202e}gnp.exe");
    expect(root.innerHTML).not.toContain("\u202e");
  });

  it("a page whose engine gives no chooser has no folder button", async () => {
    const { root } = await draw(state([{ id: "-", sessions: [] }], { folders: null }));
    expect(root.textContent).toContain("A folder you open is a project");
    expect(root.textContent).not.toContain("Open a folder…");
    expect(byLabel(root, "Open a folder…")).toBeNull();
    expect(byLabel(root, "New chat")).not.toBeNull();
  });

  it("with one place and no folder the sidebar is as before, and Knowledge says what it needs", async () => {
    const { root } = await draw({ ...NO_PLACES, noFolder: true });
    expect([root.querySelector(".sb-head"), root.querySelector(".project-name")!.textContent]).toEqual([null, "Haecceity"]);
    const knowledge = [...root.querySelectorAll("button")].find((b) => b.textContent === "Knowledge")!;
    expect([knowledge.disabled, knowledge.title]).toEqual([true, "A project has this. Open a folder, or a chat of a project."]);
  });
});

describe("the menu of a chat", () => {
  const items = (root: Element) => [...root.querySelectorAll<HTMLButtonElement>("[role=menuitem]")];

  it("only a chat with no folder moves; both sheets get the chat, its title and the way back", async () => {
    const { root, press } = await draw(state(few()));
    await press(byLabel(root, "More about “Tide tables for the winter”"));
    expect(items(root).map((i) => i.textContent)).toEqual(["RenameF2", "Forget this chat…"]);
    const more = byLabel(root, "More about “Sort the invoices by month”")!;
    await press(more);
    expect(items(root).map((i) => i.textContent)).toEqual(["RenameF2", "Move to a project…", "Forget this chat…"]);
    await press(items(root)[1]!);
    expect(items(root)).toEqual([]);
    expect(open.mock.calls[0]![0]).toMatchObject({ kind: "move", chat: "l1", title: "Sort the invoices by month" });
    (document.activeElement as HTMLElement).blur();
    open.mock.calls[0]![0].back();
    expect(document.activeElement).toBe(more);
  });

  it("while it runs or waits both are off, and say so", async () => {
    const { root, press } = await draw(state(few(), { live: { "-": awake({ l1: "waiting" }) } }));
    await press(byLabel(root, "More about “Sort the invoices by month”"));
    expect(items(root).map((i) => [i.textContent, i.disabled])).toEqual([["RenameF2", false], ["Move to a project…Stop it first", true], ["Forget this chat…Stop it first", true]]);
  });
});

describe("Go to anything", () => {
  it("finds a chat by its words and its project's, and tells two of one title apart", () => {
    const twice = { ...harbour(), sessions: [...harbour().sessions!, { ...harbour().sessions![0]!, id: "h9" }] };
    const s = state([loose(), tamarind(), twice]);
    expect(placeChats(s, "harbour tide", null).map((r) => [r.id, r.label, r.where])).toEqual([["h1", "Tide tables for the winter", "harbour-maps"], ["h9", "Tide tables for the winter", "harbour-maps"]]);
    expect(placeChats(s, "invoices", null).map((r) => r.where)).toEqual(["No folder"]);
    // Newest first over all of them; one place alone, with its ages.
    expect(placeChats(s, "", null).slice(0, 3).map((r) => r.id)).toEqual(["t1", "l1", "h1"]);
    expect(placeChats(s, "", ID.tamarind).map((r) => r.where)).toEqual(["4 min", "3 h", "1 d", "2 d", "4 d", "1 wk", "1 wk"]);
    expect(placeChats(s, "harbour", ID.tamarind)).toEqual([]);
  });

  it("finds a project by its name or its folder", () => {
    expect(placeProjects(state(twelve()), "garden").map((r) => [r.label, r.where])).toEqual([["web in garden-club", "~/garden-club/web"]]);
    expect(placeProjects(state(twelve()), "photos")[0]!.label).toBe("photos\\u{202e}gnp.exe");
  });
});
