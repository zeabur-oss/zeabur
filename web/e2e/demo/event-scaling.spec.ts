import type { Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"

const settingsOf = (page: Page) => page.locator("#compute")

/** The cluster has no component that changes the number by time. */
const missing = (page: Page) =>
  page.route("**/projects/payments/scaling", async (route) => {
    const response = await route.fetch()
    const body = (await response.json()) as Schemas.ProjectScaling
    const error = { code: 404, reason: "NotFound", message: "not found" }
    await route.fulfill({ response, json: { ...body, items: [], error } })
  })

test("the number of replicas is one field, and the hours are under it", async ({ page }) => {
  await page.goto("/projects/payments/services/Deployment/webhooks?tab=settings")
  const settings = settingsOf(page)
  const replicas = settings.getByRole("textbox", { name: "Replicas" })
  await expect(replicas).toHaveValue("2")
  await expect(settings).toContainText("Monday to Friday, 09:00 to 18:00")
  await expect(settings).toContainText("Up to 8 replicas when rabbitmq asks for more")

  await replicas.fill("0")
  await expect(settings).toContainText("The service stops outside the hours below")
  await replicas.fill("3")

  await settings.getByRole("button", { name: "Edit By time of day" }).click()
  const drawer = page.getByRole("dialog")
  await expect(drawer).toContainText("3 replicas run at other times")
  await drawer.getByLabel("End", { exact: true }).fill("02:00")
  await expect(drawer.getByLabel("End (next day)")).toHaveValue("02:00")
  await drawer.getByLabel("Maximum replicas").fill("3")
  await drawer.getByRole("button", { name: "Add to changes" }).click()
  await expect(drawer).toContainText("Enter a whole number from 4 to 1000.")
  await drawer.getByLabel("Maximum replicas").fill("10")
  await drawer.getByRole("button", { name: "Add to changes" }).click()
  await expect(settings).toContainText("Up to 10 replicas")
  await expect(settings).toContainText("09:00 to 02:00 the next day")
})

test("hours that overlap say how many replicas run", async ({ page }) => {
  await page.goto("/projects/payments/services/Deployment/webhooks?tab=settings")
  await settingsOf(page).getByRole("button", { name: "Edit By time of day" }).click()
  const drawer = page.getByRole("dialog")
  await drawer.getByRole("button", { name: "Add hours" }).click()
  await drawer.getByLabel("Replicas", { exact: true }).last().fill("6")
  await expect(drawer).toContainText("These hours overlap others, so up to 6 replicas run.")
})

test("a service gets its first hours, in a time zone from the list", async ({ page }) => {
  await page.goto("/projects/payments/services/Deployment/api?tab=settings")
  const settings = settingsOf(page)
  await settings.getByRole("button", { name: "Add hours" }).click()
  const drawer = page.getByRole("dialog")
  const zone = drawer.getByRole("combobox", { name: "Time zone" })
  await zone.fill("Lisbon")
  await page.getByRole("option", { name: "Europe/Lisbon" }).click()
  await drawer.getByRole("button", { name: "Add to changes" }).click()
  await expect(settings).toContainText("(Europe/Lisbon), 4 replicas")
  await page.getByRole("button", { name: "Review changes", exact: true }).click()
  const plan = page.getByRole("dialog")
  await expect(plan).toContainText("3 replicas run at other times")
  await plan.getByRole("button", { name: "Create", exact: true }).click()
  await expect(settings).toContainText("Not in effect yet")
})

test("a missing component is installed along with the first hours", async ({ page }) => {
  await missing(page)
  await page.goto("/projects/payments/services/Deployment/api?tab=settings")
  const settings = settingsOf(page)
  await settings.getByRole("button", { name: "Add hours" }).click()
  const drawer = page.getByRole("dialog")
  await expect(drawer).toContainText("KEDA is installed as well.")
  const plan = page.waitForRequest((r) => /components\/keda\/plan/.test(r.url()))
  await drawer.getByRole("button", { name: "Install and add" }).click()
  await plan
  await expect(settings).toContainText("Monday to Friday, 09:00 to 18:00")
})

test("a service that is stopped outside its hours says so", async ({ page }) => {
  await page.goto("/projects/analytics/services/Deployment/rollup-daily")
  await expect(
    page.getByText("0 for now. The service starts during its scheduled hours"),
  ).toBeVisible()
  await page.goto("/projects/analytics/services/Deployment/rollup-daily?tab=settings")
  const settings = settingsOf(page)
  await settings.getByRole("button", { name: "Edit By time of day" }).click()
  await page.getByRole("button", { name: /^Remove Every day/ }).click()
  await page.getByRole("dialog").getByRole("button", { name: "Add to changes" }).click()
  await expect(settings).toContainText("The replica count above then applies at all times")
})
