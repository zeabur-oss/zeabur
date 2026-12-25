import type { Page } from "@playwright/test"

import * as api from "../api.ts"
import { expect, test } from "../fixtures.ts"

// A click answers before its data or code arrives.
// With ZEABUR_E2E_SHOTS set, the last test saves what the waiting states look like there.
const namespace = "shop"
const service = "web"
const project = `/projects/${encodeURIComponent(namespace)}`
const shots = process.env.ZEABUR_E2E_SHOTS

function released() {
  let release!: () => void
  const until = new Promise<void>((resolve) => (release = resolve))
  return { until, release }
}

/** Holds the plan dialog's code until `release`. */
async function holdPlanChunk(page: Page) {
  const { until, release } = released()
  await page.route(/\/assets\/plan-dialog-[^/]*\.js$/, async (route) => {
    await until
    await route.continue().catch(() => undefined)
  })
  return release
}

// The project page waits for its events, which Home never reads. Home can already hold the
// project and its namespace: a problem row reads the namespace to offer its logs.
async function holdProjectEvents(page: Page) {
  const { until, release } = released()
  await api.hold(page, "listProjectEvents", [namespace], until)
  return release
}

// The router swaps the old page for the route's skeleton after its pending delay (1 s), so what
// stood under the bar is read when the bar appears, not by a later assertion.
async function navigateWhileHeld(page: Page) {
  await page.goto("/projects")
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible()
  const release = await holdProjectEvents(page)
  await page.evaluate(() => {
    const observer = new MutationObserver(() => {
      if (!document.querySelector('[role="progressbar"]')) return
      window.underBar = document.querySelector("main h1")?.textContent ?? null
      observer.disconnect()
    })
    observer.observe(document.body, { childList: true, subtree: true })
  })
  await page.getByRole("link", { name: namespace }).first().click()
  return release
}

const underBar = (page: Page) => page.evaluate(() => window.underBar)

async function saveWhileHeld(page: Page) {
  const release = await holdPlanChunk(page)
  await page.goto(`${project}/services/Deployment/${service}?tab=variables`)
  const panel = page.getByRole("tabpanel", { name: "Variables" })
  await panel.getByRole("button", { name: "Edit NODE_ENV" }).click()
  await panel.getByRole("textbox", { name: "Value of NODE_ENV" }).fill("click-feedback")
  await page.getByRole("button", { name: "Review changes", exact: true }).click()
  return { release, panel }
}

test("a navigation shows progress before the page's data arrives, and keeps the old page", async ({
  page,
}) => {
  const release = await navigateWhileHeld(page)
  await expect(page.getByRole("progressbar", { name: "Opening the page…" })).toBeVisible()
  expect(await underBar(page)).toBe("Projects")
  release()
  await expect(page).toHaveURL((url) => url.pathname.startsWith(project))
  await expect(page.getByRole("progressbar")).toHaveCount(0)
})

test("the skeleton that replaces the old page shows at once", async ({ page }) => {
  const release = await navigateWhileHeld(page)
  await page.evaluate(() => {
    const observer = new MutationObserver(() => {
      const row = document.querySelector("main output > div")
      if (!row) return
      observer.disconnect()
      // Before its own 300 ms delay ends, a skeleton that waited for it is still transparent.
      setTimeout(() => (window.skeleton = Number(getComputedStyle(row).opacity)), 100)
    })
    observer.observe(document.body, { childList: true, subtree: true })
  })
  await expect.poll(() => page.evaluate(() => window.skeleton)).toBeGreaterThan(0)
  release()
})

// The bar's 100 ms threshold is a matter of timing, which a busy runner does not keep; what holds
// by design is that a page whose code and data are already loaded opens without waiting.
test("a navigation to a page already loaded shows no progress", async ({ page }) => {
  await page.goto("/projects")
  await page.getByRole("link", { name: namespace }).first().click()
  await expect(page.getByRole("heading", { level: 1, name: namespace })).toBeVisible()
  await page.goBack()
  await expect(page.getByRole("heading", { level: 1, name: "Projects" })).toBeVisible()
  await page.evaluate(() => {
    window.bars = 0
    new MutationObserver(() => {
      if (document.querySelector('[role="progressbar"]')) window.bars++
    }).observe(document.body, { childList: true, subtree: true })
  })
  await page.getByRole("link", { name: namespace }).first().click()
  await expect(page).toHaveURL((url) => url.pathname.startsWith(project))
  expect(await page.evaluate(() => window.bars)).toBe(0)
})

test("Save opens the review at once while its code loads", async ({ page }) => {
  const { release, panel } = await saveWhileHeld(page)
  const dialog = page.getByRole("dialog", { name: `Save changes to ${service}` })
  await expect(dialog).toBeVisible()
  await expect(dialog.getByRole("status")).toContainText("Checking changes…")
  await expect(dialog.getByRole("button", { name: "Save variables" })).toHaveCount(0)
  release()
  await expect(dialog.getByRole("button", { name: "Save variables" })).toBeVisible()
  await dialog.getByRole("button", { name: "Cancel" }).click()
  await expect(dialog).toBeHidden()
  await expect(panel).toBeVisible()
})

test("a popup pressed before its code arrives opens when it does, by click and by key", async ({
  page,
}) => {
  // Holds back the popups' code (@zeabur-oss/design-system's popup.tsx) until `release`.
  const hold = async () => {
    let release = () => {}
    const held = new Promise<void>((resolve) => (release = resolve))
    await page.unrouteAll()
    await page.route(/\/assets\/popup-parts-[^/]*\.js$/, async (route) => {
      await held
      await route.continue()
    })
    return release
  }
  const language = page.getByRole("button", {
    name: /^Cluster .*, signed in as /,
  })
  const english = page.getByRole("menuitem", { name: "English" })

  let release = await hold()
  await page.goto("/")
  await expect(language).toHaveAttribute("aria-haspopup", "menu")
  await expect(language).toHaveAttribute("aria-expanded", "false")
  await language.click()
  await expect(english).toBeHidden()
  release()
  await expect(english).toBeVisible()
  await expect(language).toHaveAttribute("aria-expanded", "true")
  await page.keyboard.press("Escape")
  await expect(language).toBeFocused()

  release = await hold()
  await page.reload()
  await language.focus()
  await page.keyboard.press("Enter")
  release()
  await expect(english).toBeVisible()
  await page.unrouteAll()
})

for (const scheme of ["light", "dark"] as const) {
  for (const width of [390, 1440, 1960]) {
    test(`saves the waiting states as screenshots at ${width} px, ${scheme}`, async ({ page }) => {
      test.skip(!shots, "ZEABUR_E2E_SHOTS is not set")
      await page.emulateMedia({ colorScheme: scheme })
      await page.setViewportSize({ width, height: 900 })
      const release = await navigateWhileHeld(page)
      await expect(page.getByRole("progressbar")).toBeVisible()
      await page.screenshot({ path: `${shots}/progress-${width}-${scheme}.png` })
      release()
      await expect(page).toHaveURL((url) => url.pathname.startsWith(project))
      await page.unrouteAll({ behavior: "wait" })

      const saved = await saveWhileHeld(page)
      const dialog = page.getByRole("dialog", { name: `Save changes to ${service}` })
      await expect(dialog.getByRole("status")).toContainText("Checking changes…")
      await page.screenshot({ path: `${shots}/dialog-${width}-${scheme}.png` })
      saved.release()
    })
  }
}
