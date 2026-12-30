// The + of the composer (ATTACH-STEER-IMAGES.md §5.1; the approved mock): the menu, the field for a page's address,
// and the popover they share with the finder and a chip's card. It stands over the composer; Esc or a press outside
// closes it and the focus goes back where it came from. AT7w's snippet rows join the menu by the class `att-item`.
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { Icon } from "../icons/Icon";
import { attach, openPop } from "../state/attach";
import { addPage, SAY } from "./attach";
import { fitAbove } from "./Pickers";
import { Snippets } from "./Snippets";

/** `quiet`: it takes no focus and keeps out of the way of the keys (a chip's card). */
export function AttPop({ label, role = "dialog", className = "", quiet = false, onKeyDown, children }: { label: string; role?: string; className?: string; quiet?: boolean; onKeyDown?: (e: KeyboardEvent<HTMLDivElement>) => void; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => fitAbove(box.current), []);
  useEffect(() => {
    const node = box.current!;
    const form = node.closest("form")!;
    if (!quiet) node.querySelector<HTMLElement>("input, .att-item:not(:disabled)")?.focus({ preventScroll: true });
    // The + and the chips open and close it by themselves.
    const own = (to: Node) => node.contains(to) || !!(to as Element).closest?.(".att-plus, .att-open");
    const outside = (e: PointerEvent) => !own(e.target as Node) && openPop(null);
    const left = (e: FocusEvent) => e.relatedTarget && !own(e.relatedTarget as Node) && openPop(null);
    // Before the editor hears it: there Esc stops the turn.
    const escape = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      if (!quiet) (form.querySelector<HTMLElement>(".att-plus") ?? form.querySelector("textarea"))?.focus();
      openPop(null);
    };
    document.addEventListener("pointerdown", outside);
    document.addEventListener("keydown", escape, true);
    node.addEventListener("focusout", left);
    return () => {
      document.removeEventListener("pointerdown", outside);
      document.removeEventListener("keydown", escape, true);
      node.removeEventListener("focusout", left);
    };
  }, [quiet]);
  return (
    <div ref={box} className={`popover att-pop ${className}`} role={role} aria-label={label} onKeyDown={onKeyDown}>
      {children}
    </div>
  );
}

export const BackToMenu = () => (
  <button type="button" className="att-back" aria-label="Back to the menu" title="Back" onClick={() => openPop({ kind: "menu" })}>
    <Icon name="chevron-left" />
  </button>
);

/** ↑ ↓ Home End between the rows that can be chosen. */
function moveInMenu(e: KeyboardEvent<HTMLDivElement>) {
  const rows = [...e.currentTarget.querySelectorAll<HTMLElement>(".att-item:not(:disabled)")];
  const at = rows.indexOf(document.activeElement as HTMLElement);
  const to = { ArrowDown: at + 1, ArrowUp: at < 0 ? -1 : at - 1, Home: 0, End: rows.length - 1 }[e.key];
  if (to === undefined || !rows.length) return;
  e.preventDefault();
  rows[(to + rows.length) % rows.length]!.focus();
}

/** `most`: set when the message is full, the number it holds. `pickImages` opens the computer's own window. */
export function PlusMenu({ most, pickImages }: { most: number | null; pickImages: () => void }) {
  const rows: [string, string, () => void][] = [
    ["Files", SAY.files, () => openPop({ kind: "find", only: "all", q: "" })],
    ["Folder", SAY.folder, () => openPop({ kind: "find", only: "folder", q: "" })],
    ["Images", SAY.images, pickImages],
    ["URL", SAY.url, () => openPop({ kind: "url" })],
  ];
  return (
    <AttPop label={SAY.plus} role="menu" onKeyDown={moveInMenu}>
      <div className="popover-scroll">
        <div className="menu-label" role="presentation">
          Attach
        </div>
        {most !== null && <p className="att-why">{SAY.most(most)}</p>}
        {rows.map(([word, line, run]) => (
          <button key={word} type="button" role="menuitem" className="att-item" disabled={most !== null} onClick={run}>
            <b>{word}</b>
            <span>{line}</span>
          </button>
        ))}
        <Snippets />
      </div>
    </AttPop>
  );
}

export function UrlField({ done }: { done: () => void }) {
  const [address, setAddress] = useState("");
  const [why, setWhy] = useState<string | null>(null);
  const [asking, setAsking] = useState(false);
  const go = async () => {
    if (asking) return;
    setAsking(true);
    const refused = await addPage(address);
    setAsking(false);
    if (refused) setWhy(refused);
    // Closed meanwhile: the focus is where the person put it.
    else if (attach.getState().pop?.kind === "url") done();
  };
  return (
    <AttPop label="Attach a page">
      <div className="att-url">
        <BackToMenu />
        <input
          className="field"
          value={address}
          placeholder="Paste an address"
          aria-label="Address of the page"
          aria-invalid={why ? true : undefined}
          aria-describedby={why ? "att-url-why" : undefined}
          spellCheck={false}
          autoComplete="off"
          onChange={(e) => {
            setAddress(e.target.value);
            setWhy(null);
          }}
          onKeyDown={(e) => {
            if (e.key !== "Enter" || e.nativeEvent.isComposing) return;
            e.preventDefault(); // the composer is a form: Enter here must not send the message
            void go();
          }}
        />
        <button type="button" className="btn btn-primary" aria-busy={asking || undefined} onClick={() => void go()}>
          Attach
        </button>
      </div>
      {why && (
        <p className="att-why" id="att-url-why" role="alert">
          {why}
        </p>
      )}
    </AttPop>
  );
}
