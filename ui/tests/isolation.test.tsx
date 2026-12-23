// SB1 (SANDBOX-CHILDREN.md [SA15]): a session whose isolation is not fully on says so in every header for its whole
// length; a full one shows nothing.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { app } from "../src/state/app";
import { PlaceHeader } from "../src/views/Header";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let container: HTMLDivElement;
// The store tells its readers once per animation frame.
const frame = () => new Promise((r) => setTimeout(r, 20));
const set = (isolationWarning: string | null) =>
  act(async () => {
    app.setState({ isolationWarning });
    await frame();
  });

beforeEach(() => {
  container = document.createElement("div");
  document.body.append(container);
});

afterEach(() => {
  container.remove();
  app.setState({ isolationWarning: null });
});

describe("the isolation chip", () => {
  it("is absent when the isolation is on and says off, with the server's line, when it is not", async () => {
    const root = createRoot(container);
    await act(async () => root.render(<PlaceHeader title="Settings" />));
    expect(container.querySelector(".isolation-chip")).toBeNull();
    const line = "isolation: off: turned off for this process (HAE_ISOLATION=off). Commands the agent runs can read your stored keys and change Haecceity's settings; hae doctor says more.";
    await set(line);
    const chip = container.querySelector(".isolation-chip");
    expect(chip?.textContent).toBe("isolation off");
    expect(chip?.getAttribute("title")).toBe(line);
    await set("isolation: partly on: user namespaces are not allowed here.");
    expect(container.querySelector(".isolation-chip")?.textContent).toBe("isolation partly on");
    await act(async () => root.unmount());
  });
});
