// What is attached to the message being written (ATTACH-STEER-IMAGES.md §5.4, the approved mock): a chip each, above
// the text, as words with a size; the lines about what was not attached; and what the agent gets for one of them.
import { useRef } from "react";
import { Icon } from "../icons/Icon";
import { openViewer, pictureSrc, sizeWords } from "../render/Picture";
import { app } from "../state/app";
import { attach, dropNote, openPop, type Chip } from "../state/attach";
import { useStore } from "../state/store";
import { visible } from "../text/visible";
import { attachAgain, removeChip, SAY, secondWord, serverOf } from "./attach";
import { AttPop } from "./PlusMenu";

const editorOf = (from: Element) => from.closest("form")?.querySelector<HTMLElement>("textarea");

/** `blind`: the model in use cannot see pictures. `pick` opens the computer's own window. */
export function Chips({ session, chips, blind, pick }: { session: string; chips: Chip[]; blind: boolean; pick: () => void }) {
  const list = useRef<HTMLUListElement>(null);
  if (!chips.length) return null;
  const focusAt = (i: number) => requestAnimationFrame(() => list.current?.querySelectorAll<HTMLElement>(".att-open")[i]?.focus());
  const remove = (c: Chip, i: number, from: Element) => {
    const editor = editorOf(from);
    removeChip(session, c);
    if (chips.length > 1) focusAt(Math.min(i, chips.length - 2));
    else editor?.focus();
  };
  const open = (c: Chip) => {
    // `[A7]`: the viewer draws a chip's own bytes; nothing is asked from the host before the message is sent.
    if (c.picture && c.data) openViewer({ picture: { ...c.picture, data: c.data }, name: c.name });
    else if (c.state === "ready") {
      const pop = attach.getState().pop;
      openPop(pop?.kind === "card" && pop.chip === c.key ? null : { kind: "card", chip: c.key });
    }
  };
  return (
    <ul className="att-chips" ref={list} aria-label={`Attachments, ${chips.length}`}>
      {chips.map((c, i) => {
        const name = visible(c.name);
        const word = secondWord(c);
        const lost = c.state === "failed" || c.state === "gone";
        const src = c.picture && c.data ? pictureSrc(c.picture.media_type, c.data) : null;
        return (
          <li key={c.key} className={lost || (blind && c.kind === "image") ? "att-chip att-attn" : "att-chip"}>
            <button
              type="button"
              className="att-open"
              title={name}
              aria-label={`${name} ${c.state === "up" ? "on its way" : word}${c.state !== "ready" ? "" : src ? ". Open the picture" : ". What the agent gets"}`}
              onClick={() => open(c)}
              onKeyDown={(e) => {
                if (e.key === "Backspace" || e.key === "Delete") {
                  e.preventDefault();
                  remove(c, i, e.currentTarget);
                } else if (e.key === "ArrowLeft" && i > 0) focusAt(i - 1);
                else if (e.key === "ArrowRight") {
                  if (i < chips.length - 1) focusAt(i + 1);
                  else editorOf(e.currentTarget)?.focus();
                }
              }}
            >
              {c.kind === "image" && c.state === "up" && <span className="att-thumb att-coming" />}
              {src && c.state !== "up" && <img className="att-thumb" src={src} alt="" />}
              <span className="att-name">{c.from === "path" && [...name].length > 44 ? `…${[...name].slice(-42).join("")}` : name}</span>{" "}
              <span className={c.folder?.state === "reading" ? "att-2nd att-soft" : "att-2nd"}>{word}</span>
            </button>
            {lost && (
              <button type="button" className="link att-again" onClick={() => attachAgain(session, c) || (removeChip(session, c), pick())}>
                {SAY.again}
              </button>
            )}
            <button type="button" className="att-x" aria-label={`Remove ${name}`} title="Remove" onClick={(e) => remove(c, i, e.currentTarget)}>
              <Icon name="x" />
            </button>
          </li>
        );
      })}
    </ul>
  );
}

/** A line each: what the model will not see, then what was not attached and why. */
export function Notes({ blindModel }: { blindModel: string | null }) {
  const notes = useStore(attach, (s) => s.notes);
  if (!blindModel && !notes.length) return null;
  return (
    <div className="att-notes" role="status">
      {blindModel && (
        <p className="att-note att-attn">
          <span>
            {SAY.blind(blindModel)}{" "}
            <button type="button" className="link" onClick={() => app.setState({ panel: "model" })}>
              {SAY.changeModel}
            </button>
          </span>
        </p>
      )}
      {notes.map((n) => (
        <p className="att-note" key={n.text}>
          <span>
            {n.text}{" "}
            {n.act && (
              <button type="button" className="link" onClick={() => (dropNote(n), n.act!.run())}>
                {n.act.word}
              </button>
            )}
          </span>
          <button
            type="button"
            className="att-x"
            aria-label="Dismiss"
            title="Dismiss"
            onClick={(e) => {
              editorOf(e.currentTarget)?.focus();
              dropNote(n);
            }}
          >
            <Icon name="x" />
          </button>
        </p>
      ))}
    </div>
  );
}

const listed = (names: string[], total: number) => {
  const shown = names.slice(0, 6).map(visible).join(", ");
  const more = total - Math.min(names.length, 6);
  return more > 0 ? `${shown} and ${more.toLocaleString("en-US")} more` : shown;
};

/** The card's rows; null for one Haecceity is still finding. */
function rowsOf(c: Chip, most: number): [string, string | null][] {
  const server = serverOf(c.ref, c.from);
  if (server !== null) return [["Server", visible(server)], ["Address", visible(c.ref.slice(`mcp:${server}:`.length))], ["Now", "read when you send"]];
  if (c.kind === "url") return [["Address", visible(c.ref)], ["Text", "read when you send; its pictures are not"]];
  if (!c.folder) {
    const size = c.bytes === undefined ? null : sizeWords(c.bytes);
    if (c.kind === "image") return [["Now", size ? `the picture, ${size}` : "the picture"]];
    return [["Now", !size ? "read when you send" : c.bytes! > most ? `its first ${Math.round(most / 1024)} KB, of ${size}` : `all of it: ${size}`]];
  }
  const { state, card } = c.folder;
  const waits = state === "reading" ? null : "";
  const entries = card?.entries ?? [];
  const inside: [string, string | null] = ["Inside", !card ? null : entries.length ? listed(entries, card.total ?? entries.length) : "nothing it can read"];
  if (state === "listed") return [inside];
  const rows: [string, string | null][] = [
    inside,
    ["Packages", card?.packages?.length ? card.packages.map((p) => `${visible(p.name)} (${[p.ecosystem && visible(p.ecosystem), `${p.files.toLocaleString("en-US")} ${p.files === 1 ? "file" : "files"}`].filter(Boolean).join(", ")})`).join(", ") : waits],
    ["Most connected", card?.connected?.length ? card.connected.map((x, i) => `${visible(x.path)} (${x.links}${i ? "" : " links"})`).join(", ") : waits],
    ["Documents", card?.documents?.length ? card.documents.map((d) => [visible(d.path), d.heading && visible(d.heading)].filter(Boolean).join(" › ")).join(", ") : waits],
    ["Last changed", card?.changed?.length ? card.changed.map((x) => [visible(x.day), x.subject && `“${visible(x.subject)}”`].filter(Boolean).join(", ")).join("; ") : waits],
  ];
  return rows.filter(([, v]) => v !== "");
}

/** What the agent gets for a chip. It takes no key: a person goes on writing while it stands. */
export function ChipCard({ chip: c }: { chip: Chip }) {
  const most = useStore(app, (s) => s.attach?.max_text_bytes ?? Infinity);
  const name = visible(c.name);
  const foot =
    c.folder?.state === "listed"
      ? "It is outside this project, so Haecceity has no map of it. It asks you before it looks inside."
      : c.folder?.state === "reading"
        ? "The rest is still being read. You can send now: the agent can ask for it in a moment."
        : c.folder
          ? "It opens the files it needs from here."
          : c.kind === "file" && (c.bytes ?? 0) > most
            ? "The agent can read the rest when it needs it."
            : null;
  return (
    <AttPop label={`What the agent gets for ${name}`} className="att-card" quiet>
      <h2>{name}</h2>
      <p className="fine">What the agent starts with</p>
      <dl className="outcome-facts">
        {rowsOf(c, most).map(([k, v], i) => (
          <div className="outcome-fact" key={k}>
            <dt>{k}</dt>
            <dd>{v ?? <span className={i % 2 ? "att-bar short" : "att-bar"} />}</dd>
          </div>
        ))}
      </dl>
      {foot && <p className="fine">{foot}</p>}
    </AttPop>
  );
}
