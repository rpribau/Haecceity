// "Put in terminal" (TERMINAL-PANE.md §7.2): a command the agent proposed, placed at the person's prompt. It is one line
// a person can read whole, it never carries a line end, and it runs only with their own Enter.
import { toast } from "../state/app";
import { visible } from "../text/visible";
import { complain, frontTab, look, pick, terminals, typeInto, type TermState } from "./state";
import { W } from "./words";

const MOST = 400;

/** One line with nothing in it that cannot be seen: `visible` escapes every control, line separator and hidden character.
 * An answer's text comes with those already written out (`revealHidden`), so what that writes is refused too. */
export const offered = (command: string): boolean => command.length <= MOST && visible(command) === command && !/\\u\{|\\r$/.test(command);

/** Why `command` cannot be put now; null: it can; undefined: it is not offered at all (no terminal, or nothing to put). */
export function notNow(s: TermState, command: string): string | null | undefined {
  const tab = frontTab(s);
  if (!tab || !command.trim()) return undefined;
  if (command.length > MOST) return W.putLong;
  if (!offered(command)) return W.putNo;
  if (!tab.id || tab.end || tab.elsewhere) return W.putGone;
  return tab.busy ? W.putBusy : null;
}

/** The click. It never starts a terminal. The host is asked once more: into a running program the text would be its input. */
export async function put(command: string): Promise<void> {
  try {
    await look();
  } catch (e) {
    return complain(e);
  }
  const s = terminals.getState();
  const no = notNow(s, command);
  if (no === undefined) return;
  if (no !== null) return toast(no);
  terminals.setState({ open: true });
  pick(s.front, true, false);
  typeInto(frontTab(s)!, command);
}
