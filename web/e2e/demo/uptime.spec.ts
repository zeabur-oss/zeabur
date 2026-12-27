import type { Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"

async function openDomain(page: Page, host: string) {
  await page.goto("/projects/shop/services/Deployment/web?tab=networking")
  await page.getByRole("link", { name: host, exact: true }).click()
  await expect(page.getByRole("heading", { name: host, exact: true })).toBeVisible()
  return page.getByRole("region", { name: "Regular check" })
}

test("a checked domain shows its response times and each outage", async ({ page }) => {
  const check = await openDomain(page, "shop.example.com")
  await expect(page.getByRole("main")).toContainText("Answered 99.85% of checks")
  const outages = check.getByRole("list", { name: "Outages" })
  await expect(outages.getByRole("listitem").first()).toContainText("down for 4 minutes")
  await expect(outages.getByRole("listitem").first()).toContainText("Responded with 502")
  await expect(outages).toContainText("Timed out")
  await check.getByRole("button", { name: "24 hours" }).click()
  await expect(outages).not.toContainText("Timed out")
  await check.getByRole("button", { name: "Stop checking" }).click()
  await expect(page.getByRole("dialog", { name: "Stop checking shop.example.com" })).toContainText(
    "shop.example.com",
  )
})

test("an outage that lasts is the state of the domain", async ({ page }) => {
  const now = new Date("2026-10-26T09:00:00Z")
  await page.clock.setFixedTime(now)
  const start = new Date(now.getTime() - 13 * 60_000).toISOString()
  await page.route("**/api/v1/projects/shop/uptime?*", async (route) => {
    const response = await route.fetch()
    const uptime = (await response.json()) as Schemas.ProjectUptime
    const domains = uptime.domains.map((d) =>
      d.measured ? { ...d, measured: { ...d.measured, up: false } } : d,
    )
    await route.fulfill({ response, json: { ...uptime, domains } })
  })
  await page.route("**/api/v1/projects/shop/uptime/history?*", async (route) => {
    const response = await route.fetch()
    const history = (await response.json()) as Schemas.UptimeHistory
    const outage: Schemas.UptimeOutage = { start, reason: { type: "status", status: 502 } }
    await route.fulfill({ response, json: { ...history, outages: [outage, ...history.outages] } })
  })
  await openDomain(page, "shop.example.com")
  const state = page.getByRole("region", { name: "Status" })
  await expect(state).toContainText("Not reachable")
  await expect(state).toContainText("Responded with 502, down for 13 minutes")
  await expect(state.getByRole("link", { name: "View logs" })).toBeVisible()
})

test("a check starts after one review, then waits for its first result", async ({ page }) => {
  const host = "www.shop.example.com"
  const check = await openDomain(page, host)
  await check.getByRole("button", { name: "Start checking" }).click()
  const plan = page.getByRole("dialog", { name: `Check whether ${host} answers` })
  await plan.getByRole("button", { name: /^Create/ }).click()
  await expect(check).toContainText("Waiting for the first check")
  await expect(check.getByRole("button", { name: "Stop checking" })).toBeVisible()
})

test("without the component the page offers to install it", async ({ page }) => {
  await page.route("**/api/v1/projects/shop/uptime?*", async (route) => {
    const response = await route.fetch()
    const uptime = (await response.json()) as Schemas.ProjectUptime
    await route.fulfill({ response, json: { ...uptime, health: "idle" } })
  })
  const check = await openDomain(page, "www.shop.example.com")
  await expect(
    check.getByRole("button", { name: "Install Prometheus Blackbox Exporter" }),
  ).toBeVisible()
  await expect(check.getByRole("button", { name: "Start checking" })).toHaveCount(0)
})
