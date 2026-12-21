// The icon set (UI-VISUAL §7.1): every name a view uses exists, icons are decorative (`aria-hidden`), carry no style
// attribute, and a control that shows only an icon names itself.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { act } from "react";
import { describe, expect, it } from "vitest";
import { ICON_NAMES, Icon } from "../src/icons/Icon";
import { App } from "../src/views/App";
import { Transcript } from "../src/views/Transcript";
import { fold, mount } from "./render-helpers";

const src = join(process.cwd(), "src");
const files = (dir: string): string[] =>
  readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? files(join(dir, e.name)) : [join(dir, e.name)]));

describe("icons", () => {
  // The mock's icon files are not in the public tree (scripts/public-tree.sh): the test runs where they are.
  const mockIcons = join(process.cwd(), "../docs/design/ui-mock/icons"); // public-tree: optional
  it.skipIf(!existsSync(mockIcons))("has the 54 icons of the mock, each from its file", () => {
    const mock = readdirSync(mockIcons).filter((f) => f.endsWith(".svg"));
    expect([...ICON_NAMES].sort()).toEqual(mock.map((f) => f.slice(0, -4)).sort());
  });

  it("every literal icon name in the views exists (the others are typed `IconName`)", () => {
    const names = new Set<string>(ICON_NAMES);
    const missing: string[] = [];
    for (const f of files(src).filter((f) => f.endsWith(".tsx"))) {
      for (const m of readFileSync(f, "utf8").matchAll(/<Icon name="([\w-]+)"/g)) if (!names.has(m[1]!)) missing.push(`${f}: ${m[1]}`);
    }
    expect(missing).toEqual([]);
  });

  it("renders decorative SVG without a style attribute", async () => {
    const root = await mount(<Icon name="check" className="icon-sm" />);
    const svg = root.querySelector("svg")!;
    expect(svg.getAttribute("aria-hidden")).toBe("true");
    expect(svg.getAttribute("class")).toBe("icon icon-sm");
    expect(root.innerHTML).not.toContain("style=");
  });

  it("every icon-only button in the shell and the transcript has an accessible name", async () => {
    const shell = await mount(<App />);
    const s = fold([
      { type: "turn_started" },
      { type: "text_delta", text: "done\n\n```rust\nfn a() {}\n```\n" },
      { type: "tool_call_started", call: { id: "c1", name: "bash", arguments: '{"command":"ls"}' } },
      { type: "tool_call_finished", call_id: "c1", title: "ls", output: "a", is_error: false },
      { type: "turn_finished", reason: { type: "completed" } },
    ]);
    const transcript = await mount(<Transcript blocks={s.blocks} />);
    await act(async () => {});
    const unnamed = [...shell.querySelectorAll("button, a"), ...transcript.querySelectorAll("button, a")].filter(
      (b) => !(b.textContent ?? "").trim() && !b.getAttribute("aria-label"),
    );
    expect(unnamed.map((b) => b.outerHTML.slice(0, 120))).toEqual([]);
    expect(shell.querySelectorAll("svg:not([aria-hidden=true])")).toHaveLength(0);
  });
});
