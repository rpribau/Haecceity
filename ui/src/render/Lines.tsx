// Long plain text (tool output, a plain command reply): every line through `visibleLines`, the first 400 shown with
// a button for the rest.
import { useState } from "react";
import { visibleLines } from "../text/visible";

export const MAX_LINES = 400;

export function Lines({ text, className }: { text: string; className?: string }) {
  const [all, setAll] = useState(false);
  const lines = visibleLines(text).split("\n");
  const shown = all ? lines : lines.slice(0, MAX_LINES);
  return (
    <>
      <pre className={className ?? "plain"}>{shown.join("\n")}</pre>
      {lines.length > shown.length && (
        <button type="button" className="show-all btn btn-ghost btn-sm" onClick={() => setAll(true)}>
          Show all {lines.length} lines
        </button>
      )}
    </>
  );
}
