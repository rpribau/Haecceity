// One action of the Team place: a person's own click or key (the Reject pattern, `trustedOk`), one command through the
// place's queue, the engine's refusal shown in words, the view read again after it.
import { useCallback, useState } from "react";
import { trustedOk } from "../../dialogs/gesture";
import { refusalText } from "../../state/dialogs";
import { teamCommand } from "./state";

export function useAct(after: () => void | Promise<void>) {
  const [error, setError] = useState<string | null>(null);
  const [said, say] = useState("");
  const [busy, setBusy] = useState(false);
  const act = useCallback(
    (gesture: Event, name: string, args: string, done?: string, settled?: (ok: boolean) => void) => {
      if (!trustedOk(gesture)) return false;
      setBusy(true);
      setError(null);
      // The pressed button says it is working (the views also say it in words).
      const button = (gesture.target as Element | null)?.closest?.(".btn");
      button?.setAttribute("aria-busy", "true");
      let ok = false;
      teamCommand(name, args)
        .then(
          (reply) => {
            ok = true;
            say(done ?? reply.text);
            return after();
          },
          (e) => setError(refusalText(e)),
        )
        .finally(() => {
          setBusy(false);
          button?.removeAttribute("aria-busy");
          settled?.(ok);
        });
      return true;
    },
    [after],
  );
  return { act, error, setError, said, busy };
}
