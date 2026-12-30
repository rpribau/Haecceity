// Above the composer (UI-DECISIONS §4.2): the pending-trust notice, the todo list, the retry banner, the compaction
// line, the subagents' line. Each says its state in words.
import { Icon } from "../icons/Icon";
import { openPage } from "../state/dialogs";
import { ONE_AT_A_TIME, trustWaiting, type SlotState } from "../state/slot";
import { visible } from "../text/visible";
import { SA } from "../render/Subagent";
import { childCounts } from "../render/turns";

/** The subagents' line (SA7a W16): how many run, how many wait their turn, and how to stop them. */
function SubagentsLine({ slot }: { slot: SlotState }) {
  if (!slot.busy) return null;
  const { running, waiting } = childCounts(slot.blocks);
  const all = running + waiting;
  if (!all) return null;
  const words = waiting
    ? `${all} subagents: ${running} running, ${waiting} ${waiting === 1 ? "waits its" : "wait their"} turn`
    : running === 1
      ? "1 subagent running"
      : `${running} subagents running`;
  return (
    <p className="status-line">
      <Icon name="loader-circle" className="spin" />
      <span className="grow">{words}</span>
      <span className="sa-stop">{all === 1 ? SA.stopOne : SA.stopAll}</span>
    </p>
  );
}

export function StatusStack({ slot }: { slot: SlotState }) {
  const trust = trustWaiting(slot);
  return (
    <section className="status-stack" aria-label="Status">
      {trust > 0 && (
        <p className="status-line state-warn">
          <Icon name="pause" />
          {trust} project {trust === 1 ? "item waits" : "items wait"} for your approval (/trust)
          <button type="button" className="btn btn-ghost btn-sm" onClick={() => openPage("trust")}>
            Review
          </button>
        </p>
      )}
      {slot.retry && (
        <p className="status-line retry">
          <Icon name="rotate-cw" />
          Retrying in {Math.round(slot.retry.delayMs / 1000)} s (attempt {slot.retry.attempt}): {visible(slot.retry.message)}
        </p>
      )}
      {slot.oneAtATime && (
        <p className="status-line state-warn">
          <Icon name="pause" />
          {ONE_AT_A_TIME}
        </p>
      )}
      <SubagentsLine slot={slot} />
      {slot.compacting && (
        <p className="status-line">
          <Icon name="loader-circle" className="spin" />
          Compacting…
        </p>
      )}
    </section>
  );
}
