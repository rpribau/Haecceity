import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { revealHidden, visible, visibleLines } from "../src/text/visible";

const vectors: { input: string; output: string }[] = JSON.parse(
  readFileSync(join(process.cwd(), "../crates/hae-protocol/tests/visible_vectors.json"), "utf8"),
);

describe("visible", () => {
  it("matches every shared vector of the Rust rule", () => {
    expect(vectors.length).toBeGreaterThan(20);
    for (const { input, output } of vectors) expect(visible(input), JSON.stringify(input)).toBe(output);
  });

  it("keeps lines and indentation for blocks, escapes the rest", () => {
    expect(visibleLines("a\n\tb ‮ c\r\n  d")).toBe("a\n\tb \\u{202e} c\n  d");
  });

  it("reveals hidden characters in markdown without touching its layout", () => {
    expect(revealHidden("# t\n\n    code​\n| a |‮")).toBe("# t\n\n    code\\u{200b}\n| a |\\u{202e}");
  });
});
