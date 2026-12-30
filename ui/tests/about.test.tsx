// Settings › About (notes/ABOUT.md): the mark, the version and the build, the updates in a browser, the
// project's licence alone, the documentation. The app's side is in desktop.test.tsx.
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { act } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { aboutOptions, UPDATES } from "../e2e/about-fixtures";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import { DOCS, PAGE_BUILD } from "../src/pages/settings/About";
import { settingsData } from "../src/pages/settings/data";
import { Settings } from "../src/pages/settings/Settings";
import { controller, start } from "../src/start";
import { emptySlot } from "../src/state/slot";
import { connection, slot } from "../src/state/store";
import { installLine } from "../src/wire/app";
import { sourcesSha256 } from "../vite.config";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

const REPO = join(process.cwd(), "..");

async function open(options: MockWireOptions = aboutOptions(PAGE_BUILD)) {
  const mock = createMockWire(options);
  slot.setState(emptySlot);
  connection.setState({ status: "connecting", server: undefined });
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
    for (let i = 0; i < 400 && connection.getState().status !== "ready"; i++) await new Promise((r) => setTimeout(r, 5));
  });
  const root = await mount(<Settings tab="about" />);
  return root.querySelector<HTMLElement>(".sbody")!;
}
const part = (body: Element, id: string) => body.querySelector<HTMLElement>(`#set-about-${id}`)!;
const button = (el: Element, name: string) => [...el.querySelectorAll("button")].find((b) => (b.getAttribute("aria-label") ?? b.textContent) === name);

afterEach(() => {
  controller?.stop();
  vi.unstubAllGlobals();
  document.body.innerHTML = "";
});

describe("Settings › About", () => {
  it("has its parts in their order, and nothing else", async () => {
    const body = await open();
    expect([...body.querySelectorAll('[id^="set-about-"]')].map((e) => e.id.slice(10))).toEqual(["version", "updates", "update-check", "licence", "documentation"]);
    expect(part(body, "version").querySelector("img")?.getAttribute("src")).toMatch(/haecceity\.png$/);
    expect(part(body, "version").textContent).toContain("Haecceity");
    expect(button(body, "Check the setup")).toBeUndefined(); // in Server and data
  });

  it("says the engine's version and the build, each with Copy", async () => {
    const copied: string[] = [];
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText: async (t: string) => void copied.push(t) } });
    const top = part(await open(), "version");
    expect(top.querySelector(".about-version")?.textContent).toContain("0.3.2");
    expect(top.querySelector(".about-build")?.textContent).toContain(`build ${PAGE_BUILD}`);
    expect(top.textContent).not.toMatch(/Development build|another build/);
    await act(async () => button(top, "Copy the version")!.click());
    await act(async () => button(top, "Copy the build")!.click());
    expect(copied).toEqual(["0.3.2", PAGE_BUILD]);
  });

  it("names its build as BUILD.json and hae --version do", () => {
    expect(PAGE_BUILD).toBe(sourcesSha256().slice(0, 12));
  });

  it("says a development build", async () => {
    expect(part(await open({ ...aboutOptions(PAGE_BUILD), version: "0.3.3-dev" }), "version").textContent).toContain("Development build");
  });

  it("says when page and engine are of different builds; an older host that names no build is no difference", async () => {
    const said = part(await open(aboutOptions("0123456789ab")), "version").querySelector('[role="status"]')?.textContent;
    expect(said).toBe(`This page is of another build (${PAGE_BUILD}) than the Haecceity that runs (0123456789ab). Reload the page.`);
    controller?.stop();
    expect(part(await open({ ...aboutOptions(PAGE_BUILD), webUi: undefined }), "version").querySelector('[role="status"]')).toBeNull();
  });

  it("today: the install line of the newest stable version, with Copy", async () => {
    const updates = part(await open(), "updates");
    expect(updates.textContent).toContain("Run the install line again.");
    expect(updates.querySelector(".install-line span")?.textContent).toBe(installLine());
    expect(readFileSync(join(REPO, "README.md"), "utf8")).toContain(installLine());
    expect(button(updates, "Copy the install line")).toBeDefined();
  });

  it("a newer version in a browser: the command, never a button [U21]; none known is not \"the newest\" [U28]", async () => {
    const updates = part(await open(aboutOptions(PAGE_BUILD, UPDATES.new)), "updates");
    expect(updates.textContent).toContain("0.3.3 is out. You have 0.3.2.");
    expect(updates.querySelector(".install-line span")?.textContent).toBe("hae update");
    expect(button(updates, "Update")).toBeUndefined();
    controller?.stop();
    const none = part(await open(aboutOptions(PAGE_BUILD, UPDATES.none)), "updates");
    expect(none.textContent).toContain("No newer version is known. Haecceity asks once a day.");
    expect(none.textContent).not.toContain("is the newest version.");
    expect(none.querySelector(".install-line span")?.textContent).toBe(installLine());
  });

  it("the check switched off is said, with the install line", async () => {
    const options = aboutOptions(PAGE_BUILD);
    const updates = part(await open(options), "updates");
    expect(updates.textContent).not.toContain("you switched it off");
    await act(async () => {
      settingsData.setState((s) => ({ ...s, host: s.host && { ...s.host, rows: s.host.rows.map((r) => (r.key === "update.check" ? { ...r, value: false } : r)) } }));
      await new Promise((r) => setTimeout(r, 40)); // a store tells its readers once a frame
    });
    expect(updates.textContent).toContain("you switched it off");
    expect(updates.querySelector(".install-line span")?.textContent).toBe(installLine());
  });

  it("the licence is the project's one line, as the program prints it, and no third-party licence is there", async () => {
    const body = await open();
    const licence = part(body, "licence");
    expect(licence.textContent).toBe("MIT licenceCopyright (c) 2026 rpribau");
    expect(readFileSync(join(REPO, "crates/hae/src/main.rs"), "utf8")).toContain('"Copyright (c) 2026 rpribau. MIT licence;');
    expect(readFileSync(join(REPO, "LICENSE"), "utf8")).toContain("Copyright (c) 2026 rpribau\n");
    expect(body.textContent!.match(/licen[cs]e/gi)).toHaveLength(1);
    expect(body.innerHTML).not.toMatch(/licenses\.txt|third.party|\bOFL\b|\bISC\b|Apache|BSD|Inter\b|Lucide/i);
  });

  it("the third-party notices still ship: in the bundle, beside the program, and by the palette", () => {
    const web = join(REPO, "crates/hae-serve/web");
    expect(readdirSync(web)).toContain("THIRD-PARTY-NOTICES.txt");
    const release = readFileSync(join(REPO, ".github/workflows/release.yml"), "utf8");
    expect(release).toContain("LICENSE NOTICE.md THIRD-PARTY-LICENSES.md");
    expect(release).toContain("WEB-UI-THIRD-PARTY-NOTICES.txt");
    expect(readFileSync(join(process.cwd(), "src/views/Palette.tsx"), "utf8")).toContain('window.open("/licenses.txt"');
  });

  it("Documentation opens the site in a new tab without a way back", async () => {
    const links = (await open()).querySelectorAll("a");
    expect(links).toHaveLength(1);
    const [docs] = links;
    expect(docs!.textContent).toBe("Documentation");
    expect(docs!.getAttribute("href")).toBe(DOCS);
    expect(DOCS).toBe("https://haecceity.rpribau.dev/docs");
    expect(docs!.target).toBe("_blank");
    expect(docs!.rel).toBe("noopener noreferrer");
  });
});
