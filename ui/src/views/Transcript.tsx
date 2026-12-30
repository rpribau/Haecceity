// The conversation column, as turns (UI-DESIGN-2 §6.2). Long sessions: only the newest WINDOW blocks are drawn, with
// a button for earlier ones, and every block has `content-visibility: auto`, so a 5,000-message session opens fast. It
// follows new text while the reader is at the bottom and offers "Jump to latest" when they scrolled up. An open ask
// sits at its waiting call; one with no call in the transcript sits at the live end.
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { PermissionRequest, Todo } from "../gen";
import { Icon } from "../icons/Icon";
import { Blocks, TurnNumbers } from "../render/Blocks";
import { openSheet } from "../dialogs/ChatSheets";
import { turnNumbers, W } from "../pages/knowledge/chats";
import { AsksContext, type Asks } from "../render/ToolRow";
import { toolIds } from "../render/turns";
import { pages } from "../state/dialogs";
import { emptyChat, type Block } from "../state/slot";
import { useStore } from "../state/store";
import { slot } from "../state/store";
import { HoldCard, WentLine } from "../render/Rewind";
import { CardQuestion } from "../dialogs/Cards";
import type { CardProposed, Echo } from "../state/slot";
import { controller } from "../start";
import { home, learnHome } from "../state/home";
import { places } from "../state/places";
import { EmptyHome, GoneBanner } from "./ChatPlace";
import { AskSlot } from "./places";

export const WINDOW = 200;
/** WebKit draws what scrolls in tiles 512 px high and cuts the last one to the height of the content: text that grows by a
 * line needs new surfaces at every line, over 100 a second and hundreds of MB. So while the page follows a streamed
 * answer that height goes up in whole tiles, and the page stays at the end of the text, above what is empty. */
const STEP = 512;

export interface TranscriptProps {
  blocks: Block[];
  /** The slot's open asks (`SlotState.pending`). */
  pending?: PermissionRequest[];
  /** The slot's todo list: the last turn's Steps line. */
  todos?: Todo[];
  /** Steers the engine has not taken yet (`SlotState.steering`): under the last turn. */
  steering?: Echo[];
  /** The connection is down: the asks' buttons wait. */
  offline?: boolean;
  /** TKL: the proposer's open card question (`SlotState.card`), at the live end while no turn runs. */
  card?: CardProposed | null;
  empty?: ReactNode;
  /** CH5: a chat is open here, so its turns take Save a note (on a turn, and on a selection of a prompt or answer). */
  notes?: boolean;
}

export function Transcript({ blocks, pending = [], todos = [], steering, offline = false, card = null, empty, notes = false }: TranscriptProps) {
  const numbers = useMemo(() => (notes ? turnNumbers(blocks) : new Map<string, number>()), [blocks, notes]);
  const [sel, setSel] = useState<{ text: string; turn: number } | null>(null);
  useEffect(() => {
    if (!notes) return;
    const on = () => {
      const s = getSelection();
      const text = s && !s.isCollapsed ? s.toString().trim() : "";
      const node = s?.anchorNode ?? null;
      const el = node ? (node.nodeType === 1 ? (node as Element) : node.parentElement) : null;
      // Only a prompt or an answer, never a tool's output (the rule of [A14], kept for notes too).
      const said = el?.closest(".request, .msg-assistant");
      const turn = Number(said?.closest("article.turn")?.getAttribute("data-turn") ?? "");
      // The request's heading starts with a visually hidden "You: " for screen readers: not the person's words.
      const words = text.replace(/^You:\s*/, "");
      setSel(words && said && main.current?.contains(said) && turn > 0 ? { text: words, turn } : null);
    };
    document.addEventListener("selectionchange", on);
    return () => document.removeEventListener("selectionchange", on);
  }, [notes]);
  const [shown, setShown] = useState(WINDOW);
  const went = useStore(slot, (s) => (notes ? s.went : null));
  const hold = useStore(slot, (s) => (notes ? s.hold : null));
  const session = useStore(slot, (s) => s.sessionId);
  const mine = useStore(pages, (s) => s.mine);
  // Which ask was about which call: kept after the ask closes, so a call this window answered says "by you".
  const askOf = useRef(new Map<string, string>());
  for (const r of pending) if (r.tool_call_id) askOf.current.set(r.tool_call_id, r.id);
  const asks = useMemo<Asks>(() => {
    const ids = askOf.current;
    return { pending, offline, byYou: (call) => mine.includes(ids.get(call) ?? "") };
  }, [pending, offline, mine]);
  const calls = useMemo(() => toolIds(blocks), [blocks]);
  const loose = pending.filter((r) => !r.tool_call_id || !calls.has(r.tool_call_id));
  const noFolder = useStore(places, (s) => s.noFolder);
  // The asks of a chat with no folder write its paths with `~`, so the page asks once what `~` is.
  useEffect(() => {
    if (noFolder && !offline && session && controller && home.getState().path === null) void learnHome(controller).catch(() => {});
  }, [noFolder, offline, session]);
  const main = useRef<HTMLElement>(null);
  const atBottom = useRef(true);
  const [away, setAway] = useState(false);
  const start = Math.max(0, blocks.length - shown);
  const last = blocks.at(-1);
  const writing = useRef(false);
  writing.current = last?.kind === "assistant" && last.streaming;

  const steps = useRef(0);
  const spacer = useRef<HTMLDivElement>(null);
  /** Where the page was when last looked at or set: what moved it since is the reader (T137-001). */
  const seen = useRef(0);
  // By the direction of the move, never by the distance: the text's own growth moves the end and not the page. Upward
  // leaves, by however little; only a move down to the end comes back. At the very end counts however it got there.
  const look = () => {
    const el = main.current;
    if (!el) return;
    const end = steps.current ? (el.firstElementChild as HTMLElement).offsetHeight : el.scrollHeight;
    const moved = el.scrollTop - seen.current;
    seen.current = el.scrollTop;
    const off = end - el.scrollTop - el.clientHeight;
    if (off <= 1) atBottom.current = true;
    else if (moved < 0) atBottom.current = false;
    else if (moved > 0 && off < 40) atBottom.current = true;
    setAway(!atBottom.current);
  };
  const follow = () => {
    // First: the reader's scroll may not have reached its event yet, and setting the position below would undo it.
    look();
    const el = main.current;
    const column = el?.firstElementChild as HTMLElement | null | undefined;
    if (!el || !column) return;
    const height = column.offsetHeight;
    const next = writing.current && atBottom.current && height > el.clientHeight ? Math.ceil(height / STEP) * STEP : 0;
    if (next !== steps.current) {
      steps.current = next;
      // Its own height, not a variable on the transcript: every element of the chat would take that one again.
      spacer.current!.style.height = `${next}px`;
    }
    if (atBottom.current) el.scrollTop = next ? height - el.clientHeight : el.scrollHeight;
    seen.current = el.scrollTop;
  };
  useLayoutEffect(follow, [blocks, steering, went, hold]);

  // Blocks are drawn at a 48 px placeholder height first (`content-visibility`), so a turn that lands in one frame
  // grows after the layout effect above: keep following while the reader is at the bottom (UI7v found bug 1).
  useEffect(() => {
    const el = main.current;
    const column = el?.firstElementChild;
    if (!el || !column || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      follow();
    });
    observer.observe(column);
    observer.observe(el); // a lower window or a growing draft moves the end too (T137-002)
    return () => observer.disconnect();
  }, []);

  const onScroll = () => {
    look();
    if (steps.current) follow(); // not into what is empty; and it goes when the reader leaves the end
  };

  return (
    <>
      <GoneBanner />
      <main className={away ? "transcript" : "transcript following"} aria-label="Transcript" ref={main} onScroll={onScroll}>
        {/* A log (UI-DESIGN-2 §8) that does not speak while it streams: the shell's one polite region says when the turn
            ends, the mode changes or an ask waits (UID-W7). */}
        <div className="column" role="log" aria-label="Turns" aria-live="off">
          {emptyChat(blocks) && (noFolder && !offline ? <EmptyHome /> : empty)}
          {start > 0 && (
            <button type="button" className="show-earlier btn btn-ghost btn-sm" onClick={() => setShown((n) => n + WINDOW)}>
              Show {Math.min(WINDOW, start)} earlier ({start} not shown)
            </button>
          )}
          <AsksContext.Provider value={asks}>
            <TurnNumbers.Provider value={numbers}>
              <Blocks blocks={start > 0 ? blocks.slice(start) : blocks} steps={todos} steering={steering} />
            </TurnNumbers.Provider>
          </AsksContext.Provider>
          {went && <WentLine key={blocks.at(-1)?.id ?? ""} went={went} session={session} />}
          {hold && <HoldCard hold={hold} session={session} />}
          {loose.map((r) => (
            <div key={r.id} className="work">
              <AskSlot request={r} index={pending.indexOf(r)} total={pending.length} before="" offline={offline} />
            </div>
          ))}
          {card && !pending.length && (
            <div className="work">
              <CardQuestion key={card.request_id} ask={card} offline={offline} />
            </div>
          )}
          {sel && (
            <div className="ch-selbar" role="toolbar" aria-label={W.selection}>
              <button type="button" className="btn btn-primary btn-sm" onMouseDown={(e) => e.preventDefault()} onClick={() => openSheet({ kind: "note", turn: sel.turn, prefill: sel.text })}>
                {W.saveNote} from turn {sel.turn}
              </button>
            </div>
          )}
        </div>
        <div className="transcript-steps" ref={spacer} aria-hidden="true" />
        {away && (
          <button
            type="button"
            className="jump-latest"
            aria-label="Jump to latest"
            title="Jump to latest"
            onClick={() => {
              seen.current = main.current?.scrollTop ?? 0;
              atBottom.current = true;
              setAway(false);
              follow();
            }}
          >
            <Icon name="arrow-down" />
          </button>
        )}
      </main>
    </>
  );
}
