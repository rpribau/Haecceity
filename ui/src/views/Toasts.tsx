// Toasts (UI-DESIGN-2 §4.6, the mock's toast): ink on paper inverted, bottom centre above the composer; errors stay
// until dismissed and say so with an icon, the rest go after a few seconds.
import { Icon } from "../icons/Icon";
import { app, dismiss } from "../state/app";
import { useStore } from "../state/store";
import { visible } from "../text/visible";

export function Toasts() {
  const toasts = useStore(app, (s) => s.toasts);
  return (
    <section className="toasts" aria-label="Notifications" role="status">
      {toasts.map((t) => (
        <div key={t.id} className={`toast toast-${t.tone}`}>
          {t.tone === "error" && <Icon name="circle-exclamation-point" />}
          <span className="grow">{visible(t.text)}</span>
          {t.undo && (
            <button
              type="button"
              className="toast-undo"
              onClick={() => {
                dismiss(t.id);
                t.undo!();
              }}
            >
              Undo
            </button>
          )}
          <button type="button" className="toast-dismiss" aria-label="Dismiss" title="Dismiss" onClick={() => dismiss(t.id)}>
            <Icon name="x" className="icon-sm" />
          </button>
        </div>
      ))}
    </section>
  );
}
