// The terminal's own document, `/terminal-frame` (TERMINAL-PANE.md §12.2): xterm.js in a frame of the page's origin,
// apart only because the emulator writes `<style>` elements, which the page's policy refuses. It draws bytes and says
// what was typed; it opens nothing, keeps nothing and reaches no network. What a program prints can do no more than
// draw: no clipboard (OSC 52), no answer with text it chose, no link without the person's key held (R8).
import "@xterm/xterm/css/xterm.css";
import "./frame.css";
import { FitAddon } from "@xterm/addon-fit";
import { Unicode11Addon } from "@xterm/addon-unicode11";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { Terminal } from "@xterm/xterm";
import { heard, webAddress, type Combo, type FromFrame, type ToFrame } from "../frame";
import { clean } from "../paste";

const MAC = /Mac|iPhone|iPad/.test(navigator.platform);
const say = (m: FromFrame) => window.parent.postMessage(m, location.origin);
const follow = (e: MouseEvent, url: string) => {
  if ((MAC ? e.metaKey : e.ctrlKey) && webAddress(url)) say({ type: "link", url });
};

const term = new Terminal({
  allowProposedApi: true, // `unicode`
  fontSize: 12.5,
  lineHeight: 1,
  linkHandler: { activate: follow },
  minimumContrastRatio: 4.5,
  scrollback: 5000,
});
const fit = new FitAddon();
term.loadAddon(fit);
term.loadAddon(new WebLinksAddon(follow));
term.loadAddon(new Unicode11Addon());
term.unicode.activeVersion = "11";
const root = document.getElementById("t")!;
term.open(root);

/** The page's own keys. By place too: on many keyboards ` is a dead accent and never arrives as a letter. */
function own(e: KeyboardEvent): Combo | null {
  if (e.ctrlKey && (e.key === "`" || e.code === "Backquote")) return "ctrl+`";
  if (e.metaKey && e.key.toLowerCase() === "k") return "cmd+k";
  return e.key === "F6" ? (e.shiftKey ? "shift+f6" : "f6") : null;
}

term.attachCustomKeyEventHandler((e) => {
  const combo = own(e);
  if (combo) {
    e.preventDefault();
    if (e.type === "keydown") say({ type: "key", combo });
    return false;
  }
  // ⌘C is the browser's; Ctrl+C with a selection copies where Ctrl is the key of commands, else it interrupts.
  const c = e.ctrlKey && !e.altKey && !e.metaKey && e.key.toLowerCase() === "c";
  if (c && term.hasSelection() && (e.shiftKey || !MAC)) {
    e.preventDefault();
    if (e.type === "keydown") {
      void navigator.clipboard?.writeText(term.getSelection()).catch(() => {});
      // so that the next Ctrl+C interrupts
      if (!e.shiftKey) term.clearSelection();
    }
    return false;
  }
  return !(c && e.shiftKey); // Ctrl+Shift+C with nothing selected is not the interrupt
});

// Before the emulator's own listener: it would type a control character the text hides.
document.addEventListener(
  "paste",
  (e) => {
    e.preventDefault();
    e.stopImmediatePropagation();
    if (!term.options.disableStdin) term.paste(clean(e.clipboardData?.getData("text/plain") ?? ""));
  },
  true,
);

/** Replays being drawn: a program's old questions in them must not be answered into the shell of now. */
let replays = 0;
term.onData((data) => replays || say({ type: "input", data }));
term.onResize(({ cols, rows }) => say({ type: "size", cols, rows }));

let pressed = false;
let told = false;
function tellSelection(): void {
  const at = term.getSelectionPosition();
  if (pressed || (!at && !told)) return;
  told = !!at;
  const row = root.querySelector(".xterm-screen")!.clientHeight / term.rows;
  const top = term.buffer.active.viewportY;
  say({ type: "selection", text: term.getSelection(), top: at ? (at.start.y - top) * row : 0, bottom: at ? (at.end.y - top + 1) * row : 0 });
}
term.onSelectionChange(tellSelection);
term.onScroll(tellSelection);
document.addEventListener("pointerdown", () => (pressed = true), true);
document.addEventListener("pointerup", () => ((pressed = false), setTimeout(tellSelection)), true);

/** Not while the frame is hidden with the dock: it has no size then, and keeps the one it had. */
const refit = () => innerWidth && innerHeight && fit.fit();
new ResizeObserver(refit).observe(document.documentElement);

// The page gave the focus back to the frame (a dialog closed): it is the terminal's, the only thing here to type in.
window.addEventListener("focus", () => term.focus());

window.addEventListener("message", (e) => {
  if (!heard(e, window.parent) || typeof e.data !== "object" || e.data === null) return;
  const m = e.data as ToFrame;
  switch (m.type) {
    case "write": {
      const bytes = Uint8Array.from(atob(m.data), (c) => c.charCodeAt(0));
      if (m.replay) replays++;
      term.write(bytes, () => {
        if (m.replay) replays--;
        say({ type: "drawn", bytes: bytes.length });
      });
      return;
    }
    case "reset":
      // Among the bytes and not `reset()`: what was written before it is drawn before it.
      term.write("\u001bc");
      return;
    case "theme":
      Object.assign(term.options, { theme: m.colours, fontFamily: m.font, fontSize: m.size });
      document.body.style.background = m.colours.background;
      document.body.style.setProperty("--quiet", m.grey);
      refit();
      return;
    case "name":
      term.textarea?.setAttribute("aria-label", m.name);
      return;
    case "over":
      Object.assign(term.options, { disableStdin: true, cursorInactiveStyle: "none", cursorBlink: false });
      term.write("\u001b[?25l");
      document.body.classList.toggle("over", m.grey);
      return;
    case "unselect":
      term.clearSelection();
      return;
    case "focus":
      term.focus();
      return;
  }
});

refit();
say({ type: "ready", cols: term.cols, rows: term.rows });
