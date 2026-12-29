// Terminal › Terminals in the page: the way to the row in Isolation, for who looks for it here first
// (docs/design/notes/TM0.md, proposal 19). Owner: TM4.
import { openSetting } from "../search";

export const InPage = () => (
  <button type="button" className="btn btn-secondary btn-sm" onClick={() => openSetting("isolation", "terminal.enabled")}>
    In Isolation
  </button>
);
