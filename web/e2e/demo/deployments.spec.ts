import { expect, test } from "../fixtures"

test("a deployment is named by its change, and Compare lists the settings that differ", async ({
  page,
}) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=deployments")
  const rows = page.getByRole("region", { name: "Deployments" }).getByRole("listitem")
  await expect(rows.nth(0)).toContainText("Image updated")
  await expect(rows.nth(1)).toContainText("2 variables changed, Health check changed")
  await expect(rows.nth(2)).toContainText("First deployment")
  await expect(rows.nth(0)).toContainText("in use")
  await expect(rows.nth(0).getByRole("button")).toHaveCount(0)

  await rows.nth(2).getByRole("button", { name: "Compare" }).click()
  await expect(rows.nth(2).getByRole("row", { name: /^Variable NODE_ENV/ })).toContainText(
    "Not setproduction",
  )
  await expect(rows.nth(2).getByRole("row", { name: /^Image/ })).toContainText("1.4.1")
  await rows.nth(2).getByRole("button", { name: "View YAML diff" }).click()
  await expect(rows.nth(2)).toContainText("containerPort: 3000")

  await rows.nth(1).getByRole("button", { name: "Roll back to this version" }).click()
  await expect(page.getByRole("dialog", { name: "Roll back web to #2" })).toBeVisible()
})

test("a warning is listed with the cluster's message and the replica's logs", async ({ page }) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=deployments")
  const warnings = page.getByRole("region", { name: "Recent events" })
  await expect(warnings).toContainText("web failed to start and was retried 2 times")
  await expect(warnings).toContainText("Back-off restarting failed container web")

  await warnings.getByRole("button", { name: "See all events" }).click()
  await expect(page.getByRole("region", { name: "Events" })).toContainText("BackOff")
  await page.getByRole("button", { name: "See deployments" }).click()
  await warnings.getByRole("link", { name: "Logs of web-7c9d8-fghij" }).click()
  await expect(page).toHaveURL(/tab=logs&pod=web-7c9d8-fghij/)
})
