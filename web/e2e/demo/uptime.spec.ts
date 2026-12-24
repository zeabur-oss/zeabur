import type { Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"

const url = "/projects/shop/services/Deployment/web?tab=networking"

async function openCheck(page: Page, host: string) {
  await page.goto(url)
  await page.getByRole("button", { name: `Actions for ${host}`, exact: true }).click()
  await page.getByRole("menuitem", { name: "Uptime check" }).click()
  return page.getByRole("dialog", { name: `Uptime of ${host}` })
}

test("a checked domain shows its last day and can be left unchecked", async ({ page }) => {
  const drawer = await openCheck(page, "shop.example.com")
  await expect(drawer.getByRole("status")).toHaveText("Answers")
  await expect(drawer).toContainText("Answered 99.42% of checks")
  await expect(drawer).toContainText("A check failed in 1 of 48 half hours")
  await drawer.getByRole("button", { name: "Turn off" }).click()
  const plan = page.getByRole("dialog", { name: "Stop checking shop.example.com" })
  await expect(plan).toContainText("shop.example.com")
})

test("a check is turned on after one review, then waits for its first result", async ({ page }) => {
  const host = "www.shop.example.com"
  const drawer = await openCheck(page, host)
  await expect(drawer).toContainText("This domain isn't checked")
  await drawer.getByRole("button", { name: "Turn on" }).click()
  const plan = page.getByRole("dialog", { name: `Check whether ${host} answers` })
  await plan.getByRole("button", { name: /^Create/ }).click()
  await expect(drawer.getByRole("status")).toHaveText("Waiting for the first check")
  await expect(drawer.getByRole("button", { name: "Turn off" })).toBeVisible()
})

test("without the component the page offers to install it", async ({ page }) => {
  await page.route("**/api/v1/projects/shop/uptime?*", async (route) => {
    const response = await route.fetch()
    const uptime = (await response.json()) as Schemas.ProjectUptime
    await route.fulfill({ response, json: { ...uptime, health: "idle" } })
  })
  const drawer = await openCheck(page, "www.shop.example.com")
  await expect(
    drawer.getByRole("button", { name: "Install Prometheus Blackbox Exporter" }),
  ).toBeVisible()
  await expect(drawer.getByRole("button", { name: "Turn on" })).toHaveCount(0)
})
