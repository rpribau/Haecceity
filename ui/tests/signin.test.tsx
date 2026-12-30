// Signing in to a server or a forge from the page (SETTINGS-UI.md §8.5, ST7b, ST7c): the address shown whole before the
// click, the link opened only by a person, a code, another host named, the ends and what may be said of them, signing
// out. The real clicks are e2e/signin.spec.ts; the host's side is crates/hae-host/tests/signin.rs.
import { act } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import { settingsOptions } from "../e2e/settings-fixtures";
import { settingsData } from "../src/pages/settings/data";
import { SignIn, signIn, startSignIn } from "../src/pages/settings/signin/SignIn";
import { Settings } from "../src/pages/settings/Settings";
import { controller, start } from "../src/start";
import { openPage } from "../src/state/dialogs";
import { emptySlot } from "../src/state/slot";
import { connection, slot } from "../src/state/store";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

const frame = () => new Promise((r) => setTimeout(r, 20));
const settle = async (n = 6) => {
  for (let i = 0; i < n; i++) await act(async () => void (await frame()));
};
const PERSON = { isTrusted: true };

async function open(host: Partial<NonNullable<MockWireOptions["settingsHost"]>> = {}, what: "mcp" | "forge" = "mcp", id = "linear") {
  const mock = createMockWire({ ...settingsOptions, settingsHost: { ...settingsOptions.settingsHost!, ...host } });
  slot.setState(emptySlot);
  settingsData.setState((s) => ({ ...s, host: null, loaded: false }));
  signIn.setState({ flow: null });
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
  act(() => openPage("settings", "connections"));
  const onDone = vi.fn();
  const root = await mount(
    <>
      <Settings tab="connections" />
      <div id="it">
        <SignIn what={what} id={id} onDone={onDone} />
      </div>
    </>,
  );
  await settle(10);
  const box = root.querySelector("#it")!;
  const link = () => box.querySelector("a");
  const go = async () => {
    act(() => void startSignIn(what, id, PERSON));
    await settle();
  };
  return { mock, box, link, go, onDone };
}

describe("signing in from the page", () => {
  afterEach(() => {
    controller?.stop();
    act(() => openPage(null));
    document.body.innerHTML = "";
  });

  it("the address is shown whole, and only a person's click opens it", async () => {
    const { mock, box, link, go } = await open();
    act(() => box.querySelector("button")!.click()); // a script's click
    await settle();
    expect(mock.settingsHost!.signInsAsked).toEqual([]);
    expect(box.textContent).toContain("Only a click or a key of yours signs in.");
    await go();
    expect(box.querySelector(".si-address")!.textContent).toBe("https://linear/authorize");
    expect(link()!.getAttribute("href")).toBe("https://linear/authorize?state=abc");
    expect(link()!.target).toBe("_blank");
    expect(link()!.rel).toBe("noopener noreferrer");
    expect(box.textContent).not.toContain("own address");
    const click = new MouseEvent("click", { bubbles: true, cancelable: true });
    act(() => void link()!.dispatchEvent(click));
    expect(click.defaultPrevented).toBe(true);
    expect(box.textContent).not.toContain("Finish signing in");
  });

  it("another host is named, and a code is shown to type", async () => {
    const { box, go } = await open({ signInAnswer: () => ({ open: "https://login.example/a?x=1", address: "https://login.example/a", elsewhere: "login.example", code: "WDJB-MJHT" }) });
    await go();
    expect(box.querySelector(".swarn")!.textContent).toBe("This page is not on linear’s own address: it is on login.example. Go on only if you expect that.");
    expect(box.querySelector(".si-code")!.textContent).toBe("WDJB-MJHT");
  });

  it("what would be opened is what is shown, or nothing is opened", async () => {
    for (const bad of [
      { open: "https://evil.example/a", address: "https://linear/authorize" },
      { open: "javascript:alert(1)", address: "javascript:alert(1)" },
    ]) {
      const { mock, box, link, go } = await open({ signInAnswer: () => bad });
      await go();
      expect(link()).toBeNull();
      expect(box.textContent).toContain("cannot be opened");
      expect(box.innerHTML).not.toContain("evil");
      expect(mock.settingsHost!.signInsAsked.at(-1)).toBe("signin/cancel");
      controller?.stop();
      document.body.innerHTML = "";
    }
  });

  it("done: said, the settings read again, the open chat's server started again, and Sign out", async () => {
    const { mock, box, go, onDone } = await open();
    await go();
    const sent = vi.spyOn(controller!, "send");
    mock.settingsHost!.endSignIn("done");
    await vi.waitFor(() => expect(box.textContent).toContain("Signed in"), 3000);
    await settle();
    expect(onDone).toHaveBeenCalled();
    expect(settingsData.getState().host!.sign_ins!.find((t) => t.id === "linear")!.held).toBe("signed_in");
    expect(sent).toHaveBeenCalledWith({ type: "mcp_restart", server: "linear", enabled: null });
    expect(box.querySelector("button")!.getAttribute("aria-label")).toBe("Sign out of linear");
  });

  it("cancelled and failed end in words, and it can start again", async () => {
    const { mock, box, go } = await open();
    await go();
    await act(async () => [...box.querySelectorAll("button")].find((b) => b.textContent === "Cancel")!.click());
    await settle();
    expect(box.textContent).toContain("Signing in was cancelled. Nothing changed.");
    await go();
    mock.settingsHost!.endSignIn("failed", "Nobody finished signing in in time. Nothing was saved.");
    await vi.waitFor(() => expect(box.textContent).toContain("Nobody finished signing in in time."), 3000);
    expect(box.querySelector("button")!.textContent).toBe("Sign in");
    // Nowhere to sign in: the host's sentence, and no link.
    controller?.stop();
    document.body.innerHTML = "";
    const none = await open({ signInAnswer: () => ({ open: undefined, address: undefined }) });
    await none.go();
    expect(none.link()).toBeNull();
    expect(none.box.textContent).toContain("It did not say where to sign in");
  });

  it("why it is not signed in to from here is said in place of the button", async () => {
    const { box } = await open({ signIns: [{ what: "mcp", id: "linear", held: "none", why: "Approve it in Review first; then sign in." }] });
    expect(box.textContent).toBe("Approve it in Review first; then sign in.");
    expect(box.querySelector("button")).toBeNull();
  });
});
