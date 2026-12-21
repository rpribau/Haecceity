// Mock-wire end to end (UI.md §9.1). On this machine (HAE_UI_HOST_NODE=1) only the installed Google Chrome is
// used (`channel: "chrome"`, no browser download); the container runs Chromium, Firefox and WebKit.
import { defineConfig, devices } from "@playwright/test";

const host = process.env.HAE_UI_HOST_NODE === "1";
const browsers = host
  ? [{ name: "mock-chrome", use: { ...devices["Desktop Chrome"], channel: "chrome" } }]
  : [
      { name: "mock-chromium", use: { ...devices["Desktop Chrome"] } },
      { name: "mock-firefox", use: { ...devices["Desktop Firefox"] } },
      { name: "mock-webkit", use: { ...devices["Desktop Safari"] } },
    ];

export default defineConfig({
  testDir: ".",
  testMatch: "*.spec.ts",
  // The real-binary specs have their own config (playwright.real.config.ts, UI11).
  testIgnore: "real-*.spec.ts",
  outputDir: "../test-results",
  forbidOnly: true,
  reporter: "line",
  use: { baseURL: "http://127.0.0.1:4173" },
  projects: browsers,
  webServer: {
    // Serves the built bundle (run tools/build.sh first): what the binary embeds.
    command: "npx vite preview --host 127.0.0.1 --port 4173 --strictPort",
    cwd: "..",
    url: "http://127.0.0.1:4173",
    reuseExistingServer: false,
  },
});
