// Settings › Team and forges (SETTINGS-UI.md §9.6 with [A5], [A11]; package ST6d): the team rows in words, the forge
// list, "Add your own Gitea" in its three parts, a forge's sheet signed in and not, the words the Team place gains, and
// no text that sends a person to a file or a terminal. The writes themselves (trusted clicks, the host's confirmation)
// are e2e/team-settings.spec.ts and, on the real binary, e2e/real-settings.spec.ts.
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import { ROOT_PEM, teamOptions } from "../e2e/team-settings-fixtures";
import { settingsData } from "../src/pages/settings/data";
import { notes, pending } from "../src/pages/settings/save";
import { Settings } from "../src/pages/settings/Settings";
import { certificatesIn, forgeView, hostOfAddress, openAddGitea } from "../src/pages/settings/team/Forges";
import { start, controller } from "../src/start";
import { openPage, pages } from "../src/state/dialogs";
import { emptySlot } from "../src/state/slot";
import { connection, slot, useStore } from "../src/state/store";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

const frame = () => new Promise((r) => setTimeout(r, 30));
async function settle(n = 8) {
  for (let i = 0; i < n; i++) await act(async () => void (await frame()));
}

async function open(options: MockWireOptions) {
  const mock = createMockWire(options);
  slot.setState(emptySlot);
  settingsData.setState((s) => ({ ...s, host: null, loaded: false }));
  notes.setState({});
  pending.setState({ current: null });
  forgeView.setState({ screen: null });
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
  });
  act(() => openPage("settings", "team"));
  const Place = () => {
    const tab = useStore(pages, (s) => s.tab);
    return tab ? <Settings tab={tab} /> : null;
  };
  const root = await mount(<Place />);
  await settle();
  return { mock, root };
}

const button = (root: Element, name: string | RegExp) => [...root.querySelectorAll("button")].find((b) => (typeof name === "string" ? b.textContent?.trim() === name : name.test(b.textContent ?? "")));

describe("the address and the certificate file, read by the page", () => {
  it("an address is a host in lower case, as the address bar has it, never github.com", () => {
    expect(hostOfAddress("  HTTPS://Git.Home.Lan:3000/tamarind/team ")).toEqual({ host: "git.home.lan:3000" });
    expect(hostOfAddress("git.home.lan")).toEqual({ host: "git.home.lan" });
    for (const bad of ["", "not an address", "git..lan", "-x.lan", "a.lan:99999999", "a.lan:70000"]) expect("problem" in hostOfAddress(bad), bad).toBe(true);
    expect(hostOfAddress("github.com:443")).toEqual({ problem: "github.com is built in: it needs nothing here." });
  });

  it("counts the certificates of a file", () => {
    expect(certificatesIn(ROOT_PEM)).toBe(1);
    expect(certificatesIn(ROOT_PEM + ROOT_PEM)).toBe(2);
    expect(certificatesIn("hello")).toBe(0);
  });
});

describe("Settings › Team and forges against the mock wire", () => {
  afterEach(() => {
    controller?.stop();
    act(() => openPage(null));
    document.body.innerHTML = "";
  });

  it("the team rows in words: your team with Open Team, the three choices, the two lists", async () => {
    const { root } = await open(teamOptions());
    const row = (id: string) => root.querySelector(`[data-row="${id}"]`)!;
    expect(row("team.repository").textContent).toContain("https://git.home.lan/tamarind/team.git");
    expect(button(row("team.repository"), "Open Team")).toBeDefined();
    expect([...row("team.publish").querySelectorAll('[role="radio"] b')].map((b) => b.textContent)).toEqual(["Ask me", "Publish by itself", "Do not publish"]);
    expect([...row("team.level").querySelectorAll('[role="radio"]')].map((b) => b.textContent)).toEqual(["What was worked on", "Also the notes"]);
    expect([...row("team.chats.share").querySelectorAll('[role="radio"]')].map((b) => b.textContent)).toEqual(["Nothing", "Notes", "Notes and excerpts"]);
    expect(row("team.redact").textContent).toContain("*.pem");
    expect(row("team.redact_labels").querySelector('input[aria-label="Add to Never published: words"]')).not.toBeNull();
    act(() => button(row("team.repository"), "Open Team")!.click());
    expect(pages.getState().page).toBe("team");
  });

  it("the forges: github.com built in, your own Gitea with its state; nothing sends you to a file or a terminal", async () => {
    const { root } = await open(teamOptions());
    const forges = root.querySelector('ul[aria-label="Forges"]')!;
    const items = [...forges.querySelectorAll("li")];
    expect(items.map((li) => li.querySelector("b")?.textContent)).toEqual(["github.com", "git.home.lan"]);
    expect(items[0]!.textContent).toContain("Built in");
    expect([...items[0]!.querySelectorAll("button")].map((b) => b.textContent)).toEqual(["Sign in"]); // github.com has no sheet ([A11])
    expect(items[1]!.textContent).toContain("Gitea");
    expect(items[1]!.textContent).toContain("Not signed in");
    expect(items[1]!.textContent).toContain("On your own network · your own certificate");
    // A host not added yet is not listed.
    expect(forges.textContent).not.toContain("git.lab.lan");
    const text = root.querySelector(".sbody")!.textContent!;
    for (const bad of ["hae forge", "in a terminal", "config", "hae.jsonc", '{"', "TEAM.md"]) expect(text, bad).not.toContain(bad);
  });

  it("Add your own Gitea: its address (checked), your network (on), your certificate; a script's click sends nothing", async () => {
    const { mock, root } = await open(teamOptions());
    act(() => button(root, "Add your own Gitea")!.click());
    await settle(2);
    expect(root.querySelector("h2")?.textContent).toBe("Add your own Gitea");
    expect(root.querySelector('[aria-current="step"]')?.textContent).toBe("1. Its address");
    const input = root.querySelector<HTMLInputElement>(".st-field input")!;
    expect(input.value).toBe(""); // P3: never prefilled
    act(() => button(root, "Next")!.click());
    await settle(1);
    expect(root.querySelector('[role="alert"]')?.textContent).toBe("Type its address.");
    const type = (v: string) => act(() => {
      const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
      set.call(input, v);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    type("git.home.lan");
    act(() => button(root, "Next")!.click());
    await settle(1);
    expect(root.querySelector('[role="alert"]')?.textContent).toContain("git.home.lan is in your forges already");
    type("https://Git.Lab.Lan/");
    act(() => button(root, "Next")!.click());
    await settle(1);
    expect(root.querySelector('[aria-current="step"]')?.textContent).toBe("2. Your network");
    expect(root.querySelector('[role="switch"][aria-label="It is on my own network"]')?.getAttribute("aria-checked")).toBe("true");
    act(() => button(root, "Next")!.click());
    await settle(1);
    expect(root.querySelector('[aria-current="step"]')?.textContent).toBe("3. Your certificate");
    expect(root.textContent).toContain("If your browser warned you the first time you opened git.lab.lan");
    // A file that is not a certificate, then the certificate.
    const file = root.querySelector<HTMLInputElement>('input[type="file"]')!;
    expect(file.accept).toBe(".pem,.crt,.cer");
    const choose = async (name: string, text: string) => {
      Object.defineProperty(file, "files", { value: [new File([text], name)], configurable: true });
      await act(async () => void file.dispatchEvent(new Event("change", { bubbles: true })));
      await settle(2);
    };
    await choose("notes.txt", "hello");
    expect(root.querySelector('[role="alert"]')?.textContent).toContain("This file is not a certificate file");
    await choose("home-ca.pem", ROOT_PEM);
    expect(root.querySelector('[role="alert"]')).toBeNull();
    expect(root.textContent).toContain("home-ca.pem · 1 certificate");
    const add = button(root, "Add git.lab.lan")!;
    act(() => add.click()); // not trusted
    await settle(3);
    expect(mock.settingsHost!.writes).toEqual([]);
    expect(pending.getState().current).toBeNull();
    expect(root.querySelector('[role="alert"]')?.textContent).toContain("only a click or a key of yours");
  });

  it("a forge signed in: its network and certificate are not offered, with the reason ([A11])", async () => {
    const { root } = await open(teamOptions(true));
    const item = [...root.querySelectorAll('ul[aria-label="Forges"] li')][1]!;
    expect(item.textContent).toContain("Signed in");
    act(() => button(item, "Open")!.click());
    await settle(2);
    expect(root.querySelector("h2")?.textContent).toBe("git.home.lan");
    expect(root.querySelector(".note")?.textContent).toContain("Sign out of git.home.lan first.");
    expect(root.querySelector('[role="switch"], input[type="file"]')).toBeNull();
    act(() => button(root, "‹ Team and forges")!.click());
    await settle(1);
    expect(root.querySelector("h2")?.textContent).toBe("Team and forges");
  });

  it("a forge not signed in: its network as a switch, its certificate with Choose another and Remove", async () => {
    const { root } = await open(teamOptions());
    act(() => forgeView.setState({ screen: { kind: "host", host: "git.home.lan" } }));
    await settle(2);
    expect(root.querySelector('[role="switch"][aria-label="It is on my own network"]')?.getAttribute("aria-checked")).toBe("true");
    expect(root.textContent).toContain("Your own certificate");
    expect(root.querySelector('input[type="file"]')).not.toBeNull();
    expect(button(root, "Remove")).toBeDefined();
  });

  it("the Team place's Gitea line opens Add your own Gitea (W20)", async () => {
    const { root } = await open(teamOptions());
    act(() => openPage("team"));
    act(() => openAddGitea());
    await settle(2);
    expect(pages.getState().tab).toBe("team");
    expect(root.querySelector("h2")?.textContent).toBe("Add your own Gitea");
  });
});
