// From page load to a connected shell: take a pairing secret from the address, exchange it, then hand the token to
// the controller (which connects, opens the session and reconnects by itself). In the app there is nothing to pair.
import { Controller } from "./state/app";
import { connection } from "./state/store";
import { appSocket, inApp } from "./wire/app";
import { socketUrl, type SocketFactory } from "./wire/client";
import { loadToken, pair, saveToken, takePairSecret } from "./wire/pair";

export interface StartDeps {
  location: Pick<Location, "hash" | "pathname" | "search" | "host">;
  history: Pick<History, "replaceState">;
  fetch: typeof fetch;
  socket?: SocketFactory;
}

/** The tab's controller once connected (the views send through it). */
export let controller: Controller | null = null;

export async function start(deps: StartDeps): Promise<Controller | null> {
  if (inApp) {
    const socket = deps.socket ?? appSocket({ after: () => controller?.sayRunning(), unread: () => connection.setState({ shellUnread: true }) });
    return open(deps, undefined, socket);
  }
  const secret = takePairSecret(deps.location, deps.history);
  if (secret) {
    connection.setState({ status: "pairing", message: undefined });
    try {
      saveToken(await pair(secret, deps.fetch));
    } catch (error) {
      connection.setState({ status: "unpaired", message: (error as Error).message });
      return null;
    }
  }
  const token = loadToken();
  if (!token) {
    connection.setState({ status: "unpaired" });
    return null;
  }
  return open(deps, token, deps.socket);
}

async function open(deps: StartDeps, token: string | undefined, socket?: SocketFactory): Promise<Controller | null> {
  connection.setState({ status: "connecting", message: undefined });
  controller?.stop();
  const created = new Controller({
    url: socketUrl(deps.location),
    token,
    socket,
    search: deps.location.search,
    setSession: (id) => {
      const url = new URL(globalThis.location?.href ?? "http://127.0.0.1/");
      if (url.searchParams.get("session") === id) return;
      url.searchParams.set("session", id);
      deps.history.replaceState(null, "", `${deps.location.pathname}?${url.searchParams}`);
    },
  });
  controller = created;
  return (await created.connect()) ? created : null;
}
