// The places of design 2 (UI-DESIGN-2 §5, B0): the 0.2 names that bare commands still use open where they now live.
import { describe, expect, it } from "vitest";
import { openNode, openPage, pages, type LegacyPage } from "../src/state/dialogs";

describe("places", () => {
  it("bare /trust, /mcp, /skills, /memory, /knowledge open their new place", () => {
    const want: Record<LegacyPage, [string, string | null]> = {
      trust: ["review", null],
      mcp: ["settings", "connections"],
      skills: ["settings", "skills"],
      memory: ["settings", "memory"],
      knowledge: ["knowledge", null],
    };
    for (const [old, [page, tab]] of Object.entries(want)) {
      openPage(old as LegacyPage);
      const s = pages.getState();
      expect([s.page, s.tab], old).toEqual([page, tab]);
    }
  });

  it("null is the chat; Settings without a section is Overview", () => {
    openPage(null);
    expect(pages.getState()).toMatchObject({ page: "chat", tab: null });
    openPage("settings");
    expect(pages.getState().tab).toBe("overview");
    openPage("settings", "appearance");
    expect(pages.getState().tab).toBe("appearance");
  });

  it("openNode opens the explorer on that node; opening another place forgets it", () => {
    openNode("file:ui/src/theme.css");
    expect(pages.getState()).toMatchObject({ page: "knowledge", node: "file:ui/src/theme.css" });
    openPage("review");
    expect(pages.getState().node).toBeNull();
  });
});
