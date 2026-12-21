// The display rule for untrusted text, the same as `hae_protocol::visible` (checked against
// crates/hae-protocol/tests/visible_vectors.json): letters, marks, numbers, punctuation, symbols and the plain
// space are shown as themselves; everything else (newlines, tabs, controls, format and unassigned characters, other
// blanks, default-ignorable characters) is escaped (`\n`, `\u{202e}`), and a run of 4 or more of one such character
// is collapsed to `<char>×<count>` (spaces as `␠`).

const SHOWN = /^[\p{L}\p{M}\p{N}\p{P}\p{S}]$/u;
/** Letters, marks and symbols drawn as a blank (BRAILLE PATTERN BLANK, KHITAN FILLER, NULL NOTEHEAD). */
const BLANK_GLYPHS = new Set([0x2800, 0x16fe4, 0x1d159]);

/** Unicode's Default_Ignorable_Code_Point. */
function defaultIgnorable(cp: number): boolean {
  return (
    cp === 0xad ||
    cp === 0x34f ||
    cp === 0x61c ||
    (cp >= 0x115f && cp <= 0x1160) ||
    (cp >= 0x17b4 && cp <= 0x17b5) ||
    (cp >= 0x180b && cp <= 0x180f) ||
    (cp >= 0x200b && cp <= 0x200f) ||
    (cp >= 0x202a && cp <= 0x202e) ||
    (cp >= 0x2060 && cp <= 0x206f) ||
    cp === 0x3164 ||
    (cp >= 0xfe00 && cp <= 0xfe0f) ||
    cp === 0xfeff ||
    cp === 0xffa0 ||
    (cp >= 0xfff0 && cp <= 0xfff8) ||
    (cp >= 0x1bca0 && cp <= 0x1bca3) ||
    (cp >= 0x1d173 && cp <= 0x1d17a) ||
    (cp >= 0xe0000 && cp <= 0xe0fff)
  );
}

function shown(c: string): boolean {
  const cp = c.codePointAt(0)!;
  return c === " " || (SHOWN.test(c) && !defaultIgnorable(cp) && !BLANK_GLYPHS.has(cp));
}

function token(c: string): string {
  if (c === "\n") return "\\n";
  if (c === "\r") return "\\r";
  if (c === "\t") return "\\t";
  return `\\u{${c.codePointAt(0)!.toString(16)}}`;
}

/** `text` on one line with nothing hidden. */
export function visible(text: string): string {
  const chars = [...text];
  let out = "";
  for (let i = 0; i < chars.length; ) {
    const c = chars[i]!;
    if (c !== " " && shown(c)) {
      out += c;
      i++;
      continue;
    }
    let run = 1;
    while (chars[i + run] === c) run++;
    if (c === " " && run < 4) {
      out += " ";
      i++;
    } else if (run >= 4) {
      out += `${c === " " ? "␠" : token(c)}×${run}`;
      i += run;
    } else {
      out += token(c);
      i++;
    }
  }
  return out;
}

/** Text that keeps its lines (tool output, diffs): each line through [`visible`], tabs and indentation kept. */
export function visibleLines(text: string): string {
  return text
    .split("\n")
    .map((line) => {
      const indent = /^[ \t]*/.exec(line)![0];
      const rest = line.slice(indent.length).replace(/\r$/, "");
      return indent + rest.split("\t").map(visible).join("\t");
    })
    .join("\n");
}

/** Markdown source with every hidden character escaped but its layout kept (newlines, tabs, space runs). */
export function revealHidden(text: string): string {
  let out = "";
  for (const c of text) out += c === "\n" || c === "\t" || c === " " || shown(c) ? c : token(c);
  return out;
}
