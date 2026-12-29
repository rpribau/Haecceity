// The messages that wait for the running turn, over the composer (V0.3.2-PART-B.md §4.1; the approved mock
// ui-mock-3/partb.html, `next-*`, as planned): Edit turns a row into a field in its place, Remove takes it out. A row
// changes on the host's notice, never on the click; what was typed too late goes back into the composer.
import { useEffect, useRef } from "react";
import { Icon } from "../icons/Icon";
import { controller } from "../start";
import { errorText, toast, tooBig } from "../state/app";
import { dropNote, attach, note } from "../state/attach";
import { changeOf, changing, dropChange, openChange, patchChange, type Change } from "../state/queue";
import type { Echo, SlotState } from "../state/slot";
import { useStore } from "../state/store";
import { visible } from "../text/visible";
import { RpcError, TOO_BIG } from "../wire/client";

const SAY = {
  late: "it had already started: Stop ends it",
  gone: "it was removed in another window",
  empty: "an empty text is refused: remove it instead",
};

/** The next message goes: what was said about an earlier one is old. */
export const forgetLate = () => attach.getState().notes.filter((n) => n.text === SAY.late || n.text === SAY.gone).forEach(dropNote);

async function ask(c: Change): Promise<void> {
  const { slot, seq, text } = c;
  try {
    if (!controller) return;
    await controller.changeQueued(seq, text);
  } catch (error) {
    if (error instanceof RpcError && (error.data as { reason?: unknown } | null | undefined)?.reason === "started") {
      // The engine's own word may have come first: another window removed it.
      if (!changeOf(slot, seq)?.late) patchChange(slot, seq, { late: "started" });
      return;
    }
    if (text === null) dropChange(slot, seq);
    else patchChange(slot, seq, { sent: false });
    toast(errorText(error), "error");
  }
}

/** `may`: this window may change the queue; `ready`: the connection is up. `giveBack` puts text in the composer. */
export function Queue({ slot, may, ready, giveBack, toEditor }: { slot: SlotState; may: boolean; ready: boolean; giveBack: (text: string) => void; toEditor: () => void }) {
  const { list } = useStore(changing, (s) => s);
  const box = useRef<HTMLOListElement>(null);
  /** A row this window removed held the focus. */
  const removed = useRef(false);
  useEffect(() => {
    for (const c of list) {
      if (c.slot !== slot.slot) continue;
      const late = c.late ?? (slot.waiting.some((q) => q.seq === c.seq) ? null : "started");
      if (!late) continue;
      dropChange(c.slot, c.seq);
      const typed = c.text !== null && (c.sent || c.text !== c.was) && !!c.text.trim();
      if (typed) giveBack(c.text!);
      else if (document.activeElement === document.body) toEditor();
      if (late !== "lost" && (typed || c.text === null)) note({ text: late === "started" ? SAY.late : SAY.gone });
    }
  }, [list, slot.waiting, slot.slot]);
  useEffect(() => {
    if (!removed.current || document.activeElement !== document.body) return;
    removed.current = false;
    const next = box.current?.querySelector<HTMLElement>("[data-act=edit]");
    if (next) next.focus();
    else toEditor();
  }, [slot.waiting]);
  if (!slot.waiting.length) return null;
  return (
    <ol className="next" aria-label="Queued prompts" ref={box}>
      {slot.waiting.map((q) => (
        <Row
          key={q.seq}
          q={q}
          change={list.find((c) => c.slot === slot.slot && c.seq === q.seq)}
          slot={slot.slot}
          may={may && !q.steer}
          ready={ready}
          onRemove={() => (removed.current = true)}
        />
      ))}
    </ol>
  );
}

function Row({ q, change, slot, may, ready, onRemove }: { q: Echo; change?: Change; slot: string; may: boolean; ready: boolean; onRemove: () => void }) {
  const edit = useRef<HTMLButtonElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const editing = !!change && change.text !== null;
  const was = useRef(false);
  useEffect(() => {
    if (editing) {
      const end = field.current!.value.length;
      field.current!.focus();
      field.current!.setSelectionRange(end, end);
    } else if (was.current && document.activeElement === document.body) edit.current?.focus();
    was.current = editing;
  }, [editing]);
  const text = visible(q.text).slice(0, 200);
  const short = text.slice(0, 60);
  const things = q.attachments ?? [];
  if (!editing) {
    const remove = () => {
      if (change) return;
      const c: Change = { slot, seq: q.seq, text: null, was: q.text, sent: true };
      onRemove();
      openChange(c);
      void ask(c);
    };
    return (
      <li>
        <span className="next-word">Next:</span>
        <span className="next-text" title={text}>
          {text}
        </span>
        {things.length > 0 && <span className="next-with">{` · ${things.length} ${things.length === 1 ? "attachment" : "attachments"}`}</span>}
        {may && (
          <span className="next-acts">
            <button
              ref={edit}
              type="button"
              className="icon-btn icon-btn-sm"
              data-act="edit"
              aria-label={`Edit “${short}”`}
              title="Edit"
              disabled={!ready}
              onClick={() => !change && openChange({ slot, seq: q.seq, text: q.text, was: q.text })}
            >
              <Icon name="square-pen" />
            </button>
            <button type="button" className="icon-btn icon-btn-sm" aria-label={`Remove “${short}” from the queue`} title="Remove from the queue" disabled={!ready} onClick={remove}>
              <Icon name="x" />
            </button>
          </span>
        )}
      </li>
    );
  }
  const leave = () => dropChange(slot, q.seq);
  const keep = () => {
    // Not what was drawn: the last key and Enter can come within one frame.
    const now = changeOf(slot, q.seq);
    if (!now || now.text === null || now.sent || !ready) return;
    if (!now.text.trim()) return patchChange(slot, q.seq, { empty: true });
    if (now.text === q.text) return leave();
    if (tooBig(now.text)) return toast(TOO_BIG, "error");
    patchChange(slot, q.seq, { sent: true });
    void ask(now);
  };
  return (
    <li className="next-editing">
      <span className="next-word">Next:</span>
      <div className="next-edit">
        <textarea
          ref={field}
          className="field"
          rows={1}
          aria-label="Your waiting message"
          aria-invalid={change.empty}
          defaultValue={change.text!}
          readOnly={change.sent}
          onChange={(e) => patchChange(slot, q.seq, { text: e.target.value, empty: false })}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              keep();
            } else if (e.key === "Escape") {
              e.preventDefault();
              e.stopPropagation();
              leave();
            }
          }}
        />
        {change.empty && (
          <p className="next-bad" role="alert">
            {SAY.empty}
          </p>
        )}
        {things.length > 0 && <p>Goes with it, unchanged: {things.map((a) => visible(a.name)).join(", ")}</p>}
        <div className="next-two">
          <button type="button" className="btn btn-secondary btn-sm" disabled={!ready || change.sent} onClick={keep}>
            Keep
          </button>
          <button type="button" className="btn btn-ghost btn-sm" onClick={leave}>
            Cancel
          </button>
          <span className="next-keys">
            <kbd>↵</kbd> keeps it · <kbd>Esc</kbd> leaves it as it was
          </span>
        </div>
      </div>
    </li>
  );
}
