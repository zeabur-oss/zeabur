import type { Page } from "@playwright/test"

import { expect, test } from "../fixtures"

const dock = (page: Page) => page.getByRole("region", { name: "Terminal" })
const services = (page: Page) =>
  dock(page).getByRole("navigation", { name: "Where to open a terminal" })
const connect = (page: Page) => dock(page).getByRole("button", { name: /Connect$/ })
const openDock = (page: Page) =>
  page
    .getByRole("navigation", { name: "Project sections" })
    .getByRole("button", { name: "Terminal" })
    .click()

test("a terminal opens in a replica of another service without leaving the page", async ({
  page,
}) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=variables")
  await openDock(page)
  await expect(services(page).getByRole("button", { name: "web" })).toHaveAttribute(
    "aria-current",
    "true",
  )
  await services(page).getByRole("button", { name: "api" }).click()
  await connect(page).nth(0).click()
  const tabs = dock(page).getByRole("tab")
  await expect(tabs).toHaveText([/^api k2m4p/])

  await dock(page).getByRole("button", { name: "New terminal", exact: true }).click()
  await services(page).getByRole("button", { name: "api" }).click()
  await connect(page).nth(1).click()
  await expect(tabs).toHaveText([/^api k2m4p/, /^api q8r1s/])
  await expect(tabs.last()).toHaveAttribute("aria-selected", "true")
  await expect(page).toHaveURL(/\/web\?tab=variables/)
})

test("a replica that does not run is listed and cannot be connected to", async ({ page }) => {
  await page.goto("/projects/shop/services/Deployment/worker")
  await openDock(page)
  const replicas = dock(page).getByRole("listitem")
  const crashing = replicas.filter({ hasText: "Keeps crashing" })
  await expect(crashing).toContainText("w2e5r")
  await expect(crashing.getByRole("button")).toHaveCount(0)
  await expect(replicas.filter({ hasText: "h7j6k" }).getByRole("button")).toBeEnabled()
})

test("a person who may not open a terminal reads why before connecting", async ({ page }) => {
  await page.route("**/api/v1/projects/shop/namespace", async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), readOnly: true } })
  })
  await page.goto("/projects/shop/services/Deployment/web")
  await openDock(page)
  await expect(dock(page)).toContainText(
    "You don't have permission to open a terminal here. Ask a project admin.",
  )
  await expect(dock(page).getByRole("listitem").first()).toBeVisible()
  await expect(connect(page)).toHaveCount(0)
})

test("kubectl is last and lists the terminals that run", async ({ page }) => {
  await page.route("**/api/v1/projects/shop/tools", (route) =>
    route.fulfill({
      json: {
        available: true,
        namespace: "zeabur-terminals",
        pods: [{ name: "zeabur-tools-a", ready: true }],
      },
    }),
  )
  await page.goto("/projects/shop/services/Deployment/web")
  await openDock(page)
  const kubectl = services(page).getByRole("button").last()
  await expect(kubectl).toHaveText("kubectl")
  await kubectl.click()
  await expect(dock(page).getByRole("button", { name: "Stop" })).toBeEnabled()
  await connect(page).click()
  await expect(dock(page).getByRole("tab", { name: "kubectl shop" })).toBeVisible()
})
