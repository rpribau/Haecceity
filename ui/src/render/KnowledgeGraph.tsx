// The knowledge explorer's canvas (UI-DESIGN-2 §9.3-9.6): what layout.ts placed, drawn as SVG. React renders which
// nodes exist and their classes; positions, the camera and the motion are written as SVG attributes in animation
// frames (no `style`: the CSP's `style-src 'self'`). Shapes and lines live in the world (scaled by the camera, lines
// with a non-scaling stroke); labels live in screen space so they keep their size at any zoom. Every label is passed in
// already through `visible` by the caller.
import { forwardRef, useCallback, useEffect, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactElement } from "react";
import { fitCam, labelSpots, settleLabels, type Box, type Cam, type Placed, type View } from "../pages/knowledge/layout";

export interface GraphHandle {
  /** Frame these keys (the selection and what it opened), animated unless motion is reduced. */
  fit(keys: string[], pad?: number): void;
  zoomBy(factor: number): void;
}

export interface GraphProps {
  view: View;
  sel: string | null;
  /** Each placed node's state classes (`sel open dim off old new …`), from the explorer. */
  classes: (key: string) => string;
  /** The text of a node's label (already visible-escaped). */
  name: (key: string) => string;
  /** A concept's second line ("20 · 11,715 inside"). */
  sub: (key: string) => string | null;
  /** The keys a node is connected to (its loaded connections), for hover and the selection's lines. */
  links: (key: string) => string[];
  /** Words for a relation between two concepts or along a path. */
  linkText: (count: number, relation: string) => string;
  reduced: boolean;
  label: string;
  describedBy: string;
  onPick: (key: string, double: boolean) => void;
  onPin: (key: string, x: number, y: number) => void;
  onKeyDown: (e: KeyboardEvent<SVGSVGElement>) => void;
}

type Pt = { x: number; y: number };

const ease = (t: number) => 1 - Math.pow(1 - t, 3);
const d = (pts: [Pt | undefined, Pt | undefined][]) =>
  pts.map(([a, b]) => (a && b ? `M${a.x.toFixed(1)},${a.y.toFixed(1)}L${b.x.toFixed(1)},${b.y.toFixed(1)}` : "")).join("");

export const KnowledgeGraph = forwardRef<GraphHandle, GraphProps>(function KnowledgeGraph(props, ref) {
  const { view, sel, reduced } = props;
  const svg = useRef<SVGSVGElement>(null);
  const world = useRef<SVGGElement>(null);
  const edges = useRef<Record<string, SVGPathElement | null>>({});
  const nodeEls = useRef(new Map<string, SVGGElement>());
  const labelEls = useRef(new Map<string, SVGTextElement>());
  const subEls = useRef(new Map<string, SVGTextElement>());
  const linkLabels = useRef<SVGGElement>(null);
  const miniDots = useRef<SVGPathElement>(null);
  const miniView = useRef<SVGRectElement>(null);
  const pos = useRef(new Map<string, Pt>());
  const cam = useRef<Cam>({ x: 0, y: 0, k: 0.7 });
  const size = useRef({ w: 800, h: 600 });
  /** The boxes of what lies on the pane, in its coordinates: no label goes under one (T137-003). Measured after a
   * render and a resize, not at every frame. */
  const covered = useRef<Box[]>([]);
  const cover = () => {
    const el = svg.current;
    if (!el) return;
    const o = el.getBoundingClientRect();
    covered.current = [...(el.parentElement?.querySelectorAll(".kg-status, .kg-keys, .kg-mini, .kg-overlay > *") ?? [])].flatMap((c) => {
      const b = c.getBoundingClientRect();
      return b.width ? [{ x0: b.left - o.left, y0: b.top - o.top, x1: b.right - o.left, y1: b.bottom - o.top }] : [];
    });
  };
  const frames = useRef({ nodes: 0, cam: 0 });
  const viewRef = useRef(view);
  viewRef.current = view;
  const propsRef = useRef(props);
  propsRef.current = props;
  const [hover, setHover] = useState<string | null>(null);
  const hoverLinks = useMemo(() => new Set(hover ? props.links(hover) : []), [hover, props.links]);
  const selLinks = useMemo(() => new Set(sel ? props.links(sel) : []), [sel, props.links]);

  /** Writes every position, the camera, the lines and the labels for the current frame. */
  const paint = useCallback(() => {
    const v = viewRef.current;
    const P = pos.current;
    const c = cam.current;
    world.current?.setAttribute("transform", `translate(${c.x.toFixed(1)},${c.y.toFixed(1)}) scale(${c.k.toFixed(4)})`);
    for (const [k, g] of nodeEls.current) {
      const p = P.get(k);
      if (p) g.setAttribute("transform", `translate(${p.x.toFixed(1)},${p.y.toFixed(1)})`);
    }
    // Labels in screen space, settled so none crosses another and all stay in the pane (T46-007).
    const pr = propsRef.current;
    const h_ = hoverRef.current;
    const near = hoverLinksRef.current;
    const spots = labelSpots(v, P, c, {
      name: pr.name,
      sub: pr.sub,
      link: (i) => (i < v.concepts.length ? pr.linkText(v.concepts[i]!.count, v.concepts[i]!.relation) : (v.path[i - v.concepts.length]?.rel ?? "")),
      on: (p) => p.shape === "concept" || (!p.faint && (p.labelled || p.key === h_ || p.key === selRef.current || near.has(p.key)) && showing(pr.classes(p.key))),
      first: (k) => k === h_ || k === selRef.current,
    });
    const settled = settleLabels(spots, size.current.w, size.current.h, covered.current);
    const put = (t: SVGTextElement | undefined | Element, id: string) => {
      const s = settled.get(id);
      if (!t) return;
      if (!s) return void t.setAttribute("visibility", "hidden");
      t.setAttribute("x", s.x.toFixed(1));
      t.setAttribute("y", s.y.toFixed(1));
      t.setAttribute("text-anchor", s.anchor);
      t.setAttribute("visibility", s.shown ? "visible" : "hidden");
      if (t.textContent !== s.text) t.textContent = s.text;
    };
    for (const [k, t] of labelEls.current) put(t, k);
    for (const [k, t] of subEls.current) put(t, `sub:${k}`);
    (linkLabels.current ? [...linkLabels.current.children] : []).forEach((t, i) => put(t, `link:${i}`));
    const e = edges.current;
    e.tree?.setAttribute("d", d(v.tree.map(([a, b]) => [P.get(a), P.get(b)])));
    e.map?.setAttribute("d", d(v.map.map(([a, b]) => [P.get(a), P.get(b)])));
    e.path?.setAttribute("d", d(v.path.map(({ a, b }) => [P.get(a), P.get(b)])));
    e.concepts?.setAttribute("d", d(v.concepts.map(({ a, b }) => [P.get(a), P.get(b)])));
    const hot: [Pt | undefined, Pt | undefined][] = [];
    const from = hoverRef.current ?? selRef.current;
    if (from && P.has(from)) for (const k of from === hoverRef.current ? hoverLinksRef.current : selLinksRef.current) if (P.has(k)) hot.push([P.get(from), P.get(k)]);
    e.hot?.setAttribute("d", d(hot));
    paintMini();
  }, []);

  const hoverRef = useRef(hover);
  hoverRef.current = hover;
  const selRef = useRef(sel);
  selRef.current = sel;
  const hoverLinksRef = useRef(hoverLinks);
  hoverLinksRef.current = hoverLinks;
  const selLinksRef = useRef(selLinks);
  selLinksRef.current = selLinks;

  /** The overview: the drawn level-0 and concept nodes as dots, the viewport as a rectangle. */
  const mini = useRef({ s: 1, ox: 0, oy: 0 });
  const paintMini = () => {
    const v = viewRef.current;
    const pts = v.placed.filter((p) => p.shape === "concept" || p.member || p.focus || p.spine || p.parent);
    if (!pts.length || !miniDots.current || !miniView.current) return;
    let x0 = Infinity;
    let y0 = Infinity;
    let x1 = -Infinity;
    let y1 = -Infinity;
    for (const p of v.placed) {
      x0 = Math.min(x0, p.x);
      y0 = Math.min(y0, p.y);
      x1 = Math.max(x1, p.x);
      y1 = Math.max(y1, p.y);
    }
    const W = 148;
    const H = 96;
    const s = Math.min(W / (x1 - x0 + 80), H / (y1 - y0 + 80));
    const ox = (W - (x1 - x0) * s) / 2 - x0 * s;
    const oy = (H - (y1 - y0) * s) / 2 - y0 * s;
    mini.current = { s, ox, oy };
    miniDots.current.setAttribute("d", pts.map((p) => `M${(p.x * s + ox).toFixed(1)},${(p.y * s + oy).toFixed(1)}h0.1`).join(""));
    const c = cam.current;
    const { w, h } = size.current;
    miniView.current.setAttribute("x", ((-c.x / c.k) * s + ox).toFixed(1));
    miniView.current.setAttribute("y", ((-c.y / c.k) * s + oy).toFixed(1));
    miniView.current.setAttribute("width", Math.max(4, (w / c.k) * s).toFixed(1));
    miniView.current.setAttribute("height", Math.max(4, (h / c.k) * s).toFixed(1));
  };

  const moveCam = useCallback(
    (to: Cam, animate = true) => {
      cancelAnimationFrame(frames.current.cam);
      const a = { ...cam.current };
      const t0 = performance.now();
      const dur = animate && !reduced ? 300 : 0;
      const step = (now: number) => {
        const t = dur ? Math.min(1, (now - t0) / dur) : 1;
        const e = ease(t);
        cam.current = { x: a.x + (to.x - a.x) * e, y: a.y + (to.y - a.y) * e, k: a.k + (to.k - a.k) * e };
        paint();
        if (t < 1) frames.current.cam = requestAnimationFrame(step);
      };
      if (!dur) step(t0);
      else frames.current.cam = requestAnimationFrame(step);
    },
    [paint, reduced],
  );

  const fit = useCallback(
    (keys: string[], pad = 60, animate = true) => {
      const { w, h } = size.current;
      const to = fitCam(viewRef.current, keys, w, h, pad);
      if (to) moveCam(to, animate);
    },
    [moveCam],
  );

  const zoomBy = useCallback(
    (f: number, cx?: number, cy?: number) => {
      const { w, h } = size.current;
      const x = cx ?? w / 2;
      const y = cy ?? h / 2;
      const c = cam.current;
      const k = Math.max(0.2, Math.min(3, c.k * f));
      cam.current = { k, x: x - ((x - c.x) / c.k) * k, y: y - ((y - c.y) / c.k) * k };
      paint();
    },
    [paint],
  );

  useImperativeHandle(ref, () => ({ fit, zoomBy }), [fit, zoomBy]);

  // A new view: nodes already drawn move from where they are; new ones come out of the node they unfolded from.
  useLayoutEffect(() => {
    const from = new Map<string, Pt>();
    for (const p of view.placed) {
      const was = pos.current.get(p.key);
      const par = p.parent ? (pos.current.get(p.parent) ?? view.at.get(p.parent)) : undefined;
      from.set(p.key, was ? { ...was } : par ? { x: par.x, y: par.y } : { x: p.x, y: p.y });
    }
    pos.current = new Map(from);
    cancelAnimationFrame(frames.current.nodes);
    const t0 = performance.now();
    const dur = reduced ? 0 : 260;
    const step = (now: number) => {
      const t = dur ? Math.min(1, (now - t0) / dur) : 1;
      const e = ease(t);
      for (const p of view.placed) {
        const a = from.get(p.key)!;
        pos.current.set(p.key, { x: a.x + (p.x - a.x) * e, y: a.y + (p.y - a.y) * e });
      }
      paint();
      if (t < 1) frames.current.nodes = requestAnimationFrame(step);
    };
    step(dur ? t0 : t0 + 1);
    if (dur) frames.current.nodes = requestAnimationFrame(step);
  }, [view, reduced, paint]);

  // Every render: React may have put a label's full text back; paint settles it again.
  useLayoutEffect(() => {
    cover();
    paint();
  });

  useEffect(() => {
    const el = svg.current;
    if (!el) return;
    const measure = () => {
      const r = el.getBoundingClientRect();
      size.current = { w: r.width || 800, h: r.height || 600 };
      cover();
      paint();
    };
    measure();
    const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure);
    ro?.observe(el);
    const wheel = (e: WheelEvent) => {
      e.preventDefault();
      const b = el.getBoundingClientRect();
      if (e.ctrlKey || Math.abs(e.deltaY) > Math.abs(e.deltaX)) zoomBy(Math.exp(-e.deltaY * (e.ctrlKey ? 0.01 : 0.0022)), e.clientX - b.left, e.clientY - b.top);
      else {
        cam.current = { ...cam.current, x: cam.current.x - e.deltaX, y: cam.current.y - e.deltaY };
        paint();
      }
    };
    el.addEventListener("wheel", wheel, { passive: false });
    return () => {
      ro?.disconnect();
      el.removeEventListener("wheel", wheel);
      cancelAnimationFrame(frames.current.nodes);
      cancelAnimationFrame(frames.current.cam);
    };
  }, [paint, zoomBy]);

  // Pointer: drag the background to pan, drag a node to move it out of the way, click to open, double-click for lines.
  const drag = useRef<{ x: number; y: number; cam: Cam; key: string | null; moved: boolean } | null>(null);
  const keyAt = (t: EventTarget | null) => (t instanceof Element ? (t.closest("[data-key]")?.getAttribute("data-key") ?? null) : null);
  const onPointerDown = (e: React.PointerEvent<SVGSVGElement>) => {
    if (e.button !== 0) return;
    drag.current = { x: e.clientX, y: e.clientY, cam: { ...cam.current }, key: keyAt(e.target), moved: false };
    svg.current?.setPointerCapture?.(e.pointerId);
  };
  const onPointerMove = (e: React.PointerEvent<SVGSVGElement>) => {
    const g = drag.current;
    if (!g) {
      const k = keyAt(e.target);
      if (k !== hover) setHover(k);
      return;
    }
    const dx = e.clientX - g.x;
    const dy = e.clientY - g.y;
    if (!g.moved && Math.hypot(dx, dy) < 4) return;
    g.moved = true;
    svg.current?.classList.add("dragging");
    const at = g.key ? viewRef.current.at.get(g.key) : undefined;
    if (g.key && at && at.shape !== "concept" && !at.member) {
      const b = svg.current!.getBoundingClientRect();
      const p = { x: (e.clientX - b.left - cam.current.x) / cam.current.k, y: (e.clientY - b.top - cam.current.y) / cam.current.k };
      pos.current.set(g.key, p);
      props.onPin(g.key, p.x, p.y);
      paint();
    } else {
      cam.current = { ...g.cam, x: g.cam.x + dx, y: g.cam.y + dy };
      paint();
    }
  };
  const onPointerUp = () => {
    const g = drag.current;
    drag.current = null;
    svg.current?.classList.remove("dragging");
    if (g && !g.moved && g.key) props.onPick(g.key, false);
  };
  const onMini = (e: React.MouseEvent<SVGSVGElement>) => {
    const b = e.currentTarget.getBoundingClientRect();
    const { s, ox, oy } = mini.current;
    const wx = (e.clientX - b.left - ox) / s;
    const wy = (e.clientY - b.top - oy) / s;
    const { w, h } = size.current;
    moveCam({ k: cam.current.k, x: w / 2 - wx * cam.current.k, y: h / 2 - wy * cam.current.k });
  };

  const setEl = <T extends Element>(map: Map<string, T>, key: string) => (el: T | null) => {
    if (el) map.set(key, el);
    else map.delete(key);
  };

  return (
    <>
      <svg
        ref={svg}
        className="kg-svg"
        tabIndex={0}
        role="application"
        aria-roledescription="map"
        aria-label={props.label}
        aria-describedby={props.describedBy}
        onKeyDown={props.onKeyDown}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerLeave={() => hover !== null && !drag.current && setHover(null)}
        onDoubleClick={(e) => {
          const k = keyAt(e.target);
          if (k) props.onPick(k, true);
        }}
      >
        <g ref={world}>
          <path className="e-concepts" ref={(el) => void (edges.current.concepts = el)} vectorEffect="non-scaling-stroke" />
          <path className="e-map" ref={(el) => void (edges.current.map = el)} vectorEffect="non-scaling-stroke" />
          <path className="e-tree" ref={(el) => void (edges.current.tree = el)} vectorEffect="non-scaling-stroke" />
          <path className="e-hot" ref={(el) => void (edges.current.hot = el)} vectorEffect="non-scaling-stroke" />
          <path className="e-path" ref={(el) => void (edges.current.path = el)} vectorEffect="non-scaling-stroke" />
          {view.placed.map((p) => (
            <g
              key={p.key}
              ref={setEl(nodeEls.current, p.key)}
              data-key={p.key}
              className={`n s-${p.shape} ${props.classes(p.key)}${hover === p.key ? " hover" : ""}${hoverLinks.has(p.key) ? " near" : ""}${p.faint ? " faint" : ""}${p.neighbour ? " neighbour" : ""}${p.sibling ? " sib" : ""}${p.openConcept ? " open-concept" : ""}`}
            >
              {shape(p)}
              <circle className="hit" r={Math.max(10, p.r + 5)} />
            </g>
          ))}
        </g>
        <g className="kg-labels" aria-hidden="true">
          {view.placed.map((p) => (
            <text
              key={p.key}
              ref={setEl(labelEls.current, p.key)}
              className={`lb${p.shape === "concept" ? " lb-concept" : ""}${p.labelled || hover === p.key || p.key === sel || hoverLinks.has(p.key) ? " on" : ""}${p.faint ? " faint" : ""} ${props.classes(p.key)}`}
            >
              {props.name(p.key)}
            </text>
          ))}
          {view.placed
            .filter((p) => p.shape === "concept" && !p.openConcept && props.sub(p.key))
            .map((p) => (
              <text key={`sub-${p.key}`} ref={setEl(subEls.current, p.key)} className={`lb-sub ${props.classes(p.key)}`}>
                {props.sub(p.key)}
              </text>
            ))}
          <g ref={linkLabels}>
            {view.concepts.map((l) => (
              <text key={`${l.a}|${l.b}`} className="lb-link" textAnchor="middle">
                {props.linkText(l.count, l.relation)}
              </text>
            ))}
            {view.path.map((l, i) => (
              <text key={`path-${i}`} className="lb-link" textAnchor="end">
                {l.rel}
              </text>
            ))}
          </g>
        </g>
      </svg>
      <svg className="kg-mini" role="img" aria-label="Overview: click to move there" onClick={onMini}>
        <path ref={miniDots} className="mini-dots" />
        <rect ref={miniView} className="mini-view" />
      </svg>
    </>
  );
});

/** Whether knowledge.css shows a node label with these classes (`.lb.dim` hides all but packages and areas). */
const showing = (cls: string) => !/\b(far|off|old)\b/.test(cls) && (!/\bdim\b/.test(cls) || /\bk-(package|doc_area)\b/.test(cls));

function shape(p: Placed): ReactElement {
  const r = p.r;
  switch (p.shape) {
    case "square":
      return <rect x={-r} y={-r} width={r * 2} height={r * 2} rx={Math.min(4, r / 2)} vectorEffect="non-scaling-stroke" />;
    case "diamond":
      return <rect x={-r} y={-r} width={r * 2} height={r * 2} transform="rotate(45)" vectorEffect="non-scaling-stroke" />;
    case "more":
      return (
        <>
          <circle r={7} vectorEffect="non-scaling-stroke" />
          <path className="plus" d="M-3,0H3M0,-3V3" vectorEffect="non-scaling-stroke" />
        </>
      );
    default:
      return <circle r={r} vectorEffect="non-scaling-stroke" />;
  }
}
