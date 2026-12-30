// "Send to chat" (TERMINAL-PANE.md §7.1): the selected text, shown whole, then attached to the next message as a text
// file through the page's one way for files (`attach/put`). Nothing else of a terminal ever reaches the chat.
import { useState } from "react";
import { app } from "../state/app";
import { useStore } from "../state/store";
import { revealHidden } from "../text/visible";
import { attachFiles } from "../views/attach";
import { useNarrow } from "./Dock";
import { Frame, Line, Yes } from "./Sheets";
import { frontTab, pieceGone, terminals } from "./state";
import { fill, W } from "./words";

/** The selection as the chat gets it: programs printed it, so what cannot be seen is written out, and what the sheet
 * shows is to the letter what is sent. */
export const pieceOf = (selected: string): string => revealHidden(selected.replace(/\r\n?/g, "\n").replace(/\n+$/, ""));

/** `terminal-2.txt` for "Terminal 2"; a renamed one by its place among the tabs. */
function nameOf(): string {
  const s = terminals.getState();
  return `terminal-${/^Terminal (\d+)$/.exec(frontTab(s)?.name ?? "")?.[1] ?? s.tabs.findIndex((t) => t.key === s.front) + 1}.txt`;
}

/** In the bar of the selected text; not there where the host takes no attachments. */
export function SendButton({ text }: { text: string }) {
  const most = useStore(app, (s) => s.attach?.max_text_bytes);
  const [big, setBig] = useState<string | null>(null);
  if (most === undefined || !text.trim()) return null;
  const ask = () => {
    const piece = pieceOf(text);
    if (new Blob([piece]).size > most) setBig(text);
    else terminals.setState({ sheet: { kind: "send", name: nameOf(), text: piece } });
  };
  return (
    <>
      <button type="button" className="btn btn-ghost btn-sm" onClick={ask}>
        {W.send}
      </button>
      {big === text && (
        <span className="tm-toobig" role="status">
          {W.tooBig}
        </span>
      )}
    </>
  );
}

export function SendSheet({ name, text }: { name: string; text: string }) {
  const covered = useNarrow();
  const n = text.split("\n").length;
  const attach = () => {
    pieceGone(covered);
    void attachFiles([new File([text], name, { type: "text/plain" })]);
  };
  return (
    <Frame title={W.sendTitle} no={W.cancel} actions={<Yes word={W.attach} run={attach} />}>
      <Line>{n === 1 ? W.sendWhyOne : fill(W.sendWhy, { n: n.toLocaleString("en-US") })}</Line>
      <pre className="ask-cmd tm-piece" tabIndex={0} aria-label={W.piece}>
        {text}
      </pre>
    </Frame>
  );
}
