// Settings › Settings file (SETTINGS-UI.md §7.4, §9.7, §10.4): the state of your file in words, the files in the order
// they apply, named as a person reads them ("Your settings", "This project's", "Set where Haecceity was started"), with
// their path, and the notes of the loader, as they are, escaped (they are about a file someone wrote by hand).
import type { SettingsFile } from "../../gen";
import { visible } from "../../text/visible";
import type { ConfigData, Origin } from "./data";
import { FileState } from "./FileState";

const LAYER_WORDS: Partial<Record<Origin, string>> = {
  user: "Your settings",
  mcp_list: "Your servers",
  project: "This project's",
  imported: "Another tool's file in this project",
  plugin: "A plugin's",
  hae_config: "Set where Haecceity was started",
  hae_config_content: "Set where Haecceity was started",
  command_line: "Set where Haecceity was started",
};

export function Layers({ config, file, notes }: { config: ConfigData | null; file?: SettingsFile; notes?: string[] }) {
  const warnings = notes ?? config?.warnings ?? [];
  return (
    <>
      <FileState file={file} />
      {config && (
        <>
          <h3 className="sub3">In the order they apply: a later one wins</h3>
          <ol className="layers" aria-label="Settings files in the order they apply">
            <li>
              <span className="n">1</span>
              <span className="origin">Built into Haecceity</span>
            </li>
            {config.layers.map((l, i) => (
              <li key={i}>
                <span className="n">{i + 2}</span>
                <span className={`origin${l.code === "user" ? " mine" : l.code === "project" ? " project" : ""}`}>{l.code ? (LAYER_WORDS[l.code] ?? visible(l.origin)) : visible(l.origin)}</span>
                <span className="mono">{l.path ? visible(l.path) : visible(l.origin)}</span>
              </li>
            ))}
          </ol>
          <p className="fine2">The places are named for people who look for them; nobody needs to open them.</p>
        </>
      )}
      <h3 className="sub3">{`Notes (${warnings.length})`}</h3>
      {warnings.length ? (
        <>
          <p className="fine2">Haecceity's notes about settings written by hand: a project's, a plugin's. As Haecceity wrote them.</p>
          <pre className="row-pre">{warnings.map((w) => visible(w)).join("\n")}</pre>
        </>
      ) : (
        <p className="fine2">None.</p>
      )}
    </>
  );
}
