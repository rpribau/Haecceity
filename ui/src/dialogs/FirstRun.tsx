// Errors in the turn and the first run (UI-DESIGN-2 §6.4, §6.8). A failed turn ends with one block: what happened,
// what it means, and the actions as buttons (Retry the turn, Choose another model). A missing key names the
// provider and opens the set-up (0.3.1 FR4), whose key field is the page's only one. The pairing screen shows the
// terminal lines a person is looking for, the link highlighted.
import { findModel } from "../state/models";
import "./cards.css";
import type { ModelChoice, Settings } from "../gen";
import { app } from "../state/app";
import { openPage } from "../state/dialogs";
import type { Block } from "../state/slot";
import { connection, slot, useStore } from "../state/store";
import { controller } from "../start";
import { CopyButton } from "../render/Code";
import { visible } from "../text/visible";
import { installLine, type End } from "../wire/app";
import { webActions } from "../views/webActions";

/** True for the provider's missing-key error (`hae_provider::ProviderError::MissingApiKey`). */
export const isMissingKey = (text: string) => /no API key found/.test(text);

/** The variable the missing-key error says to set (`set NVIDIA_API_KEY`), or null. */
const keyVariable = (text: string) => /set ([A-Z][A-Z0-9_]*)/.exec(text)?.[1] ?? null;

/** The provider a key variable belongs to: the one whose id spells it (`nvidia` → `NVIDIA_API_KEY`), else the
 * provider of the session's model (the one that just failed). */
function providerOf(variable: string, models: ModelChoice[], settings?: Settings): string | null {
  const spelled = models.find((m) => `${m.provider.toUpperCase().replace(/[^A-Z0-9]/g, "_")}_API_KEY` === variable);
  if (spelled) return spelled.provider;
  return findModel(models, settings?.model)?.provider ?? null;
}

/** Providers this page saw fail for a missing key in the chat, with the variable to set. The page learns it only
 * from the error (the wire has no key status); a restarted server with the key is a new page load. */
export function keyless(blocks: Block[], models: ModelChoice[], settings?: Settings): Map<string, string> {
  const found = new Map<string, string>();
  for (const b of blocks) {
    if (b.kind !== "notice" || b.tone !== "error" || !isMissingKey(b.text)) continue;
    const variable = keyVariable(b.text);
    const provider = variable && providerOf(variable, models, settings);
    if (variable && provider) found.set(provider, variable);
  }
  return found;
}

/** The prompt of the turn that failed: the last request before this block. */
function lastRequest(blocks: Block[], text: string): string | null {
  const at = blocks.findLastIndex((b) => b.kind === "notice" && b.text === text);
  for (let i = (at < 0 ? blocks.length : at) - 1; i >= 0; i--) {
    const b = blocks[i]!;
    if (b.kind === "user") return b.text;
  }
  return null;
}

const chooseModel = () => app.setState({ panel: "model" });

function NoKey({ message }: { message: string }) {
  const models = useStore(app, (s) => s.models);
  const settings = useStore(slot, (s) => s.settings);
  const variable = keyVariable(message);
  const provider = variable ? providerOf(variable, models, settings) : null;
  return (
    <section className="turn-error no-key" aria-labelledby="no-key-title" role="alert">
      <h2 className="turn-error-title" id="no-key-title">
        No key for {provider ? visible(provider) : "this provider"}
      </h2>
      <p>
        {settings ? (
          <>
            The model <code>{visible(settings.model)}</code> needs a key.
          </>
        ) : (
          "The model needs a key."
        )}{" "}
        Set it up here: it is used at once, with no restart.
      </p>
      <div className="turn-error-actions">
        <button type="button" className="btn ask-btn primary" onClick={() => openPage("setup")}>
          Set it up here
        </button>
        <button type="button" className="btn ask-btn secondary" onClick={chooseModel}>
          Choose a model that has a key
        </button>
        <span className="turn-error-note">
          How providers work: <code>https://github.com/rpribau/Haecceity/blob/main/docs/PROVIDERS.md</code>
        </span>
      </div>
    </section>
  );
}

/** The last block of a turn that failed (Design §6.4), or of an engine error inside one. */
export function TurnError({ message }: { message: string }) {
  const blocks = useStore(slot, (s) => s.blocks);
  const busy = useStore(slot, (s) => s.busy);
  const ready = useStore(connection, (s) => s.status === "ready");
  if (isMissingKey(message)) return <NoKey message={message} />;
  const failed = message.startsWith("failed: ");
  const request = lastRequest(blocks, message);
  const retry = () => {
    if (request && controller) controller.submit(request, webActions);
  };
  return (
    <section className="turn-error" role="alert" aria-label="The turn failed">
      <p className="turn-error-title">{failed ? "The turn failed" : "Something went wrong in this turn"}</p>
      <p>
        {visible(failed ? message.slice("failed: ".length) : message)}
        {failed ? " The turn ended here." : ""}
      </p>
      <div className="turn-error-actions">
        {request && (
          <button type="button" className="btn ask-btn primary" disabled={busy || !ready} title={busy ? "A turn is running" : undefined} onClick={retry}>
            Retry the turn
          </button>
        )}
        <button type="button" className="btn ask-btn secondary" onClick={chooseModel}>
          Choose another model
        </button>
      </div>
    </section>
  );
}

/** The 0.2 name, kept so a renderer that still calls it shows the new block. */
export const NoKeyCard = TurnError;

/** In the place of the chat: the app's window and its engine are not of one version. */
export function Updated({ end }: { end: Extract<End, { end: "version" }> }) {
  const line = installLine(end.app, end.engine);
  return (
    <section className="pairing" role="alert" aria-labelledby="updated-title">
      <h2 id="updated-title">Haecceity was updated.</h2>
      <p>
        In a terminal, run <code>hae update</code>. Then quit Haecceity and open it again.
      </p>
      <p>If that does not help, run the install line again:</p>
      <pre className="pair-term install-line">
        <span>{line}</span>
        <CopyButton text={line} label="Copy the install line" />
      </pre>
    </section>
  );
}

/** The unpaired page (Design §6.8): the terminal lines with the link highlighted, the two facts that matter; a used
 * link says how to get a new one and what to do if it was not them. */
export function Pairing({ message }: { message?: string }) {
  const used = !!message && /already used|expired/.test(message);
  const origin = typeof location === "undefined" ? "http://127.0.0.1:PORT" : location.origin;
  if (used) {
    return (
      <section className="pairing" aria-labelledby="pair-title">
        <h2 id="pair-title">That link was already used</h2>
        <p>
          A pairing link works once and for five minutes. Ask for a new one in the terminal running <code>hae serve</code>:
        </p>
        <pre className="pair-term">
          <span className="dim">press</span> p <span className="dim">then</span> Enter{"\n"}New pairing link (the old one no longer works):{"\n"}
          {"  "}
          <mark>{visible(origin)}/#pair=…</mark>
        </pre>
        <p>If you did not open the first link yourself, stop the server with Ctrl+C: someone else on this machine paired first.</p>
      </section>
    );
  }
  return (
    <section className="pairing" aria-labelledby="pair-title">
      <h2 id="pair-title">Open the link from your terminal</h2>
      <p>
        This page talks to <code>hae serve</code> on this machine. To pair this browser, open the one-time link it printed
        when it started:
      </p>
      <pre className="pair-term">
        <span className="dim">$ hae serve</span>
        {"\n"}Serving on {visible(origin)} (this machine only){"\n"}Open this link once to pair your browser (valid 5 minutes):{"\n"}
        {"  "}
        <mark>{visible(origin)}/#pair=…</mark>
        {"\n"}Press p then Enter for a new link.
      </pre>
      <p>The link works once and for five minutes. The terminal tells you each time a browser pairs, so you will know if it was not you.</p>
      {message && (
        <p className="pair-message" role="alert">
          {visible(message)}
        </p>
      )}
    </section>
  );
}
