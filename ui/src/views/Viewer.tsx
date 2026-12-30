// The viewer (ATTACH-STEER-IMAGES.md §10.3, the approved mock ui-mock-3/attach.html): one picture over the page, an
// element of the page and not a window. ← and → go through the chat's pictures; Esc closes it and the focus goes back.
import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { Icon } from "../icons/Icon";
import { chatPictures, factWords, fetchPicture, viewer, type Shown } from "../render/Picture";
import { slot, useStore } from "../state/store";
import { visible } from "../text/visible";

/** Mounted once by the App. */
export function ViewerHost() {
  const at = useStore(viewer, (s) => s.at);
  return at && <Viewer at={at} />;
}

function close() {
  const { back } = viewer.getState();
  viewer.setState({ at: null, back: null });
  const to = back?.isConnected && back !== document.body ? back : document.querySelector('form[aria-label="Composer"] textarea');
  (to as HTMLElement | null)?.focus();
}

function Viewer({ at }: { at: Shown }) {
  const blocks = useStore(slot, (s) => s.blocks);
  const chat = chatPictures(blocks);
  const found = chat.findIndex((s) => s.picture === at.picture);
  const all = found < 0 ? [at] : chat;
  const i = Math.max(0, found);
  const { picture: p } = at;
  const [real, setReal] = useState(false);
  const [got, setGot] = useState<{ of: typeof p; src?: string; why?: string } | null>(null);
  const panel = useRef<HTMLElement>(null);

  useEffect(() => panel.current?.focus({ preventScroll: true }), []);
  useEffect(() => {
    let on = true;
    fetchPicture(p).then(
      (r) => on && setGot({ of: p, ...r }),
      () => on && setGot({ of: p, why: "Not connected. Close it and open it again when Haecceity is back." }),
    );
    return () => {
      on = false;
    };
  }, [p]);

  const go = (d: number) => {
    const next = all[i + d];
    if (!next) return;
    setReal(false);
    viewer.setState({ at: next });
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "ArrowLeft") go(-1);
    else if (e.key === "ArrowRight") go(1);
    else if (e.key === "Escape") {
      e.stopPropagation();
      close();
    } else if (e.key === "Tab") {
      // Modal: Tab stays inside.
      const stops = [...panel.current!.querySelectorAll<HTMLElement>("button:not(:disabled)")];
      const at = stops.indexOf(document.activeElement as HTMLElement);
      e.preventDefault();
      stops[(at < 0 && e.shiftKey ? stops.length - 1 : at + (e.shiftKey ? -1 : 1) + stops.length) % stops.length]?.focus();
    }
  };
  const name = visible(at.name);
  const now = got?.of === p ? got : null;
  return (
    <section ref={panel} className="att-viewer" role="dialog" aria-modal="true" aria-label={`Picture ${name}`} tabIndex={-1} onKeyDown={onKey}>
      <header className="band">
        <span className="att-name" title={visible(at.path ?? at.name)}>
          {name}
        </span>
        <span className="att-facts">{[factWords(p), p.unsent && "the model no longer has it"].filter(Boolean).join(" · ")}</span>
        <span className="grow" />
        {all.length > 1 && (
          <>
            <span className="att-2nd">
              {i + 1} of {all.length}
            </span>
            <button type="button" className="icon-btn icon-btn-sm" aria-label="Picture before" title="Before (←)" disabled={i === 0} onClick={() => go(-1)}>
              <Icon name="arrow-left" />
            </button>
            <button type="button" className="icon-btn icon-btn-sm att-next" aria-label="Next picture" title="Next (→)" disabled={i === all.length - 1} onClick={() => go(1)}>
              <Icon name="arrow-left" />
            </button>
          </>
        )}
        <button type="button" className="btn btn-ghost btn-sm" aria-pressed={real} onClick={() => setReal(!real)}>
          {real ? "Fit the window" : "Real size"}
        </button>
        <button type="button" className="icon-btn icon-btn-sm" aria-label="Close" title="Close (Esc)" onClick={close}>
          <Icon name="x" />
        </button>
      </header>
      <div className={real ? "att-look att-real" : "att-look"} onClick={(e) => e.target === e.currentTarget && close()}>
        {now?.src ? <img src={now.src} alt={name} decoding="async" /> : <p className="quiet">{now?.why ?? "Loading…"}</p>}
      </div>
    </section>
  );
}
