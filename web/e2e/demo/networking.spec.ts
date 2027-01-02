import type { Page, Route } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { answer as answerGateways } from "../api"
import { expect, test } from "../fixtures"

const url = "/projects/shop/services/Deployment/web?tab=networking"
const host = "www.shop.example.com"

type Found = Partial<Schemas.DomainCheck> & Partial<Pick<Schemas.RouteTraceView, "state">>

/** Answers the checks of web with www.shop.example.com as `found()` has it. */
async function answer(page: Page, found: () => Found) {
  await page.route("**/services/deployment/web/trace", async (route: Route) => {
    const response = await route.fetch()
    const trace = (await response.json()) as Schemas.ServiceTrace
    const { state, ...dns } = found()
    const routes = trace.routes.map((r) =>
      r.address === host && r.domain
        ? { ...r, state: state ?? r.state, domain: { ...r.domain, ...dns } }
        : r,
    )
    await route.fulfill({ response, json: { ...trace, routes } })
  })
}

test("a domain without a record is finished from its block", async ({ page }) => {
  await page.setViewportSize({ width: 860, height: 900 })
  let dns: Found = {}
  await answer(page, () => dns)
  await page.goto(url)
  const row = page.getByRole("listitem").filter({ hasText: host })
  await expect(row).toContainText("No DNS record found")
  const block = page.getByRole("group", { name: `DNS record for ${host}` })
  await expect(block).toContainText("Add this record at your DNS provider")
  for (const name of ["Copy name", "Copy value"])
    await expect(block.getByRole("button", { name })).toBeVisible()

  const name = block.getByText(host, { exact: true })
  await expect(name).toBeVisible()
  expect(
    await name.evaluate((node) => {
      const range = document.createRange()
      range.selectNodeContents(node)
      const rect = range.getBoundingClientRect()
      return rect.height <= parseFloat(getComputedStyle(node).lineHeight)
    }),
  ).toBe(true)

  dns = { state: "elsewhere", dns: "elsewhere", setup: "elsewhere", resolved: ["198.51.100.7"] }
  await block.getByRole("button", { name: "Check again" }).click()
  await expect(block).toContainText("Now 198.51.100.7")
  await expect(block).toContainText("203.0.113.10")

  dns = { state: "unknown", dns: "unknown", setup: "unknown" }
  await block.getByRole("button", { name: "Check again" }).click()
  await expect(block).toContainText("The cluster got no DNS result")
  await expect(row).not.toContainText("No DNS record found")

  dns = { state: "reachable", dns: "pointsHere", setup: "valid", resolved: ["203.0.113.10"] }
  await block.getByRole("button", { name: "Check again" }).click()
  await expect(block).toContainText("Record found")
})

test("a domain's check that was not read again keeps what the last one found", async ({ page }) => {
  await answer(page, () => ({}))
  await page.goto(url)
  const block = page.getByRole("group", { name: `DNS record for ${host}` })
  await expect(block).toContainText("Add this record at your DNS provider")
  await page.route("**/services/deployment/web/trace", (route) => route.abort())
  await block.getByRole("button", { name: "Check again" }).click()
  await expect(block.getByRole("status")).toContainText("Couldn't read the connection check", {
    timeout: 20_000,
  })
  await expect(block.getByRole("status")).not.toContainText("Checked just now")
  await expect(block).toContainText("Add this record at your DNS provider")
})

test("a new domain makes the service public from its own dialog, and Undo takes it back", async ({
  page,
}) => {
  await page.goto(url)
  const domains = page.getByRole("region", { name: "Domains" })
  await domains.getByRole("button", { name: "Add domain" }).click()
  const dialog = page.getByRole("dialog", { name: "Add domain" })
  await dialog.getByRole("textbox", { name: "Domain" }).fill("new.example.org")
  await expect(dialog).toContainText("add a record at your DNS provider")
  await expect(dialog).toContainText("Anyone can open the service at new.example.org.")
  await dialog.getByRole("button", { name: "Make public" }).click()
  await expect(dialog).toHaveCount(0)
  const added = domains.getByRole("listitem").filter({ hasText: "new.example.org" })
  await expect(added).toBeVisible()
  await expect(page.locator("[data-slot=draft-bar]")).toHaveCount(0)
  await page.getByRole("button", { name: "Undo" }).click()
  await expect(added).toHaveCount(0)
})

test("a domain's page has every setting, by keyboard on a phone", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto(url)
  await page.getByRole("link", { name: "shop.example.com", exact: true }).press("Enter")
  await expect(page.getByRole("heading", { name: "shop.example.com" })).toBeVisible()
  for (const name of [
    "HTTPS certificate",
    "Redirect",
    "Password protection",
    "Allowed IP addresses",
    "Error page",
  ])
    await expect(page.getByRole("button", { name: `Edit ${name}`, exact: true })).toBeEnabled()
  await expect(page.getByRole("button", { name: "Start maintenance" })).toBeEnabled()
  await page
    .getByRole("button", { name: "Actions for shop.example.com", exact: true })
    .press("Enter")
  for (const name of ["Edit domain", "Remove domain"])
    await expect(page.getByRole("menuitem", { name })).toBeEnabled()
  await page.keyboard.press("Escape")
  await page.getByRole("link", { name: "Networking", exact: true }).press("Enter")
  await expect(page.getByRole("region", { name: "Domains" })).toBeVisible()
})

test("a setting waits in the draft and is taken back on its row", async ({ page }) => {
  await page.goto(`${url}&domain=shop.example.com`)
  const access = page.getByRole("region", { name: "Who can open it" })
  await access.getByRole("button", { name: "Edit Password" }).click()
  const drawer = page.getByRole("dialog", { name: "Password" })
  await drawer.getByRole("radio", { name: "Ask for a password" }).click()
  await drawer.getByRole("textbox", { name: "Username" }).fill("preview")
  await drawer.getByRole("button", { name: "Generate" }).click()
  await expect(drawer.getByRole("textbox", { name: "Password" })).not.toHaveValue("")
  await drawer.getByRole("button", { name: "Add to changes" }).click()
  await expect(access).toContainText("Visitors need a password")
  await expect(access).toContainText("Changed")
  await access.getByRole("button", { name: "Undo Password" }).click()
  await expect(access).not.toContainText("Changed")
  await expect(access.getByRole("button", { name: "Edit Password" })).toBeVisible()
})

test("an allow list without the person's own address says so", async ({ page }) => {
  await page.route("**/api/v1/client-address", (route) =>
    route.fulfill({ json: { address: "198.51.100.24" } }),
  )
  await page.goto(`${url}&domain=shop.example.com`)
  await page.getByRole("button", { name: "Edit Allowed IP addresses" }).click()
  const drawer = page.getByRole("dialog", { name: "Allowed IP addresses" })
  await drawer.getByRole("radio", { name: "Only these IP addresses" }).click()
  const first = drawer.getByRole("textbox", { name: "IP address 1" })
  await expect(first).toHaveValue("198.51.100.24")
  await first.fill("203.0.113.0/24")
  await expect(drawer).toContainText("Your current IP 198.51.100.24 isn't in the list")
  await drawer.getByRole("button", { name: "Add my address" }).click()
  await expect(drawer.getByRole("textbox", { name: "IP address 2" })).toHaveValue("198.51.100.24")
  await expect(drawer).not.toContainText("isn't in the list")
})

test("Overview and Networking say the same about a domain", async ({ page }) => {
  await page.goto("/projects/shop/services/Deployment/web")
  await expect(page.getByRole("main").getByText("No DNS record found")).toBeVisible()
  await page.goto(url)
  await expect(page.getByRole("main").getByText("No DNS record found")).toBeVisible()
})

test("a chosen Gateway stays when the new domain does not fit", async ({ page }) => {
  await answerGateways(page, "listProjectGateways", ["shop"], {
    gateways: {
      items: [
        { namespace: "edge", name: "public", listeners: [{ name: "web", hostname: "*.a.test" }] },
      ],
    },
  })
  await page.goto(url)
  await page.getByRole("button", { name: "Add domain" }).click()
  const dialog = page.getByRole("dialog", { name: "Add domain" })
  const field = dialog.getByRole("textbox", { name: "Domain" })
  const route = dialog.getByRole("combobox", { name: "Route" })
  await field.fill("shop.a.test")
  await dialog.getByRole("button", { name: "Advanced" }).click()
  await route.click()
  await page.getByRole("option", { name: /edge\/public/ }).click()
  await field.fill("shop.b.test")
  await expect(route).toContainText("edge/public")
  await expect(dialog).toContainText("Choose another Gateway or Ingress")
  await expect(dialog.getByRole("button", { name: "Make public" })).toBeDisabled()
  await field.press("Enter")
  await route.click()
  await page.getByRole("option", { name: /Ingress/ }).click()
  await dialog.getByRole("button", { name: "Make public" }).click()
  await expect(dialog).toBeHidden()
})

test("a rule for Pods without labels says why it can't be added", async ({ page }) => {
  await page.route("**/network-policy/presets?*", (route) => route.fulfill({ json: { items: [] } }))
  await page.goto(url)
  await page.getByTestId("reach-add").click()
  await page.getByRole("menuitem", { name: "Isolate this service" }).click()
  await expect(page.getByRole("main")).toContainText("the Pods of web have no labels")
})

test("a failed domain check can be retried and a missing result is inconclusive", async ({
  page,
}) => {
  let failed = true
  await page.route("**/services/deployment/web/trace", async (route) => {
    if (failed) return route.fulfill({ status: 500, json: {} })
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), routes: [] } })
  })
  await page.goto(`${url}&domain=shop.example.com`)
  const state = page.getByRole("region", { name: "Status" })
  await expect(state).toContainText("Couldn't read the connection check", { timeout: 15000 })
  failed = false
  await state.getByRole("button", { name: "Check again" }).click()
  await expect(state).toContainText("Not confirmed")
})
