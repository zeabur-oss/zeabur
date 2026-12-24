import { expect, test } from "../fixtures"

test("KEDA's hours show in the settings and can be changed", async ({ page }) => {
  await page.goto("/projects/payments/services/Deployment/webhooks?tab=settings")
  const settings = page.locator("#compute")
  await expect(settings).toContainText("KEDA keeps it between 2 and 8.")
  await expect(settings).toContainText("Monday to Friday, 09:00 to 18:00 (Asia/Taipei): 4 replicas")
  await expect(settings).toContainText("On events from rabbitmq")
  await expect(settings.getByRole("textbox", { name: "Replicas" })).toHaveCount(0)

  await settings.getByRole("button", { name: "Edit Replicas" }).click()
  const drawer = page.getByRole("dialog")
  await drawer.getByLabel("To", { exact: true }).fill("02:00")
  await expect(drawer).toContainText("On the next day.")
  await drawer.getByLabel("Most replicas").fill("3")
  await drawer.getByRole("button", { name: "Add to changes" }).click()
  await expect(drawer).toContainText("Enter a whole number from 4 to 1000.")
  await drawer.getByLabel("Most replicas").fill("10")
  await drawer.getByRole("button", { name: "Add to changes" }).click()
  await expect(settings).toContainText("KEDA keeps it between 2 and 10.")
  await expect(settings).toContainText("09:00 to 02:00 the next day")
})

test("a service gets its first hours", async ({ page }) => {
  await page.goto("/projects/payments/services/Deployment/api?tab=settings")
  const settings = page.locator("#compute")
  await settings.getByRole("button", { name: "Edit More replicas at some hours" }).click()
  await page.getByRole("dialog").getByRole("button", { name: "Add to changes" }).click()
  await expect(settings).toContainText("KEDA keeps it between 3 and 4.")
})

test("a service that KEDA stopped says so", async ({ page }) => {
  await page.goto("/projects/analytics/services/Deployment/rollup-daily")
  await expect(page.getByText("0 for now. KEDA starts it")).toBeVisible()
  await page.goto("/projects/analytics/services/Deployment/rollup-daily?tab=settings")
  const settings = page.locator("#compute")
  await settings.getByRole("button", { name: "Edit Replicas" }).click()
  await page.getByRole("button", { name: /^Remove Every day/ }).click()
  await page.getByRole("dialog").getByRole("button", { name: "Add to changes" }).click()
  await expect(settings).toContainText("KEDA no longer changes the replicas.")
})
