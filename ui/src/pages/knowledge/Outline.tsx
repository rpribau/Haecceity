// The outline (UI-DESIGN-2 §9.5, §8): the whole map as a tree for screen readers and for people who think in lists,
// with the store's real counts. Selecting a row selects on the canvas and the reverse. The ARIA tree pattern: one
// row in the tab order, ↑ ↓ move, → opens or steps in, ← closes or steps out, Home End, Enter selects. The provenance
// filters apply here too (a row that does not pass is left out, so the list-first narrow view filters).
import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { count } from "./data";
import type { ExplorerApi } from "./Explorer";

const ROWS = 200;

export function Outline({ api }: { api: ExplorerApi }) {
  const { tree, sel } = api;
  const [open, setOpen] = useState<Set<string>>(() => new Set(["concept:code"]));
  const [focusKey, setFocusKey] = useState<string | null>(null);
  const box = useRef<HTMLUListElement>(null);
  const focusing = useRef(false);

  // The selection's ancestors open, so the selected row is always in the list.
  useEffect(() => {
    if (!sel) return;
    const anc = tree.ancestors(sel);
    if (anc.some((a) => !open.has(a))) setOpen((o) => new Set([...o, ...anc]));
  }, [sel, api.version]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (!sel) return;
    box.current?.querySelector('[aria-selected="true"]')?.scrollIntoView?.({ block: "nearest" });
  }, [sel]);
  useEffect(() => {
    if (!focusing.current || !focusKey) return;
    focusing.current = false;
    [...(box.current?.querySelectorAll<HTMLElement>('[role="treeitem"]') ?? [])].find((el) => el.dataset.key === focusKey)?.focus();
  });

  const toggle = (key: string, to?: boolean) => {
    const next = to ?? !open.has(key);
    setOpen((o) => {
      const s = new Set(o);
      if (next) s.add(key);
      else s.delete(key);
      return s;
    });
    const n = tree.get(key);
    if (next && n && !n.loaded && tree.openable(key)) api.load(key);
  };

  const kids = (key: string) => tree.children(key).filter(api.passes);
  const expandable = (key: string) => tree.total(key) > 0 || (!tree.get(key)?.loaded && tree.openable(key) && (tree.get(key)?.level ?? 2) < 2);
  const tabKey = focusKey ?? sel ?? api.tree.concepts[0]!.key;

  const item = (key: string, level: number): ReactNode => {
    const n = tree.get(key);
    if (!n) return null;
    const isOpen = open.has(key);
    const can = expandable(key);
    const list = isOpen ? kids(key) : [];
    const total = tree.total(key);
    const concept = n.kind === "concept";
    return (
      <li
        key={key}
        role="treeitem"
        aria-level={level}
        aria-selected={key === sel}
        aria-expanded={can ? isOpen : undefined}
        data-key={key}
        tabIndex={key === tabKey ? 0 : -1}
        onFocus={(e) => {
          if (e.target === e.currentTarget) setFocusKey(key);
        }}
      >
        <div
          className={`orow${key === sel ? " sel" : ""}${concept ? " concept" : ""}`}
          onClick={(e) => {
            e.stopPropagation();
            setFocusKey(key);
            if (can && !isOpen) toggle(key, true);
            api.select(key);
          }}
        >
          <span
            className="tw"
            aria-hidden="true"
            onClick={(e) => {
              if (!can) return;
              e.stopPropagation();
              toggle(key);
            }}
          >
            {can ? (isOpen ? "▾" : "▸") : ""}
          </span>
          {!concept && <span className={`dot p-${api.prov(key)}`} aria-hidden="true" />}
          <span className="ol">{api.name(key)}</span>
          {total > 0 && <span className="oc">{count(total)}</span>}
        </div>
        {isOpen && list.length > 0 && (
          <ul role="group">
            {list.slice(0, ROWS).map((c) => item(c, level + 1))}
            {(list.length > ROWS || total > list.length) && n.kind !== "concept" && (
              <li role="none" className="ofine">
                {count(total - Math.min(ROWS, list.length))} more in the store
              </li>
            )}
          </ul>
        )}
      </li>
    );
  };

  const onKey = (e: KeyboardEvent<HTMLUListElement>) => {
    const items = [...(box.current?.querySelectorAll<HTMLElement>('[role="treeitem"]') ?? [])];
    const cur = (e.target as HTMLElement).closest<HTMLElement>('[role="treeitem"]');
    if (!cur) return;
    const i = items.indexOf(cur);
    const key = cur.dataset.key!;
    const go = (el: HTMLElement | undefined | null) => {
      if (!el) return;
      setFocusKey(el.dataset.key!);
      el.focus();
    };
    switch (e.key) {
      case "ArrowDown":
        go(items[i + 1]);
        break;
      case "ArrowUp":
        go(items[i - 1]);
        break;
      case "ArrowRight":
        if (cur.getAttribute("aria-expanded") === "false") toggle(key, true);
        else if (cur.getAttribute("aria-expanded") === "true") go(items[i + 1]);
        break;
      case "ArrowLeft":
        if (cur.getAttribute("aria-expanded") === "true") toggle(key, false);
        else go(cur.parentElement?.closest<HTMLElement>('[role="treeitem"]'));
        break;
      case "Home":
        go(items[0]);
        break;
      case "End":
        go(items[items.length - 1]);
        break;
      case "Enter":
      case " ":
        if (cur.getAttribute("aria-expanded") === "false") toggle(key, true);
        focusing.current = true;
        api.select(key);
        break;
      default:
        return;
    }
    e.preventDefault();
    e.stopPropagation();
  };

  return (
    <ul className="kg-outline" role="tree" aria-label="Outline of the map" ref={box} onKeyDown={onKey}>
      {api.tree.concepts.map((c) => item(c.key, 1))}
    </ul>
  );
}
