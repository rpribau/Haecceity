// The strings of the product a person may read, taken from the sources (used by no-file-instructions.test.ts): the
// literals and the markup of ui/src through TypeScript's parser, the string literals of crates/*/src through a small
// lexer. Comments and test code are not product text. An expression inside a text is shown as `…`.
import { readdirSync, readFileSync } from "node:fs";
import { join, relative, sep } from "node:path";
import ts from "typescript";

export interface ProductString {
  /** Relative to the repository, `/` separators. */
  file: string;
  line: number;
  /** One line: every run of blanks is one space. */
  text: string;
}

export const REPO = join(process.cwd(), "..");
const flat = (s: string) => s.replace(/\s+/g, " ").trim();
const walk = (dir: string): string[] => readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(join(dir, e.name)) : [join(dir, e.name)]));
const rel = (path: string) => relative(REPO, path).split(sep).join("/");

/** Tags that sit inside a sentence: their text belongs to the sentence around them. */
const INLINE = new Set(["a", "abbr", "b", "bdi", "code", "em", "i", "kbd", "mark", "small", "span", "strong"]);

export function tsStrings(file: string, source: string): ProductString[] {
  const sf = ts.createSourceFile(file, source, ts.ScriptTarget.Latest, true, file.endsWith("x") ? ts.ScriptKind.TSX : ts.ScriptKind.TS);
  const out: ProductString[] = [];
  const add = (node: ts.Node, text: string) => {
    if (flat(text)) out.push({ file, line: sf.getLineAndCharacterOfPosition(node.getStart(sf)).line + 1, text: flat(text) });
  };
  /** The sentence a node adds to the markup around it; what is not an inline part of it is visited on its own. */
  const inline = (node: ts.Node): string => {
    if (ts.isJsxText(node)) return node.text;
    if (ts.isJsxExpression(node)) {
      const e = node.expression;
      if (e && ts.isStringLiteralLike(e)) return e.text;
      if (e) visit(e);
      return "…";
    }
    if (ts.isJsxElement(node) && INLINE.has(node.openingElement.tagName.getText(sf))) {
      visit(node.openingElement.attributes);
      return node.children.map(inline).join("");
    }
    visit(node);
    return "\n";
  };
  const visit = (node: ts.Node): void => {
    if (ts.isImportDeclaration(node) || ts.isExportDeclaration(node) || ts.isTypeNode(node)) return;
    if (ts.isJsxElement(node) || ts.isJsxFragment(node)) {
      if (ts.isJsxElement(node)) visit(node.openingElement.attributes);
      add(node, node.children.map(inline).join(""));
      return;
    }
    if (ts.isStringLiteralLike(node)) return add(node, node.text);
    if (ts.isTemplateExpression(node)) add(node, node.head.text + node.templateSpans.map((s) => `…${s.literal.text}`).join(""));
    ts.forEachChild(node, visit);
  };
  visit(sf);
  return out;
}

const RUST_ESCAPES: Record<string, string> = { n: "\n", r: "\r", t: "\t", "0": "\0" };

/** Every string literal of a Rust file outside its comments and its test-only items. */
export function rustStrings(file: string, source: string): ProductString[] {
  const out: ProductString[] = [];
  let line = 1;
  let depth = 0;
  // A `#[cfg(test)]` or `#[cfg(all(test, …))]` item: skipped to its `;` or to the end of its block, whichever comes first.
  let skip: number | null = null;
  const token = /\/\/[^\n]*|\/\*[\s\S]*?\*\/|#\[cfg\((?:test|all\(test,[^\]]*)\)\]|\b[bc]?r(#*)"([\s\S]*?)"\1|"((?:[^"\\]|\\[\s\S])*)"|'(?:[^'\\\n]|\\[^\n]{1,10}?)'|[{};\n]/g;
  for (const m of source.matchAll(token)) {
    const [all, , raw, quoted] = m;
    const text = raw ?? quoted;
    if (text !== undefined) {
      const value =
        raw ??
        quoted!.replace(/\\(?:\r?\n\s*|u\{([0-9a-fA-F_]+)\}|x([0-9a-fA-F]{2})|([\s\S]))/g, (_, u?: string, x?: string, c?: string) => (u || x ? String.fromCodePoint(parseInt((u ?? x)!, 16)) : c ? (RUST_ESCAPES[c] ?? c) : ""));
      if (skip === null && flat(value)) out.push({ file, line, text: flat(value) });
    } else if (all.startsWith("#[cfg(")) skip ??= depth;
    else if (all === "{") depth++;
    else if (all === "}") {
      depth--;
      if (skip === depth) skip = null;
    } else if (all === ";" && skip === depth) skip = null;
    line += all.split("\n").length - 1;
  }
  return out;
}

/** The page's own sources; `src/gen` is generated types. */
export const uiStrings = (): ProductString[] =>
  walk(join(REPO, "ui/src"))
    .filter((f) => /\.tsx?$/.test(f) && !rel(f).startsWith("ui/src/gen/"))
    .flatMap((f) => tsStrings(rel(f), readFileSync(f, "utf8")));

/** Every crate that ships; the two fixture crates and the test files are not the product. */
export const crateStrings = (): ProductString[] =>
  readdirSync(join(REPO, "crates"))
    .filter((c) => !c.startsWith("hae-fixture"))
    .flatMap((c) => walk(join(REPO, "crates", c, "src")))
    .filter((f) => f.endsWith(".rs") && !/(^|\/)(tests?|[a-z0-9_]+_tests?|test_[a-z0-9_]+|tests_[a-z0-9_]+)(\.rs$|\/)/.test(rel(f)))
    .flatMap((f) => rustStrings(rel(f), readFileSync(f, "utf8")));
