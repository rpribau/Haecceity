// T44-012: an ask's approving controls open only once every line of what runs has been on screen. A box that shows
// all of it counts at once; a taller one counts when it was scrolled to its end (wheel, drag, or the keyboard: the box
// takes focus, and End or the arrows scroll it) or its end mark came into view (a screen reader moving through it).
// Until then the card says how many lines there are and that the rest is below.
// T44-018: a box counts only while the person can see it: the page shown, the box laid out (not in a hidden page or
// tab), no other modal dialog over it, and on screen. A box that mounts where nobody sees it starts unread and is
// measured again when it comes into view.
// T44-020: width is part of it. The boxes wrap, so nothing is off to the side; where a line is still wider than its
// box, the box counts only once it was also scrolled to its right edge.
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";

/** The boxes of one card (`keys`: the ones drawn); `whole` once each was seen to its end. */
export function useWhole(keys: readonly string[]) {
  const [seen, setSeen] = useState<ReadonlySet<string>>(() => new Set());
  const mark = useCallback((key: string) => setSeen((s) => (s.has(key) ? s : new Set(s).add(key))), []);
  return { whole: keys.every((k) => seen.has(k)), mark, seen: (key: string) => seen.has(key) };
}

export type Mark = (key: string) => void;

/** True while `el` can be on the person's screen (T44-018). */
export function onScreen(el: HTMLElement): boolean {
  if (document.visibilityState === "hidden") return false;
  if (!el.isConnected || el.clientHeight <= 0 || el.closest("[hidden],[inert]")) return false;
  if (typeof el.checkVisibility === "function" && !el.checkVisibility({ visibilityProperty: true } as CheckVisibilityOptions)) return false;
  const modal = document.querySelector("dialog[open]");
  if (modal && !modal.contains(el)) return false;
  const r = el.getBoundingClientRect();
  // Where the browser lays out (a box has a size), it must be inside the window.
  const laid = r.width > 0 || r.height > 0;
  return !laid || (r.bottom > 0 && r.right > 0 && r.top < window.innerHeight && r.left < window.innerWidth);
}

/** What a scroll box needs: its element, its end mark, and whether it is taller or wider than it shows. */
export function useBox(key: string, mark: Mark, label: string, text: string) {
  const box = useRef<HTMLElement | null>(null);
  const end = useRef<HTMLSpanElement | null>(null);
  const io = useRef<IntersectionObserver | null>(null);
  // Each edge is counted once it was on screen: the bottom (scrolled to, or the end mark seen) and the right.
  const bottom = useRef(false);
  const right = useRef(false);
  const [over, setOver] = useState(false);
  const [wide, setWide] = useState(false);
  const done = useCallback(() => {
    if (bottom.current && right.current) mark(key);
  }, [key, mark]);
  const check = useCallback(() => {
    const el = box.current;
    if (!el || !onScreen(el)) return;
    if (el.scrollHeight - el.scrollTop - el.clientHeight <= 1) bottom.current = true;
    if (el.scrollWidth - el.scrollLeft - el.clientWidth <= 1) right.current = true;
    done();
  }, [done]);
  const measure = useCallback(() => {
    const el = box.current;
    if (!el) return;
    const w = el.scrollWidth > el.clientWidth + 1;
    setWide(w);
    setOver(el.scrollHeight > el.clientHeight + 1 || w);
    check();
    // A fresh look at the end mark: the observer reports it again where it now is.
    if (io.current && end.current) {
      io.current.unobserve(end.current);
      io.current.observe(end.current);
    }
  }, [check]);
  useLayoutEffect(measure, [measure, text]);
  useEffect(() => {
    const el = end.current;
    if (!el || typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver((seen) => {
      if (seen.some((s) => s.isIntersecting) && box.current && onScreen(box.current)) {
        bottom.current = true;
        done();
      }
    });
    io.current = observer;
    observer.observe(el);
    return () => {
      observer.disconnect();
      io.current = null;
    };
  }, [done, text]);
  // Measured again when it can first be seen: laid out (a page or a tab shown again) or uncovered (a dialog closed).
  useEffect(() => {
    const el = box.current;
    const ro = el && typeof ResizeObserver !== "undefined" ? new ResizeObserver(measure) : null;
    if (el) ro?.observe(el);
    document.addEventListener("visibilitychange", measure);
    document.addEventListener("close", measure, true);
    window.addEventListener("focus", measure);
    return () => {
      ro?.disconnect();
      document.removeEventListener("visibilitychange", measure);
      document.removeEventListener("close", measure, true);
      window.removeEventListener("focus", measure);
    };
  }, [measure]);
  const lines = text.split("\n").length;
  return {
    over,
    wide,
    lines,
    /** Spread on the scrolling element. A taller or wider box takes focus so the keyboard can scroll it. */
    props: {
      ref: (el: HTMLElement | null) => {
        box.current = el;
      },
      onScroll: check,
      ...(over ? { tabIndex: 0, role: "group", "aria-label": `${label}, ${lines} lines` } : {}),
    },
    /** The last thing in the box. */
    endMark: <span ref={end} className="ask-end" />,
  };
}

/** The card's line under a box taller or wider than it shows, until its end was seen. */
export function More({ id, lines, wide, then }: { id: string; lines: number; wide?: boolean; then: string }): ReactNode {
  return (
    <p className="ask-more" id={id}>
      {wide
        ? `${lines} lines, some wider than the box: scroll to the right edge and to the end to ${then}.`
        : `${lines} lines, more below: scroll to the end to ${then}.`}
    </p>
  );
}
