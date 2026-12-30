// Pictures in the chat (ATTACH-STEER-IMAGES.md §10.3, R8, `[A7]`; the approved mock ui-mock-3/attach.html): what a
// `read` looked at, in view when its rows fold (P2), and what the person attached. An <img> with a `data:` address of
// one of four raster kinds, its bytes asked from the host (`blob/get`) when it comes into view; never another origin,
// never an address from the wire. The page budgets decoded pixels: the pictures least recently seen go back to a box
// of the same shape. Names are hostile text: drawn as text, through `visible`.
import { createContext, useContext, useEffect, useRef, useState } from "react";
import type { Attached, Picture } from "../gen";
import { Icon } from "../icons/Icon";
import type { Block, ToolBlock } from "../state/slot";
import { connection, createStore, slot, useStore } from "../state/store";
import { controller } from "../start";
import { visible } from "../text/visible";
import { blobGet, RpcError } from "../wire/client";

/** Every word a person reads about a picture or a sent attachment (AT0's words, as approved). */
export const PIC = {
  gone: "The picture’s file is gone",
  kind: "This picture cannot be drawn here",
  huge: "too large to draw here: open it",
  open: "open it to look",
  unsent: "The model no longer has this picture. Attach it again if it still matters.",
  unsentMany: (n: number) => `The model no longer has the first ${n === 1 ? "one" : n}.`,
  older: (n: number) => `The model keeps the newest ${NEWEST} pictures of a chat; the first ${n === 1 ? "one" : n} it no longer has.`,
  blind: (n: number) => `The model cannot see pictures: it got ${n === 1 ? "its name" : "their names"} only.`,
  refused: (name: string, why: string) => `${name} was not attached: ${why}`,
  late: "The turn had just ended, so this went as your next message.",
} as const;

/** The pictures a request carries at most (`hae-core/src/blobs.rs`, `MAX_SENT`). */
const NEWEST = 20;
/** Decoded pixels in the chat's view (`[A7]`): 4 bytes each, so 192 MB. */
export const MAX_PIXELS = 48_000_000;
const RASTER = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/** The address of a picture: one of the four raster kinds, or none. */
export function pictureSrc(mediaType: string, base64: string): string | null {
  return RASTER.includes(mediaType) ? `data:${mediaType};base64,${base64}` : null;
}

export interface Shown {
  picture: Picture;
  name: string;
  path?: string | null;
}

/** The picture a call's result holds (`metadata.image`), with the name of its file. */
export function pictureOf(t: ToolBlock): Shown | null {
  const meta = t.metadata as { image?: unknown } | null | undefined;
  const image = meta?.image as Picture | null | undefined;
  if (!image || typeof image !== "object" || typeof image.media_type !== "string" || (typeof image.sha256 !== "string" && typeof image.data !== "string")) return null;
  const path = t.title ?? t.name;
  return { picture: image, name: path.split("/").pop() || path, path };
}

const sentPictures = (list: Attached[] = []): Shown[] => list.flatMap((a) => (a.picture && !a.refused ? [{ picture: a.picture, name: a.name, path: a.path }] : []));

/** Every picture of the chat, in order: what the viewer goes through. */
export function chatPictures(blocks: Block[]): Shown[] {
  return blocks.flatMap((b) => {
    if (b.kind === "user" || b.kind === "steer") return sentPictures(b.attachments);
    return (b.kind === "tool" && pictureOf(b)) || [];
  });
}

/** Pictures past the newest 20: no request carries them, though nothing marks them. */
export const OlderPictures = createContext<ReadonlySet<Picture>>(new Set());
export function olderPictures(blocks: Block[]): Picture[] {
  return chatPictures(blocks).map((s) => s.picture).filter((p) => !p.unsent).slice(0, -NEWEST);
}

const side = (v: unknown) => (typeof v === "number" && Number.isFinite(v) && v > 0 ? v : 0);
/** Its decoded pixels; 0 when the record does not say. */
const pixels = (p: Picture) => side(p.width) * side(p.height);
/** Decimal, as the engine's refusals and a person's own file window say it. */
export const sizeWords = (n: number) => (n < 1000 ? `${n} B` : n < 1_000_000 ? `${Math.ceil(n / 1000)} KB` : `${(n / 1e6).toFixed(1)} MB`);
/** `1,280 × 720 · 188 KB`. */
export function factWords(p: Picture): string {
  const at = pixels(p) ? `${p.width.toLocaleString("en-US")} × ${p.height.toLocaleString("en-US")}` : null;
  return [at, side(p.bytes) ? sizeWords(p.bytes) : null].filter(Boolean).join(" · ");
}

/** The picture's address, or why there is none. It throws when asking again later may help (no connection). */
export async function fetchPicture(p: Picture): Promise<{ src: string } | { why: string }> {
  let { media_type, data } = p;
  if (!data) {
    if (!controller?.client) throw new Error("not connected");
    try {
      // The kind the host sniffed now, never the stored one.
      ({ media_type, data } = await blobGet(controller.client, { slot: slot.getState().slot, sha256: p.sha256 }));
    } catch (e) {
      if (e instanceof RpcError && e.code === NO_PICTURE) return { why: PIC.gone };
      throw e;
    }
  }
  const src = pictureSrc(media_type, data!);
  return src ? { src } : { why: PIC.kind };
}
/** `INVALID_PARAMS`: no such picture in this chat (`hae-host/src/attach.rs`). */
const NO_PICTURE = -32602;

// ── The budget: who is drawn, the least recently seen first ──
interface Drawn {
  pixels: number;
  seen: boolean;
  drop: () => void;
}
const drawn = new Map<object, Drawn>();
export const drawnPixels = () => [...drawn.values()].reduce((n, d) => n + d.pixels, 0);

/** `me` is in view and takes its pixels; others give theirs back: those out of view first, the longest gone first. */
function draw(me: object, entry: Drawn): void {
  drawn.delete(me);
  drawn.set(me, entry);
  while (drawnPixels() > MAX_PIXELS) {
    const others = [...drawn].filter(([k]) => k !== me);
    const last = others.find(([, d]) => !d.seen) ?? others[0];
    if (!last) return;
    drawn.delete(last[0]);
    last[1].drop();
  }
}
function leave(me: object): void {
  const d = drawn.get(me);
  if (!d) return;
  drawn.delete(me);
  drawn.set(me, { ...d, seen: false });
}

// ── The viewer's door (views/Viewer.tsx) ──
export const viewer = createStore<{ at: Shown | null; back: Element | null }>({ at: null, back: null });
/** Opens `at` over the page. One that is not in the chat (a chip with its own bytes in `picture.data`) is alone there. */
export const openViewer = (at: Shown) => viewer.setState({ at, back: document.activeElement });

/** One picture at its place: a box of its shape until it is seen, so nothing moves when it comes. */
export function PictureView({ shown }: { shown: Shown }) {
  const { picture: p } = shown;
  const ready = useStore(connection, (s) => s.status === "ready");
  const button = useRef<HTMLButtonElement>(null);
  const [me] = useState(() => ({}));
  const [near, setNear] = useState(false);
  const [src, setSrc] = useState<string | null>(null);
  const [why, setWhy] = useState<string | null>(null);
  /** It gave its pixels back while in view: it waits to be seen again. */
  const [rests, setRests] = useState(false);
  const size = pixels(p);
  const [tooLarge, setTooLarge] = useState(!size || size > MAX_PIXELS);

  useEffect(() => {
    const el = button.current;
    if (!el) return;
    if (size) {
      el.style.setProperty("--w", `${p.width}px`);
      el.style.setProperty("--shape", String(p.width / p.height));
    }
    if (typeof IntersectionObserver === "undefined") return setNear(true);
    const eye = new IntersectionObserver((seen) => setNear(seen.at(-1)!.isIntersecting), { root: el.closest(".transcript"), rootMargin: "200px 0px" });
    eye.observe(el);
    return () => eye.disconnect();
  }, [p, size]);

  const entry = (n: number): Drawn => ({
    pixels: n,
    seen: true,
    drop: () => {
      setSrc(null);
      setRests(true);
    },
  });
  useEffect(() => {
    if (!near) {
      setRests(false);
      return leave(me);
    }
    if (src) return void draw(me, { ...(drawn.get(me) ?? entry(size)), seen: true });
    if (rests || why || tooLarge || (!ready && !p.data)) return;
    let on = true;
    draw(me, entry(size));
    fetchPicture(p).then(
      (r) => {
        if (!on) return;
        if ("src" in r) setSrc(r.src);
        else setWhy(r.why);
      },
      () => on && drawn.delete(me),
    );
    return () => {
      on = false;
      drawn.delete(me);
    };
  }, [near, ready, src, rests, why, tooLarge, p]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => () => void drawn.delete(me), [me]);

  const name = visible(shown.name);
  const facts = factWords(p);
  const words = why ?? (tooLarge ? (size ? PIC.huge : PIC.open) : null);
  const box = (
    <span className={words ? "att-box att-words" : "att-box"}>
      <span className="att-name">{name}</span>
      <span>{facts}</span>
      {words && <span>{words}</span>}
    </span>
  );
  if (why) return <div className="att-pic att-plain">{box}</div>;
  return (
    <button ref={button} type="button" className={words ? "att-pic att-plain" : "att-pic"} title={name} aria-label={`Open ${name}, ${facts}`} onClick={() => openViewer(shown)}>
      {src ? (
        <img
          src={src}
          alt={name}
          decoding="async"
          onLoad={(e) => {
            // What the browser decoded, should the record be wrong about it.
            const real = e.currentTarget.naturalWidth * e.currentTarget.naturalHeight;
            if (real <= size) return;
            if (real > MAX_PIXELS) (drawn.delete(me), setSrc(null), setTooLarge(true));
            else draw(me, entry(real));
          }}
          onError={() => (drawn.delete(me), setSrc(null), setWhy(PIC.kind))}
        />
      ) : (
        box
      )}
    </button>
  );
}

/** Pictures in a row. `one`: under the call that read it; `many`: under a folded run; `said`: in the person's message. */
export function Pictures({ list, how, caption }: { list: Shown[]; how: "one" | "many" | "said"; caption?: string }) {
  const older = useContext(OlderPictures);
  const [all, setAll] = useState(false);
  if (!list.length) return null;
  const shown = all || how === "said" || list.length <= 7 ? list : list.slice(-6);
  const pruned = list.filter((s) => s.picture.unsent).length;
  const past = list.filter((s) => older.has(s.picture)).length;
  const lost = pruned + past;
  const note = caption ?? (!lost ? null : list.length === 1 ? PIC.unsent : past ? PIC.older(lost) : PIC.unsentMany(lost));
  return (
    <div className="att-pics" data-at={how}>
      {shown.length < list.length && (
        <button type="button" className="att-more" onClick={() => setAll(true)}>
          {list.length - shown.length} earlier
        </button>
      )}
      {shown.map((s, i) => (
        <PictureView key={`${list.length - shown.length + i} ${s.picture.sha256}`} shown={s} />
      ))}
      {note && <p className="att-pic-cap">{note}</p>}
    </div>
  );
}

/** What a sent thing says after its name: how much of it went, or its size; a page with a title says its host. */
function second(a: Attached): string {
  // A server's resource says whose it is (MP2).
  const server = /^mcp:([^:]+):/.exec(a.url ?? "")?.[1];
  let host = "";
  try {
    host = a.kind === "url" && a.url ? new URL(a.url).hostname : "";
  } catch {
    // the engine hides an address it does not show
  }
  return [host !== a.name && host, a.note ?? (a.kind !== "url" && a.bytes ? sizeWords(a.bytes) : ""), server && `from ${server}`].filter(Boolean).join(" · ");
}

/** What went with a message: its words, then its pictures; then what did not go, and why; a page still on its way. */
export function SentWith({ attachments = [], resolving = false }: { attachments?: Attached[]; resolving?: boolean }) {
  const went = attachments.filter((a) => !a.refused);
  const pictures = sentPictures(attachments);
  const rest = went.filter((a) => !a.picture);
  const blind = went.some((a) => a.picture && a.note?.startsWith("not sent"));
  return (
    <>
      {rest.length > 0 && (
        <ul className="att-sent" aria-label="Attached">
          {rest.map((a, i) => (
            <li key={i}>
              <span className={a.kind === "url" ? undefined : "att-name"} title={visible(a.url ?? a.path ?? a.name)}>
                {visible(a.path ?? a.name)}
              </span>
              <span>{visible(second(a))}</span>
            </li>
          ))}
        </ul>
      )}
      <Pictures list={pictures} how="said" caption={blind ? PIC.blind(pictures.length) : undefined} />
      {attachments.map((a, i) =>
        a.refused ? (
          <p key={i} className="att-sent-no">
            {PIC.refused(visible(a.name), visible(a.refused))}
          </p>
        ) : null,
      )}
      {resolving && rest.some((a) => a.kind === "url") && (
        <div className="work att-fetching">
          {rest.map((a, i) =>
            a.kind === "url" ? (
              <div key={i} className="act">
                <span className="verb">Fetching</span>
                <span className="obj">{visible(a.name)}</span>
                <span className="res">
                  <Icon name="loader-circle" className="icon-sm spin" />
                  <span className="tool-state">running</span>
                </span>
              </div>
            ) : null,
          )}
        </div>
      )}
    </>
  );
}
