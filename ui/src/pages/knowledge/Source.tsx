// Open lines (UI-DESIGN-2 §9.4): a read-only view over the canvas of the lines a node's evidence names, from
// `/knowledge show` (at most 200, scrubbed by the engine, refused outside what the map reads). The cited line first,
// line numbers beside; Esc or Close returns to the map. The lines are file text: each passes `visibleLines`.
import { useEffect, useRef } from "react";
import { visible, visibleLines } from "../../text/visible";
import type { Shown } from "./data";

export function Source({ title, shown, error, onClose }: { title: string; shown: Shown | null; error: string | null; onClose: () => void }) {
  const close = useRef<HTMLButtonElement>(null);
  useEffect(() => close.current?.focus(), []);
  return (
    <div className="srcview" role="dialog" aria-label={`Source lines, ${visible(title)}`}>
      <div className="bar">
        <span className="t">{visible(title)}</span>
        <span className="muted">read-only</span>
        <button type="button" ref={close} className="btn btn-ghost btn-sm" onClick={onClose}>
          Close <kbd>Esc</kbd>
        </button>
      </div>
      {error ? (
        <p className="src-note" role="alert">
          {visible(error)}
        </p>
      ) : !shown ? (
        <p className="src-note">Reading the lines…</p>
      ) : (
        <pre tabIndex={0} aria-label="Lines">
          {shown.lines.map((l) => (
            <span key={l.n} className="l">
              <i aria-hidden="true">{l.n}</i>
              {visibleLines(l.text)}
              {"\n"}
            </span>
          ))}
          {shown.truncated && <span className="l cut">… cut at 200 lines</span>}
        </pre>
      )}
    </div>
  );
}
