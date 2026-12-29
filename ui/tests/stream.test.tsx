// A streamed answer (DESKTOP-APP.md §5.2): drawn piece by piece it is the drawing of the whole text, and only the open
// block is read again. The reference is react-markdown, which drew every answer before.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { afterEach, describe, expect, it, vi } from "vitest";
import { type Parsed, type Read, readOn } from "../src/render/stream";

const calls = vi.hoisted(() => ({ built: 0, code: [] as string[] }));
vi.mock("rehype-highlight", async (original) => {
  const real = (await original<typeof import("rehype-highlight")>()).default;
  return {
    default: (options: Parameters<typeof real>[0]) => {
      calls.built++;
      const run = real(options);
      return (tree: Parameters<typeof run>[0], file: Parameters<typeof run>[1]) => {
        calls.code.push(JSON.stringify(tree));
        return run(tree, file);
      };
    },
  };
});
const { Markdown } = await import("../src/render/Markdown");

/** The awkward texts of the design, and the ones that turn an earlier block into something else. */
const texts: Record<string, string> = {
  "open and nested code": "Look:\n\n```rust\nfn main() {}\n\n# not a heading\n```\nafter it\n~~~\nopen\n\n```\nstill\n\n    four",
  "indented code": "a\n\n    code\n\n    more\n\n  text\n\n\tlast\nend\n\n    code\n\n10) y\n\nz",
  "a table": "before\n| a | b |\n|:--|--:|\n| 1 | `x|y` |\nlazy row\n\n| c |\n|---|\n\nafter\n| no |\n|-x|\nend",
  "nested and loose lists": "- a\n  - b\n\n    c\n- d\n\n- e\n\ntext\n\n1. one\n\n2. two\n\n3x\n\n* s\n+ p\n- [ ] t\n- [x] u\n\n  end\n\n10\n\nx",
  "headings underlined on the next line": "a\n===\nb\nc\n---\nd\n\n---\n#\n#x\n\n# y #\nz\n-",
  "a link defined later": "See [this] and [that][t].\n\nMore.\n\n- x\n\n[this]: https://example.com/a\n\nEnd [this].\n\n> [t]: https://example.com/t 'title'\n\nlast",
  "a definition that is none": "[a] b\n\nc\n\n[a]: x y z\n\nd\n\ne",
  "footnotes": "One[^1] two[^n].\n\nText.\n\n[^1]: note\n\n    more of it\n\nAfter.\n\n[^n]: other",
  "quotes": "> a\nlazy\n\n> b\n>\n> - c\nd\n\n>\n\n> ```\n> x\n\ny",
  "blocks right under another one": "\tcode\n1.\n#[\n\na\n>10) y\n```rust\n \n```\n\nb\n* 10) y\n\n2\n* \n|---|\n> q",
  "raw html": "a <b>x</b>\n\n<div>\n\ntext\n\n</div>\n\n<!-- open\n\nstill --> \nb\n\n<script>\n\n1\n</script>\nc\n<br>\nd",
  "hidden characters": "a\u202eb\r\nc\u200b\n\n😀 d\u2028e\n\n```\nx\u0000\r\n```\n\n\ufeffz",
  "emphasis, links and images": "**a\n\nb** [x](https://e.example/a_(b)) ~~c~~\n\n![i](https://e.example/i.png)  \nwww.e.example\\\n[bad](javascript:x) `a\n\nb`",
};

const whole = (text: string) => renderToStaticMarkup(<Markdown text={text} />);

/** `text` given to one component `step` characters at a time; `each` is called after every piece. */
async function stream(text: string, step: number, each: (soFar: string, box: HTMLElement) => void) {
  const box = document.createElement("div");
  const root = createRoot(box);
  for (let end = step; end < text.length + step; end += step) {
    await act(async () => root.render(<Markdown text={text.slice(0, end)} streaming />));
    each(text.slice(0, end), box);
  }
  await act(async () => root.unmount());
}

/** The page of the whole text drawn at once, by a component that has read nothing before. */
async function drawn(text: string): Promise<string> {
  let html = "";
  await stream(text, text.length, (_, box) => (html = page(box)));
  return html;
}

const page = (box: HTMLElement) => [...box.childNodes].map((n) => new XMLSerializer().serializeToString(n)).join("");

/** One component on fake time: `draw` gives it text as the page does. */
function onFakeTime() {
  vi.useFakeTimers();
  const box = document.createElement("div");
  const root = createRoot(box);
  const draw = (text: string, streaming = true) => act(async () => root.render(<Markdown text={text} streaming={streaming} />));
  return { box, draw, pass: (ms: number) => act(async () => vi.advanceTimersByTime(ms)), end: () => act(async () => root.unmount()) };
}

afterEach(() => {
  calls.code.length = 0;
  vi.useRealTimers();
});

describe("a streamed answer", () => {
  it.each(Object.entries(texts))("the_cut_drawing_equals_the_whole_drawing: %s", async (_, text) => {
    const seen: [string, string][] = [];
    await stream(text, 1, (soFar, box) =>
      seen.push([soFar, page(box)]),
    );
    expect(seen).toHaveLength(text.length);
    for (const [soFar, html] of seen) expect(html, JSON.stringify(soFar)).toBe(await drawn(soFar));
  });

  it("a_closed_block_is_not_read_again", async () => {
    const text = "FIRST one.\n\n```rust\nfn SECOND() {}\n```\n\n- THIRD\n\nThe LAST one goes on and on.";
    const kept: Element[] = [];
    await stream(text, 1, (soFar, box) => {
      if (soFar.endsWith("- THIRD\n\nT")) {
        kept.push(...box.querySelectorAll(".markdown > *"));
        calls.code.length = 0;
      }
      if (soFar === text) expect([...box.querySelectorAll(".markdown > *")].slice(0, 3)).toEqual(kept.slice(0, 3));
    });
    expect(kept).toHaveLength(4);
    expect(calls.code.length).toBeGreaterThan(10);
    expect(calls.code.filter((tree) => /FIRST|SECOND|THIRD/.test(tree))).toEqual([]);
  });

  it("the_pipeline_is_built_once", async () => {
    await stream("a\n\n```rust\nfn a() {}\n```\n\nb", 1, () => {});
    whole("another");
    expect(calls.built).toBe(1);
    expect(calls.code.length).toBeGreaterThan(20);
  });

  const code = "```rust\n" + "let a = 1;\n".repeat(300);
  it.each([
    ["a code block", code],
    ["a list", "- one `x`\n  - two\n".repeat(150)],
    ["a text with a footnote", "One[^1].\n\n[^1]: note\n\n" + "More *text*.\n\n".repeat(200)],
  ])("a_long_open_block_is_read_at_most_every_100_ms: %s", async (_, long) => {
    const { box, draw, pass, end } = onFakeTime();
    await draw(long);
    const first = page(box);
    calls.code.length = 0;
    let text = long;
    for (let i = 0; i < 60; i++) {
      await pass(16);
      await draw((text += "word "));
    }
    // 960 ms: never more than ten reads, and the text did not wait for the end.
    expect(calls.code.length).toBeGreaterThanOrEqual(8);
    expect(calls.code.length).toBeLessThanOrEqual(10);
    expect(page(box)).not.toBe(first);
    // No more text comes: what was held back is drawn without it.
    await pass(100);
    vi.useRealTimers();
    expect(page(box)).toBe(await drawn(text));
    await end();
  });

  it("a_short_open_block_is_read_at_every_piece", async () => {
    const { draw, end } = onFakeTime();
    await draw(code + "```\n\n");
    await draw(code + "```\n\nand");
    // The long block is closed: from its next read on, the text after it does not wait.
    vi.advanceTimersByTime(100);
    await draw(code + "```\n\nand t");
    calls.code.length = 0;
    for (const more of ["th", "the", "then"]) await draw(code + "```\n\nand " + more);
    expect(calls.code).toHaveLength(3);
    await end();
  });

  it("the_end_of_the_turn_draws_it_whole_once", async () => {
    const { box, draw, pass, end } = onFakeTime();
    const text = "FIRST\n\n" + code;
    await draw(text);
    const kept = [...box.querySelectorAll(".markdown > *")];
    await draw(text + "last();");
    expect(box.textContent).not.toContain("last();");
    calls.code.length = 0;
    // At once, with no timer and no frame: a hidden window has none.
    await draw(text + "last();", false);
    expect(box.textContent).toContain("last();");
    await pass(1000);
    expect(calls.code).toHaveLength(1);
    expect(calls.code[0]).toContain("FIRST");
    // The page keeps its nodes: a selection stays.
    expect(kept.map((node) => box.contains(node))).toEqual([true, true]);
    vi.useRealTimers();
    expect(page(box)).toBe(await drawn(text + "last();"));
    await end();
  });

  it("reads another text from its start", () => {
    const sources: string[] = [];
    const read = (source: string) => {
      sources.push(source);
      const line = (n: number) => ({ start: { line: n }, end: { line: n } });
      const tree: Parsed = { type: "root", children: [{ type: "heading", position: line(1) }, { type: "paragraph", position: line(3) }] };
      return { tree, parts: ["h", "\n", "p"] };
    };
    let last: Read | null = null;
    for (const text of ["# a\n\nb", "# a\n\nbc", "# x\n\nbc"]) last = readOn(last, text, read);
    expect(sources).toEqual(["# a\n\nb", "bc", "# x\n\nbc"]);
  });

  it("draws what react-markdown drew", () => {
    // Our own elements (links, pictures, code, tables) are left to render.test.tsx and security.test.tsx.
    const plain = "# T\n\na **b** _c_ ~~d~~ <i>e</i>\n\n<div>\n\n- x\n  1. y\n\n- [x] z\n\n> q\n\n---\n\nend\\\nof it";
    const before = renderToStaticMarkup(<ReactMarkdown remarkPlugins={[remarkGfm]} skipHtml>{plain}</ReactMarkdown>);
    expect(whole(plain)).toBe(`<div class="markdown">${before}</div>`);
  });
});
