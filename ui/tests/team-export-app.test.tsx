// TX1: the desktop app's window refuses every download (crates/hae-app/src/window.rs), so the board's button there would
// say "wrote" for a file that is nowhere: it is off, and says what works.
import { expect, it, vi } from "vitest";

vi.mock("../src/wire/app", async (real) => ({ ...(await real<typeof import("../src/wire/app")>()), inApp: true }));

import { teamFixture } from "../e2e/team-fixtures";
import { Board } from "../src/pages/team/Board";
import { parseBoard } from "../src/pages/team/data";
import { app } from "../src/state/app";
import { mount } from "./render-helpers";

it("in the desktop app the board's export is off and names the command", async () => {
  app.setState({ attach: {} as never });
  const root = await mount(<Board board={parseBoard(teamFixture().board)} error={null} role="member" reload={() => {}} />);
  const button = [...root.querySelectorAll("button")].find((b) => b.textContent === "Export the board…")!;
  expect(button.disabled).toBe(true);
  expect(root.textContent).toContain("This window saves no files. Run hae team export in a terminal.");
});
