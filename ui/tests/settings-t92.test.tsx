// T92 (test-STR4, docs/bugs/T92-round.md): the page's part of a typed secret (ST7a) and of a sign-in (ST7b, ST7c),
// against the mock wire. A finding is an `it.fails` with its number in the title: it runs, it must fail, and it turns
// red when it is fixed. The host's part is crates/hae-host/tests/settings_t92.rs.
import { act } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import { settingsOptions } from "../e2e/settings-fixtures";
import { settingsData } from "../src/pages/settings/data";
import { SignIn, signIn, startSignIn } from "../src/pages/settings/signin/SignIn";
import { Settings } from "../src/pages/settings/Settings";
import { openServers } from "../src/pages/settings/tools/servers";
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

async function open(host: Partial<NonNullable<MockWireOptions["settingsHost"]>> = {}, id = "linear") {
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
  const root = await mount(
    <>
      <Settings tab="connections" />
      <div id="it">
        <SignIn what="mcp" id={id} />
      </div>
    </>,
  );
  await settle(10);
  const go = async () => {
    act(() => void startSignIn("mcp", id, PERSON));
    await settle();
  };
  return { mock, root, box: root.querySelector("#it")!, go };
}

describe("T92: secrets and sign-ins in the page", () => {
  afterEach(() => {
    controller?.stop();
    act(() => openPage(null));
    document.body.innerHTML = "";
  });

  it("T92-006: a server's secret is typed as a provider's key is: outside a form, the password managers told to stay away", async () => {
    const { root } = await open();
    act(() => openServers("server", "linear"));
    await settle(2);
    act(() => [...root.querySelectorAll<HTMLButtonElement>('[data-row="srv-needs"] button')].find((b) => b.textContent === "Add its value")!.click());
    await settle(1);
    const field = root.querySelector<HTMLInputElement>('[data-row="srv-needs"] input[type="password"]')!;
    expect({ form: !!field.form, marks: ["data-1p-ignore", "data-lpignore", "data-bwignore"].filter((m) => !field.hasAttribute(m)) }).toEqual({ form: false, marks: [] });
  });

  it("T92-007: when the end of a sign-in is not known, the page does not say that nothing was saved", async () => {
    const { mock, box, go } = await open();
    await go();
    // The person finished; the host kept the sign-in; its answer about it does not come.
    mock.settingsHost!.endSignIn("done");
    const c = controller!.client!;
    const request = c.request.bind(c) as (method: string, ...rest: unknown[]) => Promise<unknown>;
    vi.spyOn(c as unknown as { request: typeof request }, "request").mockImplementation((method, ...rest) => (method === "signin/status" ? Promise.reject(new Error("no answer")) : request(method, ...rest)));
    await vi.waitFor(() => expect(box.querySelector(".swarn")).not.toBeNull(), 3000);
    expect(box.textContent).not.toContain("Nothing was saved");
  });

  it("nothing a server or a forge names is drawn as a control, as markup or with a hidden character", async () => {
    const NAME = "docs\u202e.\u200b Signed in. <button>Sign in</button>\nGo on";
    const { box, go } = await open(
      {
        signIns: [{ what: "mcp", id: NAME, held: "none" }],
        signInAnswer: () => ({ open: "https://xn--ggle-0nda.example/a?x=1", address: "https://xn--ggle-0nda.example/a", elsewhere: "a\u202eb<b>x</b>\n", code: "<i>go to evil.example</i>\u200b" }),
      },
      NAME,
    );
    expect(box.querySelectorAll("button")).toHaveLength(1);
    await go();
    // The page's own controls only: the link and Cancel.
    expect([...box.querySelectorAll("button, a, input, b b, i")].map((b) => b.textContent)).toEqual(["Open it in a new tab", "Cancel"]);
    expect(box.textContent).not.toMatch(/[\u202e\u200b\n]/);
    for (const el of box.querySelectorAll("[aria-label]")) expect(el.getAttribute("aria-label")).not.toMatch(/[\u202e\u200b\n]/);
  });

  it("a look-alike of the shown address is not opened", async () => {
    for (const bad of [
      { open: "https://good.example.evil.example/a", address: "https://good.example/a" },
      { open: "https://good.example/a", address: "HTTPS://good.example/a" },
      { open: " https://good.example/a?x", address: "https://good.example/a" },
      { open: "https://good.example/a", address: "" },
    ]) {
      const { box, go } = await open({ signInAnswer: () => bad });
      await go();
      expect(box.querySelector("a"), JSON.stringify(bad)).toBeNull();
      controller?.stop();
      document.body.innerHTML = "";
    }
  });
});
