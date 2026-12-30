// Markdown for assistant text, `CommandReply { markdown }` and the plan (UI.md §4.4): raw HTML is skipped, links show
// their destination and open only http, https and mailto in a new tab, images are never fetched (a link to them
// instead), code is highlighted as a tree by rehype-highlight. Hidden characters are escaped before parsing.
import { createElement, Fragment, memo, type ReactNode, useEffect, useReducer, useRef } from "react";
import { jsx, jsxs } from "react/jsx-runtime";
import { type Components, toJsxRuntime } from "hast-util-to-jsx-runtime";
import rehypeHighlight from "rehype-highlight";
import remarkGfm from "remark-gfm";
import remarkParse from "remark-parse";
import remarkRehype from "remark-rehype";
import { unified } from "unified";
import bash from "highlight.js/lib/languages/bash";
import c from "highlight.js/lib/languages/c";
import cpp from "highlight.js/lib/languages/cpp";
import csharp from "highlight.js/lib/languages/csharp";
import css from "highlight.js/lib/languages/css";
import diff from "highlight.js/lib/languages/diff";
import dockerfile from "highlight.js/lib/languages/dockerfile";
import go from "highlight.js/lib/languages/go";
import ini from "highlight.js/lib/languages/ini";
import java from "highlight.js/lib/languages/java";
import javascript from "highlight.js/lib/languages/javascript";
import json from "highlight.js/lib/languages/json";
import kotlin from "highlight.js/lib/languages/kotlin";
import makefile from "highlight.js/lib/languages/makefile";
import markdown from "highlight.js/lib/languages/markdown";
import php from "highlight.js/lib/languages/php";
import python from "highlight.js/lib/languages/python";
import ruby from "highlight.js/lib/languages/ruby";
import rust from "highlight.js/lib/languages/rust";
import shell from "highlight.js/lib/languages/shell";
import sql from "highlight.js/lib/languages/sql";
import swift from "highlight.js/lib/languages/swift";
import typescript from "highlight.js/lib/languages/typescript";
import xml from "highlight.js/lib/languages/xml";
import yaml from "highlight.js/lib/languages/yaml";
import { visible } from "../text/visible";
import { Code } from "./Code";
import { type Read, type Reader, readOn } from "./stream";

const languages = {
  bash, c, cpp, csharp, css, diff, dockerfile, go, ini, java, javascript, json, kotlin, makefile, markdown, php,
  python, ruby, rust, shell, sql, swift, typescript, xml, yaml,
};
const aliases = { ini: ["toml"], bash: ["sh", "zsh"], xml: ["html"], shell: ["console"] };

const SAFE = new Set(["http:", "https:", "mailto:"]);

/** `href` when it is an absolute http, https or mailto URL; otherwise `null`. */
export function safeUrl(href: string | undefined): string | null {
  if (!href) return null;
  try {
    const url = new URL(href);
    return SAFE.has(url.protocol) ? url.href : null;
  } catch {
    return null;
  }
}

type HastNode = { type: string; value?: string; children?: HastNode[]; tagName?: string; properties?: Record<string, unknown> };

function textOf(node: HastNode | undefined): string {
  if (!node) return "";
  if (node.type === "text") return node.value ?? "";
  return (node.children ?? []).map(textOf).join("");
}

function Link({ href, children }: { href?: string; children?: ReactNode }) {
  const url = safeUrl(href);
  if (!url) {
    return (
      <span className="link-refused">
        {children}
        {href ? <span className="link-dest"> (link not opened: {visible(href)})</span> : null}
      </span>
    );
  }
  return (
    <>
      <a href={url} target="_blank" rel="noopener noreferrer">
        {children}
      </a>
      {children === href || children === url ? null : <span className="link-dest"> ({visible(url)})</span>}
    </>
  );
}

const components: Components = {
  // A frame that scrolls sideways inside the column (UI-VISUAL §8.10); the page never does.
  table: ({ children }) => (
    <div className="table-wrap">
      <table>{children}</table>
    </div>
  ),
  a: ({ href, children }) => <Link href={href}>{children}</Link>,
  // Never fetched: the CSP forbids it and a remote image would tell its host the session is open.
  img: ({ src, alt }) => {
    const url = safeUrl(typeof src === "string" ? src : undefined);
    const label = `image${alt ? ` "${visible(alt)}"` : ""}`;
    return (
      <span className="image-placeholder">
        [{label}: {url ? <Link href={url}>{visible(url)}</Link> : visible(String(src ?? ""))}]
      </span>
    );
  },
  pre: ({ node, children }) => {
    const code = (node as HastNode | undefined)?.children?.find((n) => n.tagName === "code");
    const classes = (code?.properties?.className as string[] | undefined) ?? [];
    const language = classes.find((c) => c.startsWith("language-"))?.slice("language-".length);
    return (
      <Code language={language} text={textOf(code)}>
        {children}
      </Code>
    );
  },
};

// Built once for the page's life: a new one registers the 25 languages again.
const pipeline = unified()
  .use(remarkParse)
  .use(remarkGfm)
  // Raw HTML stays a `raw` node, which `toJsxRuntime` draws as nothing.
  .use(remarkRehype, { allowDangerousHtml: true })
  .use(rehypeHighlight, { languages, aliases, detect: false, plainText: ["text", "txt", "plaintext"] })
  .freeze();

const read: Reader = (source, key) => {
  const tree = pipeline.parse(source);
  const parts = pipeline.runSync(tree).children.map((node, i) =>
    node.type === "text"
      ? node.value
      : // The real destination reaches `Link`/`img`, which show it and allow only http, https and mailto.
        createElement(
          Fragment,
          { key: key + i },
          toJsxRuntime(node, { Fragment, components, ignoreInvalidStyle: true, jsx, jsxs, passKeys: true, passNode: true }),
        ),
  );
  return { tree, parts };
};

/** Reading costs about 1 ms per 1,000 characters: an open part longer than `LONG` is read at most every `PAUSE` ms. */
const LONG = 2000;
const PAUSE = 100;

/** Markdown of untrusted text. Re-renders only when `text` changes. While it is `streaming`, text added at the end reads
 * only the open block, and a long open block in steps; when that ends the text is read whole, as a loaded one is. */
export const Markdown = memo(function Markdown({ text, streaming = false }: { text: string; streaming?: boolean }) {
  const last = useRef<Read>(null);
  const readAt = useRef(0);
  const [, readLater] = useReducer((n: number) => n + 1, 0);
  const long = last.current !== null && text.length - last.current.from > LONG;
  const wait = streaming && long ? readAt.current + PAUSE - performance.now() : 0;
  if (wait <= 0) {
    last.current = readOn(streaming ? last.current : null, text, read);
    readAt.current = performance.now();
  }
  useEffect(() => {
    if (wait <= 0) return;
    const timer = setTimeout(readLater, wait);
    return () => clearTimeout(timer);
  });
  return <div className="markdown">{last.current!.parts}</div>;
});
