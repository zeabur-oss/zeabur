import { expect, test as base, type Page } from "@playwright/test"

import { startDemo } from "./demo-server.ts"

declare global {
  interface Window {
    reportCspViolation: (text: string) => void
  }
}

// Every test's page is watched for Content Security Policy violations from its first script on,
// and a test that saw one fails: a page that injects a style or a script the policy refuses
// breaks in the browser while every assertion about its text still passes. Fixtures marked
// `auto` run for every test (https://playwright.dev/docs/test-fixtures#automatic-fixtures).
//
// With ZEABUR_E2E_DEMO, each test has a demo server of its own (playwright.demo.config.ts), so no
// test sees what another changed.
export const test = base.extend<{
  cspViolations: string[]
  /** What the test's own demo server gets besides (crates/zeabur-api/examples/demo.rs). */
  demoEnv: Record<string, string>
}>({
  demoEnv: [{}, { option: true }],
  baseURL: async ({ baseURL, demoEnv }, use) => {
    const program = process.env.ZEABUR_E2E_DEMO
    if (!program) return use(baseURL)
    const demo = await startDemo(program, demoEnv)
    await use(demo.url)
    await demo.stop()
  },
  cspViolations: [
    async ({ page }, use) => {
      const seen: string[] = []
      await page.exposeFunction("reportCspViolation", (text: string) => seen.push(text))
      await page.addInitScript(() => {
        document.addEventListener("securitypolicyviolation", (event) => {
          const report = window.reportCspViolation
          report(`${event.effectiveDirective} ${event.blockedURI} ${event.sample}`)
        })
      })
      page.on("console", (message) => {
        if (message.type() === "error" && /Content Security Policy/.test(message.text())) {
          seen.push(message.text())
        }
      })
      await use(seen)
      // A page that polls can have a read in a test's `page.route` when the test ends.
      await page.unrouteAll({ behavior: "ignoreErrors" })
      expect(seen, "Content Security Policy violations").toEqual([])
    },
    { auto: true },
  ],
})

/** Opens every project as one the person may only view. */
export const readOnly = (page: Page) =>
  page.route("**/api/v1/projects/*/namespace", async (route) => {
    if (route.request().method() !== "GET") return route.fallback()
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), readOnly: true } })
  })

/** The bar at the top of a service, a database or an object store. */
export const pageBar = (page: Page) => page.locator("main header").first()

/** Opens the ⋯ menu of the bar. */
export async function openMore(page: Page) {
  await pageBar(page).getByRole("button", { name: "More", exact: true }).click()
  return page.getByRole("menu")
}

/** Opens the list of a service's replicas from its header. */
export async function openReplicas(page: Page) {
  await pageBar(page)
    .getByRole("button", { name: /replicas? ready$/ })
    .click()
  return page.getByRole("dialog", { name: "Replicas" })
}

/** Opens the terminal from the Logs tab's options, in the dock under the page. */
export async function openTerminalFromLogs(page: Page) {
  await page
    .getByRole("tabpanel", { name: "Logs" })
    .getByRole("button", { name: "Log options" })
    .click()
  await page.getByRole("menuitem", { name: "Open terminal" }).click()
}

export { expect }

/** Leaves the tab and comes back to it. */
export async function comeBack(page: Page) {
  for (const state of ["hidden", "visible"])
    await page.evaluate((now) => {
      Object.defineProperty(document, "visibilityState", { configurable: true, get: () => now })
      document.dispatchEvent(new Event("visibilitychange", { bubbles: true }))
    }, state)
}

/** Waits until the file manager's change before is over: it takes no other one while it runs. */
export const filesIdle = (page: Page) =>
  expect(page.getByText(/^(Uploading|Creating|Renaming|Moving|Copying|Undoing)/)).toHaveCount(0)
