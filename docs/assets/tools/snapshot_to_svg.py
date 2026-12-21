#!/usr/bin/env python3
"""Draw a snapshot of the TUI (crates/hae-tui/src/snapshots/*.snap) as an SVG, dark and light.

usage: python3 -I docs/assets/tools/snapshot_to_svg.py <snapshot> <output-prefix>
writes <output-prefix>-dark.svg and <output-prefix>-light.svg

<snapshot> is either
- a styled pair, named without its suffix: `<snapshot>_dark.snap` and `<snapshot>_light.snap`, each a ratatui
  `Buffer` as its Debug prints it (the cells, then every style change). The tests that write them draw the real
  TUI in true colour, once per theme (`readme_*` in crates/hae-tui), so the image keeps the terminal's colours and
  weights: bold, dim, italic, reverse (the selected choice), crossed out;
- or one plain text snapshot (`<file>.snap`, a TestBackend frame): characters only, drawn in one colour.

The paper is the web design's (UI-DESIGN-2 §4.3); a cell with the terminal's own colour (`Reset`) is drawn in ink.
Every glyph is placed on its own column (an x list on one <text> per run), so the grid holds in any monospace font.
Blank rows above the first text are cut (the frame is drawn from one row above it); nothing else is changed.
"""
import os
import re
import sys
from xml.sax.saxutils import escape

CW, LH, FS, PAD = 9, 20, 15, 18
# (paper, ink): UI-DESIGN-2 §4.3 --paper and --ink, the TUI's ink role (TUI-DESIGN §3.3)
THEMES = {"dark": ("#161615", "#ebebe6"), "light": ("#fafaf8", "#1b1b19")}
DEFAULT = (None, None, frozenset())  # fg, bg, modifiers

ROW = re.compile(r'^\s*"(.*)",(\s*//.*)?$')
STYLE = re.compile(r"^\s*x: (\d+), y: (\d+), fg: (\w+(?:\([^)]*\))?), bg: (\w+(?:\([^)]*\))?),"
                   r"(?: underline: \w+(?:\([^)]*\))?,)? modifier: ([A-Z_ |]+),\s*$")


def color(v):
    m = re.fullmatch(r"Rgb\((\d+), (\d+), (\d+)\)", v)
    if m:
        return "#%02x%02x%02x" % tuple(int(x) for x in m.groups())
    return None  # Reset (the terminal's own), or a named colour the true-colour frames do not use


def body(path):
    text = open(path, encoding="utf-8").read()
    return text.split("\n---\n", 2)[-1]


def plain(path):
    rows = body(path).split("\n")
    if rows and rows[-1] == "":
        rows.pop()
    if rows and rows[0].startswith('"'):  # insta's Debug form of a TestBackend: one quoted string per row
        rows = [r[1:-1].replace('\\"', '"').replace("\\\\", "\\") for r in rows]
    return [[(c, DEFAULT) for c in r] for r in rows]


def styled(path):
    """The cells of a Buffer's Debug, each with its (fg, bg, modifiers)."""
    rows, changes, part = [], [], None
    for line in body(path).split("\n"):
        s = line.strip()
        if s.startswith("content:"):
            part = "content"
        elif s.startswith("styles:"):
            part = "styles"
        elif part == "content" and (m := ROW.match(line)):
            rows.append(list(m.group(1)))
        elif part == "styles" and (m := STYLE.match(line)):
            x, y, fg, bg, mods = m.groups()
            flags = frozenset(f for f in mods.replace(" ", "").split("|") if f != "NONE")
            changes.append((int(y), int(x), (color(fg), color(bg), flags)))
    if not rows:
        sys.exit(f"{path}: no Buffer content")
    out, style, k = [], DEFAULT, 0
    for y, row in enumerate(rows):
        cells = []
        for x, c in enumerate(row):
            while k < len(changes) and changes[k][:2] <= (y, x):
                style = changes[k][2]
                k += 1
            cells.append((c, style))
        out.append(cells)
    return out


def svg(frame, paper, ink):
    cols = max(len(r) for r in frame)
    w, h = cols * CW + 2 * PAD, len(frame) * LH + 2 * PAD
    out = [f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" role="img">',
           f'<rect width="{w}" height="{h}" rx="8" fill="{paper}"/>',
           f'<g font-family="ui-monospace, Menlo, Consolas, \'DejaVu Sans Mono\', monospace" font-size="{FS}">']
    for i, row in enumerate(frame):
        y = PAD + i * LH + FS
        x = 0
        while x < len(row):
            style = row[x][1]
            end = x
            while end < len(row) and row[end][1] == style:
                end += 1
            fg, bg, mods = style
            fg, bg = fg or ink, bg
            if "REVERSED" in mods:
                fg, bg = bg or paper, fg
            if bg:
                out.append(f'<rect x="{PAD + x * CW}" y="{PAD + i * LH}" width="{(end - x) * CW}" '
                           f'height="{LH}" fill="{bg}"/>')
            attrs = f' fill="{fg}"'
            if "BOLD" in mods:
                attrs += ' font-weight="700"'
            if "ITALIC" in mods:
                attrs += ' font-style="italic"'
            if "DIM" in mods:
                attrs += ' opacity="0.6"'
            if "CROSSED_OUT" in mods:
                attrs += ' text-decoration="line-through"'
            if "UNDERLINED" in mods:
                attrs += ' text-decoration="underline"'
            text = "".join(c for c, _ in row[x:end])
            for m in re.finditer(r"\S+", text):
                xs = " ".join(str(PAD + (x + c) * CW) for c in range(m.start(), m.end()))
                out.append(f'<text y="{y}" x="{xs}"{attrs}>{escape(m.group())}</text>')
            x = end
    out.append("</g></svg>")
    return "\n".join(out) + "\n"


def trim(frame):
    first = next(i for i, r in enumerate(frame) if "".join(c for c, _ in r).strip())
    return frame[max(first - 1, 0):]


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    src, prefix = sys.argv[1], sys.argv[2]
    for name, (paper, ink) in THEMES.items():
        frame = plain(src) if os.path.isfile(src) else styled(f"{src}_{name}.snap")
        open(f"{prefix}-{name}.svg", "w", encoding="utf-8").write(svg(trim(frame), paper, ink))
