// Real-binary end to end (UI11, UI.md §9.1): each test starts the `hae` binary of this repository as
// `hae serve` (e2e/real-harness.ts) against the scripted provider; no web server here. On the host
// (HAE_UI_HOST_NODE=1) only the installed Google Chrome (`channel: "chrome"`, no browser download); in the
// container (e2e/Dockerfile, not run yet: the sandbox VM is off) Chromium, Firefox and WebKit.
import { defineConfig, devices } from "@playwright/test";

const host = process.env.HAE_UI_HOST_NODE === "1";
const browsers = host
  ? [{ name: "real-chrome", use: { ...devices["Desktop Chrome"], channel: "chrome" } }]
  : [
      { name: "real-chromium", use: { ...devices["Desktop Chrome"] } },
      { name: "real-firefox", use: { ...devices["Desktop Firefox"] } },
      { name: "real-webkit", use: { ...devices["Desktop Safari"] } },
    ];

export default defineConfig({
  testDir: ".",
  testMatch: "real-*.spec.ts",
  outputDir: "../test-results",
  forbidOnly: true,
  reporter: "line",
  // One server per test; a few at a time keeps the timings of a loaded machine away from the assertions.
  workers: 2,
  timeout: 60_000,
  expect: { timeout: 15_000 },
  projects: browsers,
});
