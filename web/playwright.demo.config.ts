// Browser tests of the demo server loaded with scenes, objects captured from a real cluster
// (fixtures/scenes/), run by scripts/e2e-demo.sh:
//
//   ZEABUR_E2E_URL   the demo server's address
import { defineConfig, devices } from "@playwright/test"

const url = process.env.ZEABUR_E2E_URL
if (!url) throw new Error("ZEABUR_E2E_URL is not set")

export default defineConfig({
  testDir: "e2e/demo",
  fullyParallel: false,
  workers: 1,
  forbidOnly: Boolean(process.env.CI),
  retries: 0,
  globalTimeout: 15 * 60_000,
  reporter: process.env.CI ? "list" : "line",
  use: {
    ...devices["Desktop Chrome"],
    baseURL: url,
    locale: "en-US",
    // See playwright.config.ts.
    channel: "chromium",
    trace: "retain-on-failure",
  },
})
