// One action of the Team place: a person's own click or key (the Reject pattern, `trustedOk`), one command through the
// place's queue, the engine's refusal shown in words, the view read again after it.
import { useCallback, useState } from "react";
import { trustedOk } from "../../dialogs/gesture";
import { refusalText } from "../../state/dialogs";
import { teamCommand } from "./state";

export function useAct(after: () => void) {
  const [error, setError] = useState<string | null>(null);
  const [said, say] = useState("");
  const [busy, setBusy] = useState(false);
  const act = useCallback(
    (gesture: Event, name: string, args: string, done?: string) => {
      if (!trustedOk(gesture)) return false;
      setBusy(true);
      setError(null);
      teamCommand(name, args)
        .then(
          (reply) => {
            say(done ?? reply.text);
            after();
          },
          (e) => setError(refusalText(e)),
        )
        .finally(() => setBusy(false));
      return true;
    },
    [after],
  );
  return { act, error, setError, said, busy };
}
