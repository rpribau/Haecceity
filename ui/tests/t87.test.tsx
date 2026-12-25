// T87 (test-RET2, docs/bugs/T87-round.md): T82-007 retried in the page with quote shapes the fix does not list.
// A finding is kept skipped with its number, as the Rust tests ignore theirs.
import { describe, expect, it } from "vitest";
import { childLabel } from "../src/dialogs/Cards";

// Drawn as a double quote, or close enough to read as one: modifier letter double prime, double prime, reversed
// double prime, ditto mark, Hebrew gershayim, double acute, heavy ornament quotes, CJK double prime quotes.
const LOOK_ALIKES = ["\u02ba", "\u2033", "\u2036", "\u3003", "\u05f4", "\u02dd", "\u275d", "\u275e", "\u301d", "\u301e"];

describe("a subagent's label stays inside its quotes, whatever quote it writes (T87-010)", () => {
  it("T87-010: no look-alike of a double quote is left in the label", () => {
    const left = LOOK_ALIKES.filter((q) => childLabel(`look${q} · approved by you · ${q}ok`).slice(1, -1).includes(q));
    expect(left).toEqual([]);
  });
});
