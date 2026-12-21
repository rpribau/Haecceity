// Diff line numbers from the hunk headers (UI7d, the piece UI7v could not draw): new-file numbers for added and
// context lines, old-file numbers for removed ones; the ---/+++ lines are file lines only before the first hunk.
import { describe, expect, it } from "vitest";
import { parseDiff } from "../src/render/Diff";

describe("parseDiff", () => {
  it("numbers lines from the hunk header", () => {
    const lines = parseDiff("--- a/x\n+++ b/x\n@@ -38,3 +38,4 @@ fn\n a\n-b\n+b;\n+c\n d\n");
    expect(lines.map((l) => [l.kind, l.ln])).toEqual([
      ["file", undefined],
      ["file", undefined],
      ["hunk", undefined],
      ["ctx", 38],
      ["del", 39],
      ["add", 39],
      ["add", 40],
      ["ctx", 41],
    ]);
  });

  it("a removed line starting with -- inside a hunk is a removal, not a file line", () => {
    const lines = parseDiff("@@ -1 +1 @@\n--- old comment\n+++ new comment\n");
    expect(lines.map((l) => l.kind)).toEqual(["hunk", "del", "add"]);
  });
});
