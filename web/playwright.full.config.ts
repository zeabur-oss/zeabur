// End-to-end tests of Zeabur in a cluster with Zeabur Identity (e2e/full/), run by
// scripts/e2e-browser.sh:
//
//   ZEABUR_E2E_URL   Zeabur's public URL, https://zeabur.localhost
//   ZEABUR_E2E_SPKI  base64 SHA-256 of each served certificate's public key (SubjectPublicKeyInfo),
//                   separated by commas
//
// Both host names end in `.localhost` and reach the cluster's ingress on this machine's port 443
// (`--host-resolver-rules`). The certificates come from a CA scripts/dev-cluster.sh makes; naming
// their keys in `--ignore-certificate-errors-spki-list` makes Chromium accept them as valid, which
// WebAuthn needs: Chromium refuses passkeys on a page with a certificate error, so
// `ignoreHTTPSErrors` would not do. Chromium honours that switch only with `--user-data-dir`,
// which Playwright always passes.
import { defineConfig, devices } from "@playwright/test"

const url = process.env.ZEABUR_E2E_URL
if (!url) throw new Error("ZEABUR_E2E_URL is not set")
const spki = process.env.ZEABUR_E2E_SPKI
if (!spki) throw new Error("ZEABUR_E2E_SPKI is not set")

export default defineConfig({
  testDir: "e2e/full",
  fullyParallel: false,
  workers: 1,
  forbidOnly: Boolean(process.env.CI),
  retries: 0,
  globalTimeout: 45 * 60_000,
  reporter: process.env.CI ? "list" : "line",
  use: {
    baseURL: url,
    locale: "en-US",
    // Full Chromium in its new headless mode.
    channel: "chromium",
    trace: "retain-on-failure",
    launchOptions: {
      args: [
        "--host-resolver-rules=MAP *.localhost 127.0.0.1",
        `--ignore-certificate-errors-spki-list=${spki}`,
      ],
    },
  },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
})
