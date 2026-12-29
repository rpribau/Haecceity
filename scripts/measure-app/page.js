// What a test does inside the app's own page, as a person would: measure.py and crates/hae-app/tests/smoke.rs put
// their steps after it and hand both to `HAE_TEST_PAGE_SCRIPT`, which runs once the page has loaded.
// It reports in the title: with `HAE_APP_MEASURE` the window prints a title "painted …" on its stderr.
const drive = (() => {
  const now = () => performance.timeOrigin + performance.now();
  // Behind a locked screen `window.rs` gives the page its frames and timers, so the smoke test can run there; measure.py
  // judges nothing then.
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const one = (selector) => document.querySelector(selector);
  const transcript = () => one("main.transcript")?.textContent ?? "";

  const reports = [];
  const report = async () => {
    // One title at a time: two in one turn of the loop could arrive as one.
    while (reports.length) {
      document.title = "painted " + reports[0];
      await sleep(40);
      reports.shift();
    }
  };
  const say = (what) => {
    if (reports.push(JSON.stringify(what)) === 1) void report();
  };
  const until = async (what, done, pause = 4) => {
    for (const by = now() + 60_000; now() < by; await sleep(pause)) {
      const found = done();
      if (found) return found;
    }
    throw new Error(`no ${what}: ${document.body.innerText.slice(0, 400)}`);
  };

  const ready = () => one('textarea[aria-label="Message"]') && one("button.mode-pick:not(:disabled)");
  return {
    sleep, now, one, transcript, say, until,
    /** Runs the steps; what goes wrong is reported, not lost. */
    run: (steps) => void steps().catch((e) => say({ k: "failed", why: String(e), seen: document.visibilityState })),
    /** Waits for an editor that takes text. */
    async start() {
      await until("a usable editor", ready);
      const at = now();
      say({ k: "ready", at, seen: `${document.visibilityState} ${innerWidth}x${innerHeight}@${devicePixelRatio}` });
    },
    /** Types and presses Enter: React listens to the native setter and an input event. */
    async send(text) {
      const editor = one('textarea[aria-label="Message"]');
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value").set.call(editor, text);
      editor.dispatchEvent(new Event("input", { bubbles: true }));
      await sleep(50);
      // Closes the list of commands; an answer that runs is not there to be stopped by it.
      if (text.startsWith("/")) editor.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
      editor.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
    },
    working: () => !!one('button[aria-label="Stop"]'),
    /** Clicks the sidebar's chat whose title has `title`. */
    async open(title) {
      const row = () => [...document.querySelectorAll("a.session-row")].find((a) => a.textContent.includes(title));
      (await until("the chat in the sidebar", row)).click();
    },
  };
})();
