// Settings › About (notes/ABOUT.md): the project's mark, what runs, the updates, the licence and the documentation.
import mark from "../../icons/haecceity.png";
import { CopyButton } from "../../render/Code";
import { app } from "../../state/app";
import { connection, useStore } from "../../state/store";
import { visible } from "../../text/visible";
import { FROM_SOURCE, outcome, UpdateButton, useOff, WhatChanged } from "../../views/Update";
import { inApp, installLine } from "../../wire/app";

/** The build of this page: what its `BUILD.json` says, cut as `hae --version` cuts it (vite.config.ts). */
declare const __WEB_UI__: string;
export const PAGE_BUILD = __WEB_UI__;

/** Haecceity's documentation. Written here and nowhere else: never an address of the engine, a project or the network. */
export const DOCS = "https://haecceity.rpribau.dev/docs";

const IN_PART = "Haecceity was updated. In a terminal, run hae update. Then quit Haecceity and open it again. If that does not help, run the install line again.";

/** Why page and engine are not of one build, or null. The app's window refuses an engine of another version (DA3). */
function useApart(): string | null {
  const { server, end } = useStore(connection, (s) => s);
  if (end?.end === "version") return `This window is ${end.app || "of one version"} and its engine is ${end.engine ?? "of another version"}. ${IN_PART}`;
  if (!server?.web_ui || server.web_ui === PAGE_BUILD) return null;
  return `This page is of another build (${PAGE_BUILD}) than the Haecceity that runs (${server.web_ui}). ${inApp ? IN_PART : "Reload the page."}`;
}

/** The mark with the version that runs (the engine's) and its build. */
export function Running() {
  const { server, end } = useStore(connection, (s) => s);
  const version = visible((end?.end === "version" ? end.app : server?.version) ?? "");
  const build = visible(server?.web_ui ?? PAGE_BUILD);
  const apart = useApart();
  return (
    <>
      <div className="about-top">
        <img src={mark} alt="" />
        <div>
          <p className="about-name">Haecceity</p>
          {version && (
            <p className="about-version">
              <span>{version}</span>
              <CopyButton text={version} label="Copy the version" />
            </p>
          )}
          <p className="about-build">
            <span>
              {version.endsWith("-dev") && "Development build · "}build <code>{build}</code>
            </span>
            <CopyButton text={build} label="Copy the build" />
          </p>
        </div>
      </div>
      {apart && (
        <p className="swarn" role="status">
          {visible(apart)}
        </p>
      )}
    </>
  );
}

function Line({ text, label }: { text: string; label: string }) {
  return (
    <pre className="pair-term install-line">
      <span>{text}</span>
      <CopyButton text={text} label={label} />
    </pre>
  );
}

/** The updates (UPDATE.md §8): the same words as the sidebar's line, with room for what the installer said. */
export function Updates() {
  const update = useStore(app, (s) => s.update);
  const running = visible(useStore(connection, (s) => s.server?.version) ?? "");
  const off = useOff();
  const install = <Line text={installLine()} label="Copy the install line" />;
  const said = update && outcome(update);
  if (update && said)
    return (
      <>
        <div className="about-new">
          <p role="status">{said}</p>
          {update.state === "unchecked" && <UpdateButton version={update.version} />}
        </div>
        {"lines" in update && update.lines.length > 0 && (
          <pre className="about-lines" aria-label="What the installer said" tabIndex={0}>
            {update.lines.map(visible).join("\n")}
          </pre>
        )}
      </>
    );
  if (off)
    return (
      <>
        <p>Haecceity does not look for new versions: you switched it off. To update, run the install line again.</p>
        {install}
      </>
    );
  switch (update?.state) {
    case "current":
      return <p role="status">{running} is the newest version.</p>;
    case "new":
      return (
        <>
          <div className="about-new">
            <p role="status">
              <b>{update.version} is out.</b> You have {running}. <WhatChanged version={update.version} />
            </p>
            {inApp && update.install && <UpdateButton version={update.version} />}
          </div>
          {!inApp && (
            <>
              <p>To update, run this in a terminal.</p>
              <Line text="hae update" label="Copy the command" />
            </>
          )}
          {inApp && !update.install && <p>{FROM_SOURCE}</p>}
        </>
      );
    case "none":
      return (
        <>
          <p>No newer version is known. Haecceity asks once a day.</p>
          <p>To update now, run the install line again. It installs the newest stable version.</p>
          {install}
        </>
      );
    default:
      return (
        <>
          <p>Run the install line again. It installs the newest stable version.</p>
          {install}
        </>
      );
  }
}
