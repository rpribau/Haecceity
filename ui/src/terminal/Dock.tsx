// The terminals under the chat (TERMINAL-PANE.md §6; the approved mock ui-mock-3/terminal.html): one dock, a document
// for each tab, and what the page itself says of a terminal in a strip under it, where no program can print. At the
// narrow width it is a sheet over the chat, moved by CSS only: a frame given another parent starts again, empty.
import "./terminal.css";
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type KeyboardEvent, type PointerEvent } from "react";
import { toast } from "../state/app";
import { useStore } from "../state/store";
import { useTheme } from "../theme";
import { visible } from "../text/visible";
import { inApp } from "../wire/app";
import type { Combo } from "./frame";
import { SendButton } from "./send";
import { close, focusTerminal, frameMounted, frontTab, heightKept, keepHeight, listen, retheme, start, takeOver, terminals, type End, type Tab } from "./state";
import { Bar, tabId } from "./Tabs";
import { fill, W } from "./words";

const LEAST = 120;
const CHAT = 160;
/** One row of the terminal: what an arrow on the edge moves. */
const ROW = 15;

const narrow = typeof matchMedia === "function" ? matchMedia("(max-width: 860px)") : null;
export const useNarrow = () =>
  useSyncExternalStore(
    (l) => (narrow?.addEventListener("change", l), () => narrow?.removeEventListener("change", l)),
    () => narrow?.matches ?? false,
  );

export function Dock({ offline, onCombo }: { offline: boolean; onCombo: (combo: Combo) => void }) {
  const s = useStore(terminals, (x) => x);
  const { theme } = useTheme();
  const pane = useRef<HTMLDivElement>(null);
  const front = frontTab(s);
  const combo = useRef(onCombo);
  useEffect(() => {
    combo.current = onCombo;
  });
  useEffect(() => listen((c) => combo.current(c)), []);
  useEffect(retheme, [theme]);

  const frame = () => pane.current?.querySelector<HTMLIFrameElement>("iframe:not(.tm-behind)");
  useEffect(() => {
    // A double click on a tab: its two clicks ask for the terminal, and the name's field wins.
    if (!s.focus || s.renaming !== null) return;
    const el = frame();
    // A tab with no terminal to type in has its button instead ("Show it here", "Start a new one here").
    if (!el || front?.end) return void pane.current?.querySelector<HTMLElement>("button.btn-secondary")?.focus();
    el.focus({ preventScroll: true });
    el.contentWindow?.postMessage({ type: "focus" }, location.origin);
  }, [s.focus]);
  // The shell ended under the person's hands: the next key is for what comes after it.
  useEffect(() => {
    if (front?.end && document.activeElement === frame()) pane.current?.querySelector<HTMLElement>(".tm-foot .btn-secondary")?.focus();
  }, [front?.end]);
  useEffect(() => {
    const away = (e: FocusEvent) => (e.target as Element).tagName !== "IFRAME" && terminals.getState().ring && terminals.setState({ ring: false });
    document.addEventListener("focusin", away);
    return () => document.removeEventListener("focusin", away);
  }, []);

  return (
    <section className="tm-dock" aria-label={W.terminal} hidden={!s.open}>
      <Edge />
      <Bar offline={offline} />
      <div ref={pane} className={s.ring && !front?.end && !front?.elsewhere ? "tm-pane tm-ring" : "tm-pane"} id="tm-pane" role="tabpanel" aria-labelledby={front && tabId(front.key)}>
        <div className="tm-fit">
          {s.tabs.map((t) => t.id && !t.elsewhere && <Frame key={t.key} tab={t} behind={t !== front} />)}
          {front?.elsewhere && (
            <div className="tm-away">
              <p>{W.elsewhere}</p>
              <button type="button" className="btn btn-secondary btn-sm" onClick={() => void takeOver(front.key)}>
                {W.show}
              </button>
            </div>
          )}
          {s.selection && front && <Selection key={front.key} {...s.selection} />}
        </div>
        <div className="tm-foot" role="status" hidden={!front?.end}>
          {front?.end && <Ended tab={front} end={front.end} minutes={Math.round((s.info?.keep_secs ?? 900) / 60)} />}
        </div>
      </div>
    </section>
  );
}

function Frame({ tab, behind }: { tab: Tab; behind: boolean }) {
  const el = useRef<HTMLIFrameElement>(null);
  useLayoutEffect(() => frameMounted(tab.key, el.current!), [tab.key]);
  return <iframe ref={el} className={behind ? "tm-frame tm-behind" : "tm-frame"} src="/terminal-frame" title={fill(W.pane, { name: visible(tab.name) })} />;
}

function Ended({ tab, end, minutes }: { tab: Tab; end: End; minutes: number }) {
  const says = () => {
    if (end.kind === "failed") return fill(W.failed, { reason: visible(end.reason) });
    if (end.kind === "stopped") return W.stopped;
    if (end.kind === "lost" || end.exit.reason === "expired") return fill(W.expired, { n: minutes });
    if (end.exit.signal) return fill(W.killed, { name: visible(end.exit.signal) });
    return typeof end.exit.code === "number" ? fill(W.exited, { code: end.exit.code }) : W.ended;
  };
  return (
    <>
      <span className="grow">{says()}</span>
      {end.kind !== "stopped" && (
        <>
          <button type="button" className="btn btn-ghost btn-sm" onClick={() => void close(tab.key)}>
            {W.close}
          </button>
          <button type="button" className="btn btn-secondary btn-sm" onClick={() => void start({ at: tab.key })}>
            {W.fresh}
          </button>
        </>
      )}
    </>
  );
}

/** What to do with the selected text: under its last row, or over its first when there is no room below. */
function Selection({ text, top, bottom }: { text: string; top: number; bottom: number }) {
  const bar = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = bar.current!;
    const room = el.parentElement!.clientHeight;
    const high = el.offsetHeight;
    const under = bottom + 6;
    const y = under + high < room ? under : top - high - 6 > 0 ? top - high - 6 : room - high - 10;
    el.style.setProperty("top", `${Math.max(4, Math.min(y, room - high - 4))}px`);
  });
  const copy = () => void navigator.clipboard?.writeText(text).then(() => (toast("Copied."), focusTerminal()), () => toast(inApp ? "It could not be copied." : "The browser did not let the page copy.", "error"));
  return (
    <div ref={bar} className="ch-selbar tm-selbar" role="toolbar" aria-label={W.selected}>
      <button type="button" className="btn btn-ghost btn-sm" onClick={copy}>
        {W.copy}
      </button>
      <SendButton text={text} />
    </div>
  );
}

/** The dock's top edge: dragged, moved a row by an arrow key, 40% again on a double click (§6.2, proposal 11). */
function Edge() {
  const grip = useRef<HTMLDivElement>(null);
  // The dock itself: its ref is not set yet when these effects run.
  const dock = () => grip.current!.parentElement!;
  const [height, setHeight] = useState(heightKept);
  const [is, setIs] = useState({ now: 0, max: 0 });
  useLayoutEffect(() => {
    if (height === null) dock().style.removeProperty("--tm-h");
    else dock().style.setProperty("--tm-h", `${height}px`);
  }, [height]);
  useEffect(() => {
    if (typeof ResizeObserver === "undefined") return;
    const el = dock();
    const look = () => {
      const now = el.offsetHeight;
      setIs({ now, max: el.parentElement!.clientHeight - CHAT });
      // A toast comes over the chat, never over the prompt.
      if (now && !narrow?.matches) document.body.style.setProperty("--tm-toast", `${now}px`);
      else document.body.style.removeProperty("--tm-toast");
    };
    const seen = new ResizeObserver(look);
    seen.observe(el);
    seen.observe(el.parentElement!);
    return () => {
      seen.disconnect();
      document.body.style.removeProperty("--tm-toast");
    };
  }, []);
  const to = (px: number) => {
    const next = Math.round(Math.max(LEAST, Math.min(dock().parentElement!.clientHeight - CHAT, px)));
    setHeight(next);
    return next;
  };
  const drag = (e: PointerEvent<HTMLDivElement>) => {
    if (e.button) return;
    e.preventDefault();
    const held = e.currentTarget;
    const from = dock().offsetHeight + e.clientY;
    let last: number | null = null;
    const move = (m: globalThis.PointerEvent) => (last = to(from - m.clientY));
    // Held: the frame under it would swallow the moves.
    held.setPointerCapture(e.pointerId);
    held.addEventListener("pointermove", move);
    held.addEventListener("lostpointercapture", () => (held.removeEventListener("pointermove", move), last !== null && keepHeight(last)), { once: true });
  };
  const onKey = (e: KeyboardEvent) => {
    const by = { ArrowUp: ROW, ArrowDown: -ROW }[e.key];
    if (!by) return;
    e.preventDefault();
    keepHeight(to(dock().offsetHeight + by));
  };
  return (
    <div
      ref={grip}
      className="tm-grip"
      role="separator"
      tabIndex={0}
      aria-orientation="horizontal"
      aria-label={W.height}
      aria-valuemin={LEAST}
      aria-valuemax={is.max}
      aria-valuenow={is.now}
      title={`${W.height}. Double click: 40%`}
      onPointerDown={drag}
      onKeyDown={onKey}
      onDoubleClick={() => (setHeight(null), keepHeight(null))}
    />
  );
}
