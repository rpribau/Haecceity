// The transcript's turns (UI-DESIGN-2 §6.2): the request as the heading, the work log behind a hairline, prose at full
// measure, the outcome at the end. Each block is memoised on its identity (only what changed re-renders while
// streaming). The ask sits at its waiting work line (`AskSlot`, W3 fills it).
import { createContext, memo, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import type { Todo } from "../gen";
import { app } from "../state/app";
import type { Block, Echo, ToolBlock } from "../state/slot";
import { useStore } from "../state/store";
import { TurnError } from "../dialogs/FirstRun";
import { Icon } from "../icons/Icon";
import { visible, visibleLines } from "../text/visible";
import { AskSlot } from "../views/places";
import { CopyButton, Proposes } from "./Code";
import { CommandReply } from "./CommandReply";
import { Markdown } from "./Markdown";
import { TurnOutcome } from "../pages/knowledge/links";
import { Outcome } from "./Outcome";
import { chatPictures, OlderPictures, olderPictures, PIC, Pictures, SentWith } from "./Picture";
import { Reasoning } from "./Reasoning";
import { Todos } from "./Todos";
import { AsksContext, ToolRow } from "./ToolRow";
import { byPerson, groupWords, isWork, queuedTasks, turns, type Item, type Turn } from "./turns";
import { asksHere } from "./batch";
import { openSheet } from "../dialogs/ChatSheets";
import { W } from "../pages/knowledge/chats";
import { SAY } from "../state/rewind";
import { slot } from "../state/store";
import { rewinding } from "../views/rewind";
import { AnswerWords, MessageWords, PageLine } from "./Rewind";

/** CH5: the engine's turn number of each user block that starts a turn (`chats::turnNumbers`), for Save a note; empty
 * where no chat is open to save against (a page that only reads). */
export const TurnNumbers = createContext<ReadonlyMap<string, number>>(new Map());

// render.css stops every motion while nobody can see it. The event comes in a hidden window too; a frame would not.
const showHidden = () => document.documentElement.toggleAttribute("data-hidden", document.hidden);
document.addEventListener("visibilitychange", showHidden);
showHidden();

/** The model's text written before `id` in the same turn (raw: the ask picks its last sentence and escapes it). */
function textBefore(turn: Turn, id: string): string {
  let text = "";
  for (const item of turn.items) {
    if (item.kind === "tool" && item.tool.id === id) break;
    if (item.kind === "prose") text = item.block.text;
  }
  return text;
}

/** A call, the picture it read, and its ask in place when one waits on it. */
function Call({ tool, open, turn }: { tool: ToolBlock; open: boolean; turn: Turn }) {
  const { pending, offline } = useContext(AsksContext);
  // By call id, not `waiting`: a subagent's ask arrives at the top level and is drawn at its visible `task` row
  // (SUBAGENTS.md §8.4), found by its typed `child` or by the id of the child's own call.
  const asks = (tool.batch?.of ?? tool).status === "running" ? pending.flatMap((r, i) => (asksHere(tool, r) ? [i] : [])) : [];
  const q = queuedTasks(turn.items.flatMap((i) => (i.kind === "tool" ? [i.tool] : []))).get(tool.id);
  return (
    <>
      <ToolRow block={tool} open={open} queued={q === undefined ? undefined : q ? "first" : "next"} person={byPerson(turn, tool)} />
      <Pictures list={chatPictures([tool])} how="one" />
      {asks.map((at) => (
        <AskSlot key={pending[at]!.id} request={pending[at]!} index={at} total={pending.length} before={textBefore(turn, tool.id)} offline={offline} />
      ))}
    </>
  );
}

/** The rows fold; the pictures they read do not (AT0's P2, approved). */
const Group = memo(function Group({ tools }: { tools: ToolBlock[] }) {
  const pictures = chatPictures(tools);
  return (
    <>
      <details className="work-group">
        <summary className="act">
          <Icon name="chevron-right" className="icon-sm chev" />
          <span className="verb">{groupWords(tools)}</span>
        </summary>
        <div className="sub">
          {tools.map((t) => (
            <ToolRow key={t.id} block={t} />
          ))}
        </div>
      </details>
      <Pictures list={pictures} how={pictures.length === 1 ? "one" : "many"} />
    </>
  );
});

const Prose = memo(function Prose({ block }: { block: Extract<Block, { kind: "assistant" }> }) {
  return (
    <div className={block.streaming ? "msg msg-assistant streaming" : "msg msg-assistant"}>
      {block.text && (
        <Proposes value={!block.streaming}>
          <Markdown text={block.text} streaming={block.streaming} />
        </Proposes>
      )}
      {block.streaming && <span className="visually-hidden">(writing)</span>}
      {block.text && !block.streaming && (
        <div className="msg-actions">
          <CopyButton text={block.text} label="Copy the answer" />
        </div>
      )}
    </div>
  );
});

export const BlockView = memo(function BlockView({ block }: { block: Block }) {
  switch (block.kind) {
    case "notice":
      if (block.tone === "error") return <TurnError message={block.text} />;
      if (block.startup)
        return (
          <p className={`notice notice-startup notice-${block.tone}`}>
            <Icon name={block.tone === "info" ? "info" : "triangle-exclamation-point"} />
            <span>
              <span className="visually-hidden">{block.tone === "info" ? "Notice: " : "Warning at startup: "}</span>
              {visible(block.text)}
            </span>
          </p>
        );
      return (
        <p className={`notice notice-${block.tone}`}>
          {block.tone !== "quiet" && <Icon name="triangle-exclamation-point" />}
          {visible(block.text)}
        </p>
      );
    case "divider":
      return (
        <div className="divider" role="separator">
          <span>{block.text}</span>
        </div>
      );
    case "command":
      return <CommandReply name={block.name} format={block.format} text={block.text} isError={block.isError} data={block.data} />;
    case "steer":
      return <Steer text={block.text} lead="Steered" sent={<SentWith attachments={block.attachments} resolving={block.resolving} />} />;
    case "line":
      return <PageLine block={block} />;
    case "verdict":
      // Outside a turn (no calls to link): the outcome alone. Inside one, ItemView renders TurnOutcome.
      return <Outcome verdict={block.verdict} inMap={[]} learned={[]} />;
    default:
      return null;
  }
});

function ItemView({ item, turn }: { item: Item; turn: Turn }) {
  switch (item.kind) {
    case "tool":
      return <Call tool={item.tool} open={item.tool.id === turn.lastEdit} turn={turn} />;
    case "group":
      return <Group tools={item.tools} />;
    case "thinking":
      return <Reasoning text={item.block.reasoning} streaming={item.block.streaming && !item.block.text} />;
    case "prose":
      return <Prose block={item.block} />;
    case "block":
      // The outcome carries the turn's links into the map (W6: pages/knowledge/links.ts).
      return item.block.kind === "verdict" ? <TurnOutcome verdict={item.block.verdict} turn={turn} id={item.block.id} /> : <BlockView block={item.block} />;
  }
}

/** The person's words inside the turn they redirected, at a request's weight: no rule and no new turn. */
function Steer({ text, lead, sent }: { text: string; lead: string; sent?: ReactNode }) {
  return (
    <>
      <p>
        <span className="att-lead">{lead}</span>
        <span className="plain">{visibleLines(text)}</span>
      </p>
      {sent}
    </>
  );
}

const Request = memo(function Request({ block, back }: { block: Extract<Block, { kind: "user" }>; back: boolean }) {
  return (
    <div className="block request-wrap">
      {block.late && <p className="quiet att-was">{PIC.late}</p>}
      <h2 className="request">
        <span className="visually-hidden">You: </span>
        <span className="plain">{visibleLines(block.text)}</span>
      </h2>
      {block.from && (
        <details className="att-was from-server">
          <summary>
            {`from the server "${visible(block.from.server)}" · ${block.from.text.split("\n").length} lines`}
          </summary>
          <pre className="plain">{visibleLines(block.from.text)}</pre>
        </details>
      )}
      <SentWith attachments={block.attachments} resolving={block.resolving} />
      <div className="msg-actions">
        <CopyButton text={block.text} label="Copy your message" />
        <SaveNote id={block.id} />
        <SaveSnippet text={block.text} />
        {back && <MessageWords block={block} />}
      </div>
    </div>
  );
});

/** Only where the host has the + (0.3.2). */
function SaveSnippet({ text }: { text: string }) {
  if (!useStore(app, (s) => s.attach) || !text.trim()) return null;
  return (
    <button type="button" className="icon-btn icon-btn-sm" aria-label="Save as snippet" title="Save as snippet" onClick={() => openSheet({ kind: "snippet", text })}>
      <Icon name="bookmark" className="icon-sm" />
    </button>
  );
}

function SaveNote({ id }: { id: string }) {
  const n = useContext(TurnNumbers).get(id);
  if (n === undefined) return null;
  return (
    <button type="button" className="icon-btn icon-btn-sm ch-note-btn" aria-label={W.saveNote} title={`${W.saveNote} from turn ${n}`} onClick={() => openSheet({ kind: "note", turn: n, prefill: "" })}>
      <Icon name="square-pen" className="icon-sm" />
      <span className="visually-hidden">{W.saveNote}</span>
    </button>
  );
}

/** `back`: the words that go back stand on this turn; `foot`: under its answer too, `last` on the chat's last one.
 * `leaving`: it steps back, the whole turn or only its answer. */
interface Back {
  back?: boolean;
  foot?: boolean;
  last?: boolean;
  leaving?: "turn" | "answer";
  /** The chat is cut here when the edited message goes. */
  cut?: boolean;
}

/** The place of one item. What the model writes now is `block-open` (render.css), and for a moment after: the turn's end
 * reads the answer whole, and laying it out anew in the same frame would make that one long. */
function Place({ item, children }: { item: Item; children: ReactNode }) {
  const open = (item.kind === "prose" || item.kind === "thinking") && item.block.streaming;
  const [held, setHeld] = useState(open);
  useEffect(() => {
    if (open) return setHeld(true);
    const later = setTimeout(() => setHeld(false), 500);
    return () => clearTimeout(later);
  }, [open]);
  const steer = item.kind === "block" && item.block.kind === "steer";
  return <div className={steer ? "block att-steer" : open || held ? "block block-open" : "block"}>{children}</div>;
}

/** One turn: consecutive work items share one hairline (`.work`); everything else stands at full measure. */
function TurnView({ turn, steps, steering = [], back = false, foot, last = false, leaving, cut }: { turn: Turn; steps?: Todo[]; steering?: Echo[] } & Back) {
  const out: ReactNode[] = [];
  let work: ReactNode[] = [];
  const close = () => {
    if (work.length) out.push(<div key={`w-${out.length}`} className="work">{work}</div>);
    work = [];
  };
  for (const item of turn.items) {
    const node = (
      <Place key={item.key} item={item}>
        <ItemView item={item} turn={turn} />
      </Place>
    );
    if (isWork(item)) work.push(node);
    else {
      close();
      out.push(node);
    }
  }
  close();
  return (
    <article className={`turn${leaving ? " rw-leaving" : ""}${leaving === "answer" ? " rw-answer" : ""}`} data-turn={useContext(TurnNumbers).get(turn.request?.id ?? "")}>
      {cut && <p className="rw-cut">{SAY.cut}</p>}
      {turn.request && <Request block={turn.request} back={back} />}
      {turn.request?.again && (
        <p className="quiet rw-replaced">
          {SAY.replaced(turn.request.again.files)}
          {turn.request.again.first && ` ${SAY.first}`}
        </p>
      )}
      {steps && steps.length > 0 && (
        <div className="block">
          <Todos todos={steps} />
        </div>
      )}
      {out}
      {steering.map((s) => (
        // Sent, and not taken yet: the engine's own event turns it into the row above (`[A16]`).
        <div key={s.seq} className="block att-steer">
          <Steer text={s.text} lead="Steering…" />
        </div>
      ))}
      {foot && turn.request && <AnswerWords row={turn.request.id} last={last} />}
    </article>
  );
}

/** The blocks as turns; `steps` (the slot's todos) is the last turn's Steps line, `steering` its steers on their way. */
export function Blocks({ blocks, steps, steering }: { blocks: Block[]; steps?: Todo[]; steering?: Echo[] }) {
  const all = turns(blocks);
  const old = olderPictures(blocks);
  // Going back (REWIND.md §7): only in the open chat, whose turns have numbers, and where the host has it.
  const numbers = useContext(TurnNumbers);
  const has = useStore(app, (s) => s.commands.some((c) => c.name === "rewind" && c.source === "builtin" && !c.hidden));
  const works = useStore(slot, (s) => s.busy || !!s.starting);
  const pointed = useStore(rewinding, (s) => s.leaving);
  const edit = useStore(rewinding, (s) => s.edit);
  const session = useStore(slot, (s) => s.sessionId);
  const numbered = (t: Turn) => has && !!t.request && numbers.has(t.request.id);
  const last = all.findLastIndex(numbered);
  const editing = numbers.size > 0 && edit?.session === session ? all.findIndex((t) => t.request && (t.request.id === edit.row || t.request.message === edit.plan.turn.message)) : -1;
  const from = pointed ? all.findIndex((t) => t.request?.id === pointed.row) : editing;
  const backOf = (t: Turn, i: number): Back => ({
    back: numbered(t),
    foot: numbered(t) && !(i === last && works),
    last: i === last,
    leaving: from < 0 ? undefined : pointed?.only ? (i === from ? "answer" : undefined) : i >= from ? "turn" : undefined,
    cut: i === editing,
  });
  // The same set until it changes: a streamed word redraws no picture.
  const older = useMemo(() => new Set(old), [old.length, old[0], old.at(-1)]);
  return (
    <OlderPictures.Provider value={older}>
      {all.map((t, i) => (
        <TurnView key={t.key} turn={t} steps={i === all.length - 1 ? steps : undefined} steering={i === all.length - 1 ? steering : undefined} {...backOf(t, i)} />
      ))}
    </OlderPictures.Provider>
  );
}
