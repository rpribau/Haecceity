// The settings file's state as text (SETTINGS-UI.md §7.4 with `[A13]`, the approved mock's words and its P7): a line
// at the top of every section when something stops a save, an item of Overview › Needs you, and the whole sentence in
// Settings file. A broken file is shown with where it breaks (the host's fixed reason, never the file's text) and is
// fixed by hand: the two ways out are the second step. "Make it private to me" is the mock's P7.
import { useState, type MouseEvent } from "react";
import type { SettingsFile } from "../../gen";
import type { SettingsTab } from "../../state/dialogs";
import { visible } from "../../text/visible";
import { makePrivate } from "./save";

const where = (f: SettingsFile) => (f.problem ? ` (${visible(f.problem)})` : "");

/** The whole sentence of a state; null when the file is fine. */
export function fileWords(f: SettingsFile): { head: string; text: string } | null {
  switch (f.state) {
    case "invalid":
      return { head: "Your settings cannot be read.", text: `They were changed outside Haecceity${where(f)}. New chats use the settings Haecceity started with. Nothing can be saved until this is fixed.` };
    case "invalid_value":
      // A file that cannot be loaded at all is named by its path, a reference by its braces.
      if (/^[/{]/.test(f.problem ?? "")) return { head: "Your settings do not load.", text: `They were changed outside Haecceity${where(f)}. New chats use the settings Haecceity started with until this is fixed.` };
      return { head: "One of your settings has a value it does not take.", text: `It was changed outside Haecceity${where(f)}. New chats use the settings Haecceity started with until this is fixed; choose another value below or reset it.` };
    case "loose":
      return { head: "Your settings are not private.", text: "Other accounts on this computer can change your settings. Haecceity does not save them while they can." };
    case "link":
      return { head: "Shown only.", text: "Your settings are kept in a link to another file. Haecceity does not write through links, so this page only shows your settings." };
    case "not_a_file":
    case "no_home":
      return { head: "Nowhere to save.", text: `Haecceity has no place on this computer where it can keep your settings${where(f)}.` };
    default:
      return null;
  }
}

/** Why no control can save now, or null. `invalid_value` still saves (a row's own control is the way out). */
export function blockedBy(f: SettingsFile | undefined): string | null {
  if (!f) return null;
  switch (f.state) {
    case "invalid":
      return "Nothing can be saved until your settings can be read again.";
    case "loose":
      return "Haecceity does not save while other accounts can change your settings.";
    case "link":
      return "Haecceity does not save through a link.";
    case "not_a_file":
    case "no_home":
      return "Haecceity has no place on this computer where it can keep your settings.";
    default:
      return null;
  }
}

function MakePrivate() {
  const [said, setSaid] = useState<string | null>(null);
  const go = (e: MouseEvent<HTMLButtonElement>) => void makePrivate(e.nativeEvent).then(setSaid);
  return (
    <>
      <button type="button" className="btn btn-secondary btn-sm" onClick={go}>
        Make it private to me
      </button>
      {said && <span role="status">{said}</span>}
    </>
  );
}

/** The line at the top of a section; Settings file has the whole state instead. */
export function FileBanner({ file, current, go }: { file: SettingsFile | undefined; current: SettingsTab; go: (s: SettingsTab) => void }) {
  const w = file && fileWords(file);
  if (!w || current === "layers") return null;
  return (
    <div className="note st-file-note" role="status">
      <b>{w.head} </b>
      {w.text}{" "}
      {file.state === "loose" ? (
        <MakePrivate />
      ) : file.state === "invalid" || file.state === "invalid_value" ? (
        <button type="button" className="btn btn-secondary btn-sm" onClick={() => go("layers")}>
          Show where
        </button>
      ) : null}
    </div>
  );
}

/** Settings file: the state in words, and its way out where there is one. */
export function FileState({ file }: { file: SettingsFile | undefined }) {
  if (!file) return null;
  const w = fileWords(file);
  if (!w) return <p className="save-note">{file.state === "absent" ? "You have not changed a setting yet: Haecceity uses its own." : "Your settings can be read and saved."}</p>;
  return (
    <div className="note st-file-note" role="status">
      <b>{w.head} </b>
      {w.text} {file.state === "loose" && <MakePrivate />}
    </div>
  );
}
