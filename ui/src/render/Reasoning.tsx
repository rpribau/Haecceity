// The model's thinking: a quiet line of the work log, collapsed by default (UI.md §6.7).
import { Icon } from "../icons/Icon";
import { visibleLines } from "../text/visible";

export function Reasoning({ text, streaming }: { text: string; streaming: boolean }) {
  const lines = text.trimEnd().split("\n").length;
  return (
    <details className="reasoning">
      <summary className={streaming ? "act shimmer-host" : "act"}>
        <Icon name="chevron-right" className="icon-sm chev" />
        <span className="verb">
          {streaming ? "Thinking…" : "Thinking"} ({lines} {lines === 1 ? "line" : "lines"})
        </span>
      </summary>
      <pre className="plain reasoning-body">{visibleLines(text.trimEnd())}</pre>
    </details>
  );
}
