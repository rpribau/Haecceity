// The model list every chooser reads (UIB1): names before ids, the provider as the group, aliases find their row,
// favourites first and saved through `/config set ui.favorite_models`, and the composer's picker built on them.
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { createMockWire, MOCK_DEFAULTS, MOCK_MODELS, type MockWireOptions } from "../e2e/mock-wire";
import { configData, permissionsData } from "../e2e/settings-fixtures";
import type { ModelChoice, SessionSummary } from "../src/gen";
import { controller, start } from "../src/start";
import { app } from "../src/state/app";
import { findModel, modelSections, nameOf, providerName, recentModels, toggleFavorite } from "../src/state/models";
import { emptySlot } from "../src/state/slot";
import { connection, slot } from "../src/state/store";
import { App } from "../src/views/App";
import { modelResults } from "../src/views/Palette";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

const frame = () => new Promise((r) => setTimeout(r, 20));
const settle = async (n = 6) => {
  for (let i = 0; i < n; i++) await act(frame);
};
const [, small, sonnet] = MOCK_MODELS as [ModelChoice, ModelChoice, ModelChoice];
const titles = (s: { title: string; models: ModelChoice[] }[]) => s.map((x) => `${x.title}: ${x.models.map((m) => m.name).join(", ")}`);
const session = (model: string, updated_ms: number): SessionSummary => ({ id: `s${updated_ms}`, updated_ms, created_ms: 0, model });

describe("the model list", () => {
  it("finds a row by its id or an alias, and names it as people read it", () => {
    expect(findModel(MOCK_MODELS, "claude-subscription/sonnet")).toBe(sonnet);
    expect(findModel(MOCK_MODELS, sonnet.id)).toBe(sonnet);
    expect(nameOf(MOCK_MODELS, "claude-subscription/sonnet")).toBe("Sonnet 5.5");
    expect(nameOf(MOCK_MODELS, "someone/unknown")).toBe("someone/unknown");
    expect(providerName("claude-subscription")).toBe("Claude subscription");
    expect(providerName("nvidia")).toBe("NVIDIA");
  });

  it("lists favourites first in starred order, then recent chats' models, then each provider, none twice", () => {
    const recent = recentModels(MOCK_MODELS, [session("nvidia/small", 1), session("claude-subscription/sonnet", 2), session("gone/model", 3)]);
    expect(recent).toEqual([sonnet, small]);
    expect(titles(modelSections(MOCK_MODELS, [], []))).toEqual(["NVIDIA: nemotron-3-ultra, small", "Claude subscription: Sonnet 5.5"]);
    expect(titles(modelSections(MOCK_MODELS, ["claude-subscription/sonnet", "nvidia/nope"], recent))).toEqual([
      "Favourites: Sonnet 5.5",
      "Recent: small",
      "NVIDIA: nemotron-3-ultra",
    ]);
    // A search lists the matches in their provider groups, by name, id, alias or provider.
    expect(titles(modelSections(MOCK_MODELS, [sonnet.id], recent, "sonnet"))).toEqual(["Claude subscription: Sonnet 5.5"]);
    expect(titles(modelSections(MOCK_MODELS, [], [], "claude subscription"))).toEqual(["Claude subscription: Sonnet 5.5"]);
    expect(titles(modelSections(MOCK_MODELS, [], [], "ULTRA"))).toEqual(["NVIDIA: nemotron-3-ultra"]);
    expect(modelSections(MOCK_MODELS, [], [], "nothing like it")).toEqual([]);
  });
});

/** The app against the mock wire, its chat on `model` (the owner's config names `claude-subscription/sonnet`). */
async function connect(model: string, extra: MockWireOptions = {}) {
  const config = structuredClone(configData);
  const mock = createMockWire({ settings: { config, permissions: permissionsData }, snapshot: { settings: { agent: "build", model, thinking: true, reasoning_budget: null } }, ...extra });
  slot.setState(emptySlot);
  app.setState({ favorites: [], sessions: [] });
  const root = await mount(<App />);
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
  await settle();
  return { root };
}

const modelButton = (root: HTMLElement) => root.querySelector<HTMLButtonElement>('button[aria-label^="Model and thinking"]')!;

async function openPicker(root: HTMLElement) {
  for (let i = 0; i < 50 && modelButton(root).disabled; i++) await act(frame);
  await act(async () => {
    modelButton(root).focus();
    modelButton(root).click();
    await frame();
  });
  return root.querySelector<HTMLElement>('[role="dialog"][aria-label="Model and thinking"]')!;
}

describe("the composer's model picker", () => {
  afterEach(() => {
    controller?.stop();
    app.setState({ panel: null });
    document.body.innerHTML = "";
  });

  it("T93-001: opening the picker asks for the list again, so rows that arrived after the connection show", async () => {
    const models = [...MOCK_MODELS];
    const { root } = await connect("claude-subscription/sonnet", { models });
    models.push({ ...sonnet, id: "claude-subscription/claude-opus-9-9", name: "Opus 9.9", aliases: [] });
    const picker = await openPicker(root);
    await settle();
    expect(picker.textContent).toContain("Opus 9.9");
  });

  it("T46-001: a chat on an alias shows its model's name and marks its row; thinking applies at once", async () => {
    const { root } = await connect("claude-subscription/sonnet");
    expect(modelButton(root).querySelector(".v")?.textContent).toBe("Sonnet 5.5");
    expect(modelButton(root).getAttribute("aria-label")).toBe("Model and thinking: Sonnet 5.5 · high");
    const picker = await openPicker(root);
    // the search has the focus, as in Hermes's picker
    expect(document.activeElement).toBe(picker.querySelector('input[aria-label="Search models"]'));
    const current = picker.querySelector<HTMLButtonElement>('.pick-model[aria-current="true"]');
    expect(current?.querySelector(".picker-name")?.textContent).toBe("Sonnet 5.5");
    expect(current?.getAttribute("aria-pressed")).toBe("true");
    expect(picker.textContent).not.toContain("claude-subscription/");
    expect(picker.textContent).not.toContain("not in this list");
    expect([...picker.querySelectorAll("h3")].map((h) => h.textContent)).toEqual(["NVIDIA", "Claude subscription"]);
    // One thinking control, for the model in use: a level is sent when pressed, the picker stays open.
    const off = [...picker.querySelectorAll<HTMLButtonElement>(".picker-thinking button")].find((b) => b.textContent === "off")!;
    await act(async () => {
      off.click();
      await frame();
    });
    await settle(3);
    expect(slot.getState().settings).toMatchObject({ model: "claude-subscription/sonnet", thinking: false });
    expect(modelButton(root).getAttribute("aria-label")).toBe("Model and thinking: Sonnet 5.5 · off");
    expect(root.querySelector('[role="dialog"][aria-label="Model and thinking"]')).not.toBeNull();
  });

  it("picking a model keeps the level it offers, and ↓ from the search reaches the rows", async () => {
    const { root } = await connect("nvidia/nemotron-3-ultra");
    const picker = await openPicker(root);
    const search = picker.querySelector<HTMLInputElement>('input[aria-label="Search models"]')!;
    await act(async () => {
      search.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
      await frame();
    });
    expect(document.activeElement?.querySelector(".picker-name")?.textContent).toBe("nemotron-3-ultra");
    const sonnetRow = [...picker.querySelectorAll<HTMLButtonElement>(".pick-model")].find((b) => b.textContent?.includes("Sonnet 5.5"))!;
    await act(async () => {
      sonnetRow.click();
      await frame();
    });
    await settle(3);
    expect(slot.getState().settings).toMatchObject({ model: sonnet.id, thinking: true });
    expect(root.querySelector('[role="dialog"][aria-label="Model and thinking"]')).toBeNull();
  });

  it("the star saves ui.favorite_models on a person's gesture only, and favourites come first", async () => {
    const { root } = await connect("nvidia/nemotron-3-ultra");
    const picker = await openPicker(root);
    const star = picker.querySelector<HTMLButtonElement>('button[aria-label="Favourite: Sonnet 5.5"]')!;
    expect(star.getAttribute("aria-pressed")).toBe("false");
    await act(async () => {
      star.click(); // a script's click: not trusted, nothing saved
      await frame();
    });
    await settle(3);
    expect(app.getState().favorites).toEqual([]);
    await act(async () => {
      await toggleFavorite(sonnet, { isTrusted: true });
    });
    await settle(3);
    expect(app.getState().favorites).toEqual([sonnet.id]);
    // saved in the config file: the next models/list (a reload of the page) serves it
    expect((await controller!.request<{ favorites?: string[] }>("models/list", {})).favorites).toEqual([sonnet.id]);
    expect(picker.querySelector('button[aria-label="Favourite: Sonnet 5.5"]')?.getAttribute("aria-pressed")).toBe("true");
    expect([...picker.querySelectorAll("h3")].map((h) => h.textContent)).toEqual(["Favourites", "NVIDIA"]);
    // the palette reads the same list: favourites first, by name, with the provider beside
    expect(modelResults("son", slot.getState().settings).map((r) => [r.group, r.label, r.where])).toEqual([["Models", "Use Sonnet 5.5", "Claude subscription"]]);
    await act(async () => {
      await toggleFavorite(sonnet, { isTrusted: true });
    });
    expect(app.getState().favorites).toEqual([]);
  });

  it("T46-005: the focus leaving the picker closes it", async () => {
    const { root } = await connect("nvidia/nemotron-3-ultra");
    await openPicker(root);
    const outside = root.querySelector<HTMLButtonElement>('nav button')!;
    await act(async () => {
      outside.focus();
      await frame();
    });
    expect(root.querySelector('[role="dialog"][aria-label="Model and thinking"]')).toBeNull();
  });
});
