// A newer version (UPDATE.md §5.4, §8): the line at the foot of the sidebar, the question before the update, and the
// words both share with Settings › About. The button is in the desktop app only: a browser's page has the command
// [U21]. The version was read strictly (state/app.ts); no other text and no address here comes from the network.
import type { ReactNode } from "react";
import { closeSheet, Frame, openSheet } from "../dialogs/ChatSheets";
import { trustedOk } from "../dialogs/gesture";
import { settingsData } from "../pages/settings/data";
import { CopyButton } from "../render/Code";
import { controller } from "../start";
import { app, type UpdateState } from "../state/app";
import { attach, draftKey } from "../state/attach";
import { connection, slot, useStore } from "../state/store";
import { visible } from "../text/visible";
import { inApp } from "../wire/app";
import "./update.css";

const RELEASE = "https://github.com/rpribau/Haecceity/releases/tag/v";

/** The person switched the check off in this page: nothing is told from then on, as the next start would do. */
export const useOff = () => useStore(settingsData, (s) => s.host?.rows.find((r) => r.key === "update.check")?.value === false);

export const WhatChanged = ({ version }: { version: string }) => (
  <a className="link" href={RELEASE + version} target="_blank" rel="noopener noreferrer">
    What changed
  </a>
);

export const FROM_SOURCE = "This copy was not installed with the install line. Update it the way you installed it.";

/** Opens the question. Nothing is updated before its yes. */
export const UpdateButton = ({ version, disabled, onAsk }: { version: string; disabled?: boolean; onAsk?: () => void }) => (
  <button
    type="button"
    className="btn btn-primary btn-sm"
    disabled={disabled}
    onClick={() => {
      onAsk?.();
      openSheet({ kind: "update", version });
    }}
  >
    Update
  </button>
);

/** What an update that was asked for came to; null before one is. */
export function outcome(update: UpdateState): ReactNode {
  switch (update.state) {
    case "updating":
      return `Updating to ${visible(update.version)}…`;
    case "installed":
      return `${visible(update.version)} is installed. Quit and open Haecceity to use it.`;
    case "failed":
      return (
        <>
          Not updated. Run <code>hae update</code> in a terminal to see why.
        </>
      );
    case "unchecked":
      return "Could not check for a new version. Try again later.";
    case "restart":
      return "Haecceity was already updated. Quit it and open it again.";
    default:
      return null;
  }
}

export function UpdateLine({ ready, onAsk }: { ready: boolean; onAsk: () => void }) {
  const update = useStore(app, (s) => s.update);
  const tell = useStore(app, (s) => s.updateTell);
  const off = useOff();
  if (tell) {
    return (
      <div className="update-line" role="status">
        <p>
          Once a day Haecceity asks GitHub whether a new version is out. Nothing about you or your work is sent (GitHub sees your network address, as any site does), and nothing is installed unless you
          ask. Switch it off in Settings (<code>update.check</code>) or with <code>HAE_NO_UPDATE_CHECK=1</code>.
        </p>
        <button type="button" className="btn btn-secondary btn-sm" onClick={() => app.setState({ updateTell: false })}>
          OK
        </button>
      </div>
    );
  }
  if (update?.state !== "new") {
    const said = update && outcome(update);
    if (!said) return null;
    return (
      <div className="update-line" role="status">
        <p>{said}</p>
        {update.state === "unchecked" && <UpdateButton version={update.version} disabled={!ready} onAsk={onAsk} />}
      </div>
    );
  }
  if (off) return null;
  return (
    <div className="update-line" role="status" title={inApp && !update.install ? FROM_SOURCE : undefined}>
      <p>
        <b>{update.version} is out</b>
      </p>
      {inApp && update.install && <UpdateButton version={update.version} disabled={!ready} onAsk={onAsk} />}
      <WhatChanged version={update.version} />
      {!inApp && (
        <p>
          To update, run <code>hae update</code> in a terminal. <CopyButton text="hae update" label="Copy the command" />
        </p>
      )}
    </div>
  );
}

/** Something typed or attached in any chat, which this window's own store holds and nothing else. */
const typed = () => Object.values(attach.getState().chips).some((c) => c.length > 0) || Object.keys(sessionStorage).some((k) => k.startsWith(draftKey("")));

/** The one question before an update: what happens and what stops. */
export function UpdateSheet({ version }: { version: string }) {
  // Drawn again when a turn starts or ends here.
  const waits = useStore(slot, (s) => s.waiting.length + s.steering.length);
  useStore(slot, (s) => s.busy);
  const project = visible(useStore(connection, (s) => s.project?.name) ?? "this project");
  const turns = controller?.running().turns ?? 0;
  return (
    <Frame
      title={`Update Haecceity to ${version}?`}
      actions={
        <>
          <button type="button" className="btn btn-ghost" onClick={() => closeSheet()}>
            Not now
          </button>
          <span className="grow" />
          <button
            type="button"
            className="btn btn-primary"
            onClick={(e) => {
              if (!trustedOk(e.nativeEvent)) return;
              closeSheet();
              controller?.startUpdate(turns > 0);
            }}
          >
            Update and open again
          </button>
        </>
      }
    >
      <p>The new version is downloaded and checked. Then Haecceity closes and opens again with the same folders. Your chats are kept.</p>
      {turns === 1 && <p>A turn is running in {project}. It stops when Haecceity opens again.</p>}
      {turns > 1 && (
        <p>
          {turns} turns are running in {project}. They stop when Haecceity opens again.
        </p>
      )}
      {typed() && <p>The message you are typing is not kept.</p>}
      {waits > 0 && <p>Messages that wait for the turn to end are not kept.</p>}
    </Frame>
  );
}
