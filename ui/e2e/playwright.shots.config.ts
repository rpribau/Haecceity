// The images of the README (docs/assets/README.md): the mock suite's browser (the installed Google Chrome with
// HAE_UI_HOST_NODE=1) and wire, but a spec file of its own that is not part of the suite (`*.shots.ts`).
import { defineConfig, devices } from "@playwright/test";

export default defineConfig({
  testDir: ".",
  testMatch: "*.shots.ts",
  outputDir: "../test-results",
  forbidOnly: true,
  reporter: "line",
  workers: 1,
  use: { baseURL: "http://127.0.0.1:4173" },
  projects: [{ name: "shots-chrome", use: { ...devices["Desktop Chrome"], channel: "chrome" } }],
  webServer: {
    command: "npx vite preview --host 127.0.0.1 --port 4173 --strictPort",
    cwd: "..",
    url: "http://127.0.0.1:4173",
    reuseExistingServer: false,
  },
});
