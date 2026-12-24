import type { Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"

const overview = (page: Page) => page.getByRole("region", { name: "Overview", exact: true })

test("project settings links follow the visible sections and keep the footer in place", async ({
  page,
}) => {
  await page.goto("/projects/lab/settings")
  const nav = page.getByRole("navigation", { name: "Project settings" })
  const current = nav.locator('[aria-current="location"]')
  await expect(current).toHaveText("Overview")
  const footer = nav.locator('[data-slot="sidebar-footer"]')
  await expect
    .poll(() => footer.evaluate((node) => window.innerHeight - node.getBoundingClientRect().bottom))
    .toBeLessThan(32)
  for (const name of ["Builds", "All services", "Danger zone"]) {
    await nav.getByRole("link", { name, exact: true }).click()
    await expect(page.getByRole("region", { name, exact: true })).toBeInViewport()
    await expect(current).toHaveText(name)
  }
  await page.getByRole("main").evaluate((node) => node.scrollTo(0, 0))
  await expect(current).toHaveText("Overview")
})

test("choosing a settings section closes the phone menu", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 780 })
  await page.goto("/projects/lab/settings")
  await page.getByRole("button", { name: "Menu", exact: true }).click()
  const menu = page.getByRole("dialog")
  await menu.getByRole("link", { name: "Builds" }).click()
  await expect(menu).toBeHidden()
  await expect(page).toHaveURL(/#builds$/)
  await expect(page.getByRole("region", { name: "Builds", exact: true })).toBeInViewport()
})

test("project settings start with what the project has, and each row opens its list", async ({
  page,
}) => {
  await page.goto("/projects/shop/settings")
  await expect(overview(page)).toContainText("4 domains")
  await expect(overview(page)).toContainText("At least 27 GiB in total, 1 unused")
  for (const [row, inside] of [
    ["Domains", "api.shop.example.com"],
    ["Disks", "old-uploads"],
    ["Backups", "All objects in the namespace"],
    ["Recent changes", "shop-web:1.4.2"],
    ["Suggestions", "backup schedule"],
  ] as const) {
    await overview(page)
      .getByRole("button", { name: `View ${row}` })
      .click()
    const list = page.getByRole("dialog", { name: row })
    await expect(list).toContainText(inside)
    await list.getByRole("button", { name: "Close" }).click()
    await expect(list).toBeHidden()
  }
})

test("a row that loads or did not read shows no number, and its list says why", async ({
  page,
}) => {
  await page.route("**/api/v1/projects/shop", async (route) => {
    const response = await route.fetch()
    const project = (await response.json()) as Schemas.ProjectDocument
    const refused: Schemas.Status = {
      code: 403,
      reason: "Forbidden",
      message: "ingresses is forbidden",
      details: { kind: "ingresses", group: "networking.k8s.io" },
    }
    await route.fulfill({ response, json: { ...project, routes: [], errors: [refused] } })
  })
  await page.route("**/api/v1/projects/shop/timeline", () => new Promise(() => {}))
  await page.goto("/projects/shop/settings")
  const row = (name: string) =>
    overview(page).locator('[data-slot="card-row"]').filter({ hasText: name })
  await expect(row("Domains")).toContainText("You don't have permission to read this")
  await expect(row("Domains")).not.toContainText(/\d/)
  await expect(row("Recent changes")).toContainText("Loading")
  await expect(row("Recent changes")).not.toContainText(/\d|No recent changes/)
  await row("Domains").getByRole("button").click()
  await expect(page.getByRole("dialog", { name: "Domains" })).toContainText("Ingresses")
})

test("a runtime alert that cannot be read still has a row, and its list says so", async ({
  page,
}) => {
  const errors = [{ code: 500, reason: "InternalError", message: "the report has no results" }]
  await page.route("**/api/v1/projects/shop/alerts", (route) =>
    route.fulfill({ json: { items: [], errors } }),
  )
  await page.goto("/projects/shop/settings")
  await expect(overview(page)).toContainText("Couldn't read this")
  await overview(page).getByRole("button", { name: "View Runtime alerts" }).click()
  await expect(page.getByRole("dialog", { name: "Runtime alerts" })).toContainText("Details")
})
