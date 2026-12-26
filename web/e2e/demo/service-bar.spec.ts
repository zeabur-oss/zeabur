import type { Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { expect, openMore, openReplicas, pageBar, readOnly, test } from "../fixtures"

const web = "/projects/shop/services/Deployment/web"
const crasher = "/projects/lab/services/Deployment/crasher"
const report = "/projects/shop/services/CronJob/nightly-report"
const pg = "/projects/lab/databases/postgresql/pg"

const open = (page: Page) => pageBar(page).getByRole("link", { name: /^Open website/ })
const button = (page: Page, name: string) =>
  pageBar(page).getByRole("button", { name, exact: true })
const phone = { width: 390, height: 844 }

/** Gives the crashing service the domains of `web`; the demo has none that fails with one. */
async function crasherHasSite(page: Page) {
  const shop = (await (
    await page.request.get("/api/v1/projects/shop")
  ).json()) as Schemas.ProjectDocument
  const site = shop.services.find((s) => s.name === "web")
  const route = shop.routes.find((r) => site?.routeNames?.includes(r.name))
  if (!site || !route) throw new Error("the demo's web has no route")
  await page.route(/\/api\/v1\/projects\/lab(\?.*)?$/, async (to) => {
    const response = await to.fetch()
    const body = (await response.json()) as Schemas.ProjectDocument
    const service = body.services.find((s) => s.name === "crasher")
    if (service) {
      service.endpointNames = site.endpointNames
      service.routeNames = [route.name]
      body.routes.push(route)
    }
    await to.fulfill({ response, json: body })
  })
}

test("a website opens from the bar on every tab, and the other domains are one press away", async ({
  page,
}) => {
  await page.goto(`${web}?tab=variables`)
  // `www` only redirects, so it is not the one to open.
  await expect(open(page)).toHaveAttribute("href", "https://shop.example.com")
  await expect(open(page)).toHaveAttribute("target", "_blank")
  // The button gets wider when the font arrives.
  await page.evaluate(() => document.fonts.ready)
  const at = await button(page, "Restart").boundingBox()
  await page.getByRole("tab", { name: "Overview" }).click()
  await expect(page).not.toHaveURL(/tab=/)
  await expect(page.getByRole("tabpanel", { name: "Overview" })).toBeVisible()
  expect(await button(page, "Restart").boundingBox()).toEqual(at)
  await button(page, "2 more domains").click()
  await expect(page).toHaveURL(/tab=networking/)
})

test("a service that fails after a deployment offers to roll back, in one place", async ({
  page,
}) => {
  await crasherHasSite(page)
  await page.goto(crasher)
  await expect(page.getByRole("button", { name: "Roll back", exact: true })).toHaveCount(1)
  await expect(open(page)).toHaveCount(0)
  await button(page, "Roll back").click()
  await expect(page.getByRole("dialog", { name: /^Roll back/ })).toContainText("crasher")
  await page.keyboard.press("Escape")
  await expect(
    (await openMore(page)).getByRole("menuitem", { name: /^Open website/ }),
  ).toHaveAttribute("href", "https://shop.example.com")
})

test("a service without a domain says so and has no button for a website", async ({ page }) => {
  await page.goto("/projects/lab/services/Deployment/storefront")
  await expect(pageBar(page)).toContainText("No public domain")
  await expect(button(page, "Restart")).toBeEnabled()
  await expect(open(page)).toHaveCount(0)
  await expect(button(page, "Roll back")).toHaveCount(0)
})

test("a scheduled job is run or paused from the bar", async ({ page }) => {
  await page.goto(`${report}?tab=variables`)
  await expect(button(page, "Restart")).toHaveCount(0)
  await button(page, "Run now").click()
  const run = page.getByRole("dialog", { name: "Run nightly-report now" })
  await run.getByRole("button", { name: "Cancel" }).click()
  await button(page, "Pause schedule").click()
  await expect(page.getByRole("dialog", { name: "Pause nightly-report" })).toBeVisible()
})

test("a database is backed up from the bar", async ({ page }) => {
  await page.goto(pg)
  await expect(pageBar(page)).toContainText("pg-rw.lab.svc:5432")
  await button(page, "Back up now").click()
  await expect(page.getByRole("dialog", { name: "Back up pg now" })).toBeVisible()
})

test("on a phone the domain opens the website and Restart is in the menu", async ({ page }) => {
  await page.setViewportSize(phone)
  await page.goto(web)
  await expect(pageBar(page).getByRole("link", { name: /^shop\.example\.com/ })).toHaveAttribute(
    "href",
    "https://shop.example.com",
  )
  await expect(open(page)).toHaveCount(0)
  await expect(button(page, "Restart")).toHaveCount(0)
  await (await openMore(page)).getByRole("menuitem", { name: "Restart" }).click()
  await expect(page.getByRole("dialog", { name: "Restart web" })).toBeVisible()
})

test("a menu opened while the list of replicas closes keeps the keyboard", async ({ page }) => {
  await page.goto(`${crasher}?tab=logs`)
  // Slow enough that the menu is open before the list is gone.
  await page.addStyleTag({
    content: '[role="dialog"][data-ending-style] { transition: opacity 1s !important }',
  })
  const list = await openReplicas(page)
  await list.getByRole("link", { name: "Logs from before the restart" }).first().click()
  await page.getByRole("combobox", { name: "Run" }).click()
  await expect(page.getByRole("option", { name: "Last hour" })).toBeVisible()
  await expect(list).toBeHidden()
  await expect(page.getByRole("option", { name: "Before the last restart" })).toBeFocused()
  await page.keyboard.press("Escape")
  await openReplicas(page)
  await page.keyboard.press("Escape")
  await expect(button(page, "0 of 1 replica ready")).toBeFocused()
})

test("on a phone Roll back stays in the bar, and the other steps are in the menu", async ({
  page,
}) => {
  await page.setViewportSize(phone)
  await page.goto(crasher)
  await expect(button(page, "Roll back")).toBeVisible()
  await expect(button(page, "0 of 1 replica ready")).toBeHidden()
  await (await openMore(page)).getByRole("menuitem", { name: "Replicas" }).click()
  await expect(page.getByRole("dialog", { name: "Replicas" })).toContainText("0 of 1 replica ready")
  await page.keyboard.press("Escape")
  await expect(button(page, "More")).toBeFocused()
  await page.goto(report)
  const task = await openMore(page)
  await expect(task.getByRole("menuitem", { name: "Pause schedule" })).toBeVisible()
  await task.getByRole("menuitem", { name: "Run now" }).click()
  await expect(page.getByRole("dialog", { name: "Run nightly-report now" })).toBeVisible()
  await page.goto(pg)
  await (await openMore(page)).getByRole("menuitem", { name: "Back up now" }).click()
  await expect(page.getByRole("dialog", { name: "Back up pg now" })).toBeVisible()
})

test("on a phone the state of a failing service has the place of its address", async ({ page }) => {
  await page.setViewportSize(phone)
  await crasherHasSite(page)
  await page.goto(crasher)
  const [name, state] = [page.getByRole("heading", { level: 1 }), pageBar(page).getByRole("status")]
  await expect(state).toHaveText("Keeps crashing")
  const [above, below] = [await name.boundingBox(), await state.boundingBox()]
  expect(below?.y).toBeGreaterThan((above?.y ?? 0) + (above?.height ?? 0) - 1)
  await expect(pageBar(page).getByText("shop.example.com")).toBeHidden()
  await expect(
    (await openMore(page)).getByRole("menuitem", { name: /^Open website/ }),
  ).toBeVisible()
})

test("a schedule has no count of replicas, also while it fails", async ({ page }) => {
  await page.goto("/projects/billing/services/CronJob/invoice-run")
  await expect(button(page, "Run now")).toBeVisible()
  await expect(pageBar(page).getByRole("button", { name: /replica/ })).toHaveCount(0)
})

test("a person who may only view has no buttons for changes", async ({ page }) => {
  await readOnly(page)
  await page.goto(web)
  await expect(open(page)).toBeVisible()
  await expect(button(page, "Restart")).toHaveCount(0)
  const menu = await openMore(page)
  await expect(menu.getByRole("menuitem", { name: "YAML" })).toBeVisible()
  await expect(
    menu.getByRole("menuitem", { name: /Delete|Rename|Rebuild|Update image/ }),
  ).toHaveCount(0)
  await page.goto(crasher)
  await expect(page.getByRole("region", { name: "Service details" })).toBeVisible()
  await expect(button(page, "Roll back")).toHaveCount(0)
  await page.goto(pg)
  await expect(pageBar(page)).toContainText("pg-rw.lab.svc:5432")
  await expect(button(page, "Back up now")).toHaveCount(0)
  await expect(button(page, "Restart")).toHaveCount(0)
})

test("a resource with a title has its own name in the details", async ({ page }) => {
  await page.route(/\/api\/v1\/projects\/shop(\?.*)?$/, async (to) => {
    const response = await to.fetch()
    const body = (await response.json()) as Schemas.ProjectDocument
    const service = body.services.find((s) => s.kind === "Deployment" && s.name === "web")
    if (service) service.displayName = "Storefront"
    await to.fulfill({ response, json: body })
  })
  await page.goto(web)
  await expect(page.getByRole("heading", { level: 1, name: "Storefront" })).toBeVisible()
  const name = page.getByRole("term").filter({ hasText: "Kubernetes name" }).locator("..")
  await expect(name).toContainText("web")
})

test("tabs that do not fit lose their icons before they scroll", async ({ page }) => {
  const tabs = page.getByRole("tablist", { name: "Service sections" })
  const icon = tabs.getByRole("tab", { name: "Overview" }).locator("svg")
  const scrolls = page.getByRole("button", { name: "Show more tabs" })
  await page.setViewportSize({ width: 1440, height: 900 })
  await page.goto(web)
  await expect(icon).toBeVisible()
  await page.setViewportSize({ width: 860, height: 900 })
  await expect(icon).toBeHidden()
  await expect(scrolls).toHaveCount(0)
  await page.setViewportSize({ width: 1440, height: 900 })
  await expect(icon).toBeVisible()
})

test("a long name and a long domain leave the buttons on the page", async ({ page }) => {
  const host = "customer-notifications.production.eu-central-1.internal-platform.example.com"
  await page.route(/\/api\/v1\/projects\/shop(\?.*)?$/, async (to) => {
    const response = await to.fetch()
    const body = JSON.parse(
      (await response.text()).replaceAll('"shop.example.com"', `"${host}"`),
    ) as Schemas.ProjectDocument
    const service = body.services.find((s) => s.kind === "Deployment" && s.name === "web")
    if (service) service.displayName = "customer-notification-dispatcher-production-europe"
    await to.fulfill({ response, json: body })
  })
  for (const width of [1440, 860, 390]) {
    await page.setViewportSize({ width, height: 844 })
    await page.goto(web)
    await expect(pageBar(page).getByText(host)).toBeVisible()
    await expect(button(page, "More")).toBeInViewport({ ratio: 1 })
    if (width > 390) await expect(open(page)).toBeInViewport({ ratio: 1 })
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth),
    ).toBe(0)
  }
})
