// The questions of the terminals (TERMINAL-PANE.md §6.6): the first one in this browser, where to start, closing one
// that is busy, opening a link a program printed. One at a time; Esc and a click beside it are the safe answer.
import "../pages/chats.css";
import { useEffect, useRef, type KeyboardEvent, type ReactNode } from "react";
import { useStore } from "../state/store";
import { visible } from "../text/visible";
import { SendSheet } from "./send";
import { close, dropSheet, markSeen, start, terminals, type TermSheet } from "./state";
import { fill, W } from "./words";

/** Mounted once by the App. */
export function TermSheetHost() {
  const sheet = useStore(terminals, (s) => s.sheet);
  const folder = useStore(terminals, (s) => s.info?.folder);
  return sheet && <Ask key={sheet.kind} s={sheet} folder={folder ?? ""} />;
}

function Ask({ s, folder }: { s: TermSheet; folder: string }) {
  switch (s.kind) {
    case "first":
      return (
        <Frame title={W.firstTitle} no={W.notNow} actions={<Yes word={W.open} run={() => (markSeen(), void start({ at: s.at }))} />}>
          {W.first.map((p) => (
            <Line key={p}>{fill(p, { folder: visible(folder) })}</Line>
          ))}
        </Frame>
      );
    case "folder":
      return (
        <Frame
          title={fill(W.gitTitle, { names: s.names.map(visible).join(", ") })}
          no={W.cancel}
          actions={
            <>
              <Yes word={W.here} kind="secondary" run={() => void start({ folder: "project", at: s.at })} />
              <Yes word={W.home} run={() => void start({ folder: "home", at: s.at })} />
            </>
          }
        >
          <Line>{W.gitWhy}</Line>
        </Frame>
      );
    case "close":
      return (
        <Frame title={W.busyTitle} no={W.keep} actions={<Yes word={W.closeIt} kind="danger" run={() => void close(s.key, true)} />}>
          <Line>{W.busyWhy}</Line>
        </Frame>
      );
    case "link":
      return (
        <Frame title={W.linkTitle} no={W.cancel} actions={<Yes word={W.openIt} run={() => (dropSheet(), void window.open(s.url, "_blank", "noopener,noreferrer"))} />}>
          <pre className="ask-cmd">{visible(s.url)}</pre>
        </Frame>
      );
    case "send":
      return <SendSheet {...s} />;
  }
}

export const Line = ({ children }: { children: ReactNode }) => <p className="ask-ctx">{children}</p>;
export const Yes = ({ word, run, kind = "primary" }: { word: string; run: () => void; kind?: string }) => (
  <button type="button" className={`btn btn-${kind}`} onClick={run}>
    {word}
  </button>
);

export function Frame({ title, no, actions, children }: { title: string; no: string; actions: ReactNode; children: ReactNode }) {
  const panel = useRef<HTMLElement>(null);
  useEffect(() => panel.current?.querySelector("h2")?.focus({ preventScroll: true }), []);
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      e.stopPropagation();
      dropSheet();
    } else if (e.key === "Tab") {
      const stops = [...panel.current!.querySelectorAll<HTMLElement>("button, pre[tabindex]")];
      const at = stops.indexOf(document.activeElement as HTMLElement);
      e.preventDefault();
      stops[(at + (e.shiftKey ? (at < 0 ? 0 : -1) : 1) + stops.length) % stops.length]!.focus();
    }
  };
  return (
    <div className="ch-sheet" onMouseDown={(e) => e.target === e.currentTarget && dropSheet()} onKeyDown={onKey}>
      <section ref={panel} className="ch-dlg tm-dlg" role="dialog" aria-modal="true" aria-labelledby="tm-dlg-h">
        <h2 id="tm-dlg-h" className="ch-dlg-h" tabIndex={-1}>
          {title}
        </h2>
        {children}
        <div className="ch-dlg-a">
          <button type="button" className="btn btn-ghost" onClick={dropSheet}>
            {no}
          </button>
          <span className="grow" />
          {actions}
        </div>
      </section>
    </div>
  );
}
