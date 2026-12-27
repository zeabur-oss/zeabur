// Browser tests of the demo server loaded with scenes, objects captured from a real cluster
// (fixtures/scenes/), run by scripts/e2e-demo.sh:
//
//   ZEABUR_E2E_DEMO   the demo server's program; each test starts its own (e2e/fixtures.ts)
import { defineConfig, devices } from "@playwright/test"

if (!process.env.ZEABUR_E2E_DEMO) throw new Error("ZEABUR_E2E_DEMO is not set")

export default defineConfig({
  testDir: "e2e/demo",
  fullyParallel: true,
  // One for each CPU of the CI runner; Playwright's default is half of them.
  workers: process.env.CI ? "100%" : undefined,
  forbidOnly: Boolean(process.env.CI),
  retries: 0,
  // CI runs the suite in two halves of 6 to 11 minutes, by how fast the runner is. The job ends
  // after 30.
  globalTimeout: 22 * 60_000,
  // Four servers and browsers share the runner's four CPUs, so a page's first read can take longer
  // than the default of 5 seconds.
  expect: { timeout: 15_000 },
  reporter: process.env.CI ? "list" : "line",
  use: {
    ...devices["Desktop Chrome"],
    locale: "en-US",
    // See playwright.config.ts.
    channel: "chromium",
    trace: "retain-on-failure",
  },
})
