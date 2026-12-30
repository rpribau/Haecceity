// T129 (RW8, docs/design/REWIND.md R7, §7): hostile text where the page shows going back beyond the plan's sheet (which
// RW6's `the_sheet_draws_paths_as_text` covers): the list of messages, and the line after with what was not put back. A
// message's first line and a path come from a model, a project or a server: drawn as text, through `visible`.
import { act } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { CHAT } from "../e2e/rewind-fixtures";
import type { Message } from "../src/gen";
import { chatSheet } from "../src/dialogs/ChatSheets";
import { SAY } from "../src/state/rewind";
import { rewinding } from "../src/views/rewind";
import { openPage, type Opened } from "./composer-helpers";

const hand = vi.hoisted(() => ({ real: true }));
vi.mock("../src/dialogs/gesture", async (load) => ({ ...(await load<typeof import("../src/dialogs/gesture")>()), trustedOk: (e: { isTrusted: boolean }) => hand.real || e.isTrusted }));

const EVIL = "<img src=x onerror=alert(1)>\u202egpj.exe\u001b[2J<script>x</script>";
const TAGS = "img, script";

let p: Opened;
afterEach(async () => {
  await p?.close();
  document.querySelectorAll(".ch-sheet").forEach((n) => n.remove());
});

const all = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)];

it("t129_the_list_and_the_line_after_draw_hostile_text_as_text", async () => {
  chatSheet.setState({ sheet: null });
  rewinding.setState({ edit: null, leaving: null, put: null, extra: null });
  const history: Message[] = [{ role: "user", content: EVIL }, CHAT[1]!, { role: "user", content: `make ${EVIL}` }, CHAT[3]!];
  p = await openPage({ pace: 1, snapshot: { history, title: EVIL }, rewind: { plan: () => ({ left: [{ path: `ui/${EVIL}/${EVIL}`, why: "changed" }] }) } });
  const type = async (line: string) => {
    await p.type(line);
    await p.key({ key: "Escape" });
    await p.key({ key: "Enter" });
    await p.wait(60);
  };
  await type("/rewind");
  const rows = all(".rw-pick-t");
  expect(rows).toHaveLength(2);
  expect(rows[1]!.textContent).toContain("<img src=x onerror=alert(1)>");
  const list = document.querySelector<HTMLElement>(".rw-dlg")!;
  expect(list.querySelector(TAGS)).toBeNull();
  expect(list.outerHTML).not.toMatch(/[\u202e\u001b]/);
  await p.key({ key: "Escape" });
  await p.wait(60);
  await type("/undo");
  const what = [...document.querySelectorAll<HTMLButtonElement>(".rw-line button")].find((b) => b.textContent === SAY.what);
  expect(what).toBeTruthy();
  await act(async () => what!.click());
  await p.wait(60);
  const line = document.querySelector<HTMLElement>(".rw-line")!;
  expect(line.querySelector(".rw-files")!.textContent).toContain("onerror=alert(1)>");
  expect(line.querySelector(TAGS)).toBeNull();
  expect(line.outerHTML).not.toMatch(/[\u202e\u001b]/);
  // The words that went back to the editor are the person's, as typed: a value, never markup.
  expect(p.editor().value).toBe(`make ${EVIL}`);
  expect(document.querySelector(`.composer ${TAGS}`)).toBeNull();
});
