import type { Page, Route } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"

const url = "/projects/shop/services/Deployment/web?tab=networking"
const host = "www.shop.example.com"

/** Answers the checks of web with www.shop.example.com's DNS as `dns()` has it. */
async function answer(page: Page, dns: () => Partial<Schemas.DomainCheck>) {
  await page.route("**/services/deployment/web/trace", async (route: Route) => {
    const response = await route.fetch()
    const trace = (await response.json()) as Schemas.ServiceTrace
    const routes = trace.routes.map((r) =>
      r.address === host && r.domain ? { ...r, domain: { ...r.domain, ...dns() } } : r,
    )
    await route.fulfill({ response, json: { ...trace, routes } })
  })
}

test("a domain without a record is finished from its block", async ({ page }) => {
  let dns: Partial<Schemas.DomainCheck> = {}
  await answer(page, () => dns)
  await page.goto(url)
  const row = page.getByRole("listitem").filter({ hasText: host })
  await expect(row).toContainText("No DNS record found")
  const block = page.getByRole("group", { name: `DNS record for ${host}` })
  await expect(block).toContainText("Add this record at your DNS provider")
  for (const name of ["Copy name", "Copy value"])
    await expect(block.getByRole("button", { name })).toBeVisible()

  dns = { dns: "elsewhere", setup: "elsewhere", resolved: ["198.51.100.7"] }
  await block.getByRole("button", { name: "Check again" }).click()
  await expect(block).toContainText("Now 198.51.100.7")
  await expect(block).toContainText("203.0.113.10")

  dns = { dns: "unknown", setup: "unknown" }
  await block.getByRole("button", { name: "Check again" }).click()
  await expect(block).toContainText("Couldn't look up this domain")
  await expect(row).not.toContainText("No DNS record found")

  dns = { dns: "pointsHere", setup: "valid", resolved: ["203.0.113.10"] }
  await block.getByRole("button", { name: "Check again" }).click()
  await expect(block).toContainText("Record found")
})

test("a domain is added in a dialog that says what it still needs", async ({ page }) => {
  await page.goto(url)
  const domains = page.getByRole("region", { name: "Domains" })
  await domains.getByRole("button", { name: "Add domain" }).click()
  const dialog = page.getByRole("dialog", { name: "Add domain" })
  await dialog.getByRole("textbox", { name: "Domain" }).fill("new.example.org")
  await expect(dialog).toContainText("add a record at your DNS provider")
  await dialog.getByRole("button", { name: "Add to changes" }).click()
  await expect(dialog).toHaveCount(0)
  await expect(domains.getByRole("listitem").filter({ hasText: "new.example.org" })).toContainText(
    "New",
  )
})

test("every setting of a domain is in its menu, by keyboard on a phone", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto(url)
  await page
    .getByRole("button", { name: "Actions for shop.example.com", exact: true })
    .press("Enter")
  for (const name of [
    "Edit domain",
    "HTTPS certificate",
    "Redirect",
    "Maintenance and error pages",
  ])
    await expect(page.getByRole("menuitem", { name })).toBeEnabled()
  await expect(page.getByRole("menuitem", { name: "Remove domain" })).toBeEnabled()
  await page.getByRole("menuitem", { name: "Password and allowed IPs" }).press("Enter")
  await expect(page.getByRole("dialog")).toContainText("Ask for a password")
})

test("Overview and Networking say the same about a domain", async ({ page }) => {
  await page.goto("/projects/shop/services/Deployment/web")
  await expect(page.getByRole("main").getByText("No DNS record found")).toBeVisible()
  await page.goto(url)
  await expect(page.getByRole("main").getByText("No DNS record found")).toBeVisible()
})
