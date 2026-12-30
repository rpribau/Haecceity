// Going back in the transcript (docs/design/REWIND.md §7; the approved mock ui-mock-3/rewind.html): the words on a
// message and at the end of an answer, the line after, and the card that waits for the person when a going-back did not
// finish. A path is hostile text: drawn as text, through `visible`.
import { useState, type ReactNode } from "react";
import type { FileLeft } from "../gen";
import { trustedOk } from "../dialogs/gesture";
import { controller } from "../start";
import { errorText, toast } from "../state/app";
import { Icon } from "../icons/Icon";
import { HOME_WORDS } from "../state/home";
import { places } from "../state/places";
import { SAY, WHY, wentWords } from "../state/rewind";
import type { Block, SlotState } from "../state/slot";
import { slot, useStore } from "../state/store";
import { visible } from "../text/visible";
import { again, branch, choose, openBack, redo, refusal, rewinding, startEdit, useExtra } from "../views/rewind";

/** A word on a message: it changes the chat, where a mark (Copy, Save a note) never does. While it cannot, it says why. */
function Word({ row, only = false, reach = true, tip, go, children }: { row: string; only?: boolean; reach?: boolean; tip: string; go: () => void; children: string }) {
  const no = useStore(slot, refusal);
  const point = (on: boolean) => () => rewinding.setState({ leaving: on && reach && !no ? { row, only } : null });
  return (
    <button
      type="button"
      className="rw-word"
      title={no ?? tip}
      aria-disabled={no ? true : undefined}
      onPointerEnter={point(true)}
      onPointerLeave={point(false)}
      onFocus={point(true)}
      onBlur={point(false)}
      onClick={(e) => {
        if (!trustedOk(e.nativeEvent)) return;
        if (no) toast(no);
        else go();
      }}
    >
      {children}
    </button>
  );
}

/** On the person's message. */
export function MessageWords({ block }: { block: Extract<Block, { kind: "user" }> }) {
  return (
    <span className="rw-words">
      <Word row={block.id} tip={SAY.editTip} go={() => void startEdit(block)}>
        {SAY.edit}
      </Word>
      <Word row={block.id} tip={SAY.backTip} go={() => void openBack(block.id)}>
        {SAY.back}
      </Word>
    </span>
  );
}

/** At the end of an answer: what starts "after this". */
export function AnswerWords({ row, last }: { row: string; last: boolean }) {
  return (
    <div className={last ? "rw-foot rw-last" : "rw-foot"}>
      {last && (
        <Word row={row} only tip={SAY.againTip} go={() => void again()}>
          {SAY.again}
        </Word>
      )}
      <Word row={row} reach={false} tip={SAY.branchTip} go={() => void branch(row)}>
        {SAY.branch}
      </Word>
    </div>
  );
}

/** Paths one to a line, each with what is said of it. A long path loses its middle folders, never its name. */
export function Files({ rows }: { rows: { path: string; note?: string }[] }) {
  return (
    <ul className="rw-files">
      {rows.map(({ path, note }, i) => {
        const at = path.lastIndexOf("/") + 1;
        return (
          <li key={i} title={visible(path)}>
            <span className="rw-path">
              <span className="rw-dir">{visible(path.slice(0, at))}</span>
              <span className="rw-name">{visible(path.slice(at))}</span>
            </span>
            {note && <span className="rw-why">{note}</span>}
          </li>
        );
      })}
    </ul>
  );
}
export const leftRows = (left: FileLeft[]) => left.map(({ path, why }) => ({ path, note: why === "outside" && places.getState().noFolder ? HOME_WORDS.left : WHY[why] }));
/** Under a list of files that stay, in a chat with no folder. */
export function NoCopies() {
  return useStore(places, (s) => s.noFolder) && <p className="fine">{HOME_WORDS.back}</p>;
}

const Act = ({ go, children, open }: { go: () => void; children: ReactNode; open?: boolean }) => (
  <>
    {" "}
    <button type="button" className="link" aria-expanded={open} onClick={(e) => trustedOk(e.nativeEvent) && go()}>
      {children}
    </button>
  </>
);

/** What going back did, until the next message. */
export function WentLine({ went, session }: { went: NonNullable<SlotState["went"]>; session: string }) {
  const [open, setOpen] = useState(false);
  const extra = useStore(rewinding, (s) => s.extra?.session === session);
  const left = went.left ?? [];
  return (
    <div className="rw-line">
      <p>
        <span role="status">{wentWords(went)}</span>
        {went.redo && <Act go={() => void redo()}>{SAY.redo}</Act>}
        {left.length > 0 && (
          <Act go={() => setOpen(!open)} open={open}>
            {SAY.what}
          </Act>
        )}
        {extra && !went.redone && <Act go={useExtra}>{SAY.useText}</Act>}
      </p>
      {open && <Files rows={leftRows(left)} />}
      {open && !!went.more && <p className="fine">{SAY.more(went.more)}</p>}
      {open && <NoCopies />}
      {went.first && (
        <p className="fine">
          {SAY.first} {SAY.firstRedo}
        </p>
      )}
    </div>
  );
}

/** A line of the page between turns: what a typed command said, or where this branch came from. */
export function PageLine({ block: b }: { block: Extract<Block, { kind: "line" }> }) {
  if (b.moved)
    return (
      <p className="notice sb-moved" role="status">
        <Icon name="folder" />
        <span>{visible(b.text)}</span>
      </p>
    );
  return (
    <p className="rw-line">
      {b.command && (
        <>
          <code>{visible(b.command)}</code>{" "}
        </>
      )}
      {b.chat ? visible(b.text) : b.text}
      {b.chat && <Act go={() => void controller?.switchTo(b.chat!).catch((e: unknown) => toast(errorText(e), "error"))}>{SAY.openThat}</Act>}
    </p>
  );
}

/** A going-back that stopped half-way, or an older copy of the chat: it needs the person, so it looks as an ask does. */
export function HoldCard({ hold, session }: { hold: NonNullable<SlotState["hold"]>; session: string }) {
  const button = (kind: string, text: string, go: () => void) => (
    <button type="button" className={`btn ask-btn ${kind}`} onClick={(e) => trustedOk(e.nativeEvent) && go()}>
      {text}
    </button>
  );
  const half = hold.kind === "half";
  return (
    <section className="ask rw-hold" aria-label="Haecceity waits for you">
      <div className="ask-head">
        <h2 className="ask-q">{half ? SAY.halfHead : SAY.otherHead}</h2>
      </div>
      <p className="ask-ctx">{half ? SAY.half(hold.done, hold.files) : SAY.other}</p>
      <div className="ask-actions">
        {half ? (
          <>
            {button("primary", SAY.halfGo, () => void choose("rewind", hold.turn))}
            {button("secondary", SAY.halfRedo, () => void choose("redo"))}
          </>
        ) : (
          button("primary", SAY.otherGo, () => void controller?.op({ type: "load_session", id: session }))
        )}
      </div>
    </section>
  );
}
