// A subagent's work under its `task` line: one summary line, its own work log nested and collapsed.
import type { ToolBlock } from "../state/slot";
import { Icon } from "../icons/Icon";
import { visible } from "../text/visible";
import { Blocks } from "./Blocks";

export function Subagent({ sub }: { sub: NonNullable<ToolBlock["subagent"]> }) {
  const calls = sub.blocks.filter((b) => b.kind === "tool").length;
  return (
    <details className="subagent">
      <summary className="act">
        <Icon name="chevron-right" className="icon-sm chev" />
        <span className="verb">
          Subagent {visible(sub.agent)}: {calls} {calls === 1 ? "call" : "calls"}, {sub.running ? "running" : "done"}
        </span>
        {sub.running && <Icon name="loader-circle" className="icon-sm spin" />}
      </summary>
      <div className="sub subagent-rows">
        <Blocks blocks={sub.blocks} />
      </div>
    </details>
  );
}
