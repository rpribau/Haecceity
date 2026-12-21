// Settings › Knowledge: the store first (counts, size, path, last build; Open the map, Rebuild…), then who receives
// the turn text when the model names things (`/knowledge status` data `tier.provider`, S1), then the budgets.
import { useState } from "react";
import { trustedOk } from "../../dialogs/gesture";
import { commandFor } from "../../state/app";
import { openPage, refusalText } from "../../state/dialogs";
import { controller } from "../../start";
import { visible } from "../../text/visible";
import type { KnowledgeData } from "./data";

const n = (v: number) => v.toLocaleString("en-US");
const size = (b: number) => (b >= 1048576 ? `${(b / 1048576).toFixed(1)} MiB` : `${Math.max(1, Math.round(b / 1024))} KiB`);
const date = (s: number) => new Date(s * 1000).toISOString().slice(0, 16).replace("T", " ") + " UTC";

/** The one-line summary Overview shows too. */
export function storeLine(k: KnowledgeData | null): string | null {
  const s = k?.stats;
  if (!s) return null;
  return `${n(s.nodes)} things · ${size(s.bytes_on_disk)} · ${s.last_build_at ? `built ${date(s.last_build_at)}` : "not built yet"}`;
}

export function Store({ knowledge, error, onChanged }: { knowledge: KnowledgeData | null; error?: string; onChanged: () => void }) {
  const [confirm, setConfirm] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const s = knowledge?.stats;
  const rebuild = () => {
    if (!controller) return;
    setConfirm(false);
    commandFor(controller, "knowledge", "rebuild").then(
      (reply) => {
        setNote(reply.text);
        onChanged();
      },
      (e) => setNote(refusalText(e)),
    );
  };
  return (
    <div className="store">
      <div>
        <b>The store</b>
        {s ? (
          <p className="d">
            {n(s.nodes)} nodes · {n(s.edges)} connections · {n(s.files)} files · {n(s.sessions)} sessions · {n(s.model_nodes)} named by the model · {size(s.bytes_on_disk)} ·{" "}
            {s.last_build_at ? `built ${date(s.last_build_at)}` : "not built yet"}
          </p>
        ) : (
          <p className="d">{error ? visible(error) : "No knowledge map for this project yet."}</p>
        )}
        {knowledge?.path && <p className="d mono">{visible(knowledge.path)}</p>}
        {note && (
          <p className="d" role="status">
            {visible(note)}
          </p>
        )}
        {confirm && (
          <p className="d" role="group" aria-label="Rebuild the store">
            Drop and rebuild the map from the files, git and your sessions? Things the model named are named again only by new turns.{" "}
            <button type="button" className="btn btn-ghost btn-sm" onClick={() => setConfirm(false)}>
              Keep it
            </button>
            <button type="button" className="btn btn-danger btn-sm" onClick={(e) => trustedOk(e.nativeEvent) && rebuild()}>
              Rebuild
            </button>
          </p>
        )}
      </div>
      <div className="acts">
        <button type="button" className="btn btn-secondary btn-sm" onClick={() => openPage("knowledge")}>
          Open the map
        </button>
        <button type="button" className="btn btn-ghost btn-sm" aria-expanded={confirm} onClick={() => setConfirm(true)}>
          Rebuild…
        </button>
      </div>
    </div>
  );
}

/** Who receives the turn text when the model names things (Design §5.3.3: before budgets). */
export function namingNote(k: KnowledgeData | null, mode: unknown): string | null {
  if (mode === "off") return "Off: no turn text leaves this machine for naming.";
  const t = k?.tier;
  if (!t?.provider) return null;
  const why = t.model ? `the naming model is ${t.model}` : "it is this session's provider";
  return `${t.provider} receives each qualifying turn's prompt and answer (scrubbed, at most 2,000 characters each) because ${why}.`;
}
