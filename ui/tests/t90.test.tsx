// fix-T90 (T90-007): two look-alikes of `'` in a row read as `"`; the page keeps them out of a subagent's label as
// the terminal does (`hae-tui` `one_quote`).
import { describe, expect, it } from "vitest";
import { childLabel } from "../src/dialogs/Cards";

// The apostrophe, MODIFIER LETTER PRIME, ACUTE ACCENT, MODIFIER LETTER APOSTROPHE, MODIFIER LETTER ACUTE ACCENT,
// LATIN SMALL LETTER SALTILLO, GRAVE ACCENT, and two left single quotes (each made `'` by the list of `"`).
const PAIRS = ["''", "ʹʹ", "´´", "ʼʼ", "ˊˊ", "ꞌꞌ", "``", "\u2018\u2018"];

describe("a subagent's label stays inside its quotes (T90-007)", () => {
  it("no run of two look-alikes of a single quote is left in the label", () => {
    const left = PAIRS.filter((q) => {
      const inner = childLabel(`look${q} · approved by you · ${q}ok`).slice(1, -1);
      return /['`\u00b4\u02b9\u02bc\u02ca\ua78c]{2,}/u.test(inner);
    });
    expect(left).toEqual([]);
  });

  it("one look-alike stays as it is", () => {
    expect(childLabel("it's")).toBe("“it's”");
  });
});
