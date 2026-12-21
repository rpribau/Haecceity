// Above the composer (UI-DECISIONS §4.2): the pending-trust notice, the todo list, the retry banner, the compaction
// line. Each says its state in words.
import { Icon } from "../icons/Icon";
import { openPage } from "../state/dialogs";
import { trustWaiting, type SlotState } from "../state/slot";
import { visible } from "../text/visible";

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
      {slot.compacting && (
        <p className="status-line">
          <Icon name="loader-circle" className="spin" />
          Compacting…
        </p>
      )}
    </section>
  );
}
