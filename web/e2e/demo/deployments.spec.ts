import type { WorkloadReleaseList } from "../../src/api/zeabur.ts"
import { expect, test } from "../fixtures"

test("a deployment is named by its change, and Compare lists the settings that differ", async ({
  page,
}) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=deployments")
  const rows = page.getByRole("region", { name: "Deployments" }).getByRole("listitem")
  await expect(rows.nth(0)).toContainText("Image updated")
  await expect(rows.nth(1)).toContainText("2 variables changed, health check changed")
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

test("nothing is compared while no release is known to run", async ({ page }) => {
  await page.route("**/services/deployment/web/releases", async (route) => {
    const response = await route.fetch()
    const list = (await response.json()) as WorkloadReleaseList
    const items = list.items.map((release) => ({ ...release, current: false, differences: [] }))
    await route.fulfill({ response, json: { ...list, items } })
  })
  await page.goto("/projects/shop/services/Deployment/web?tab=deployments")
  const rows = page.getByRole("region", { name: "Deployments" }).getByRole("listitem")
  await expect(rows.first().getByRole("button", { name: /^Roll back/ })).toBeVisible()
  await expect(rows.getByRole("button", { name: "Compare" })).toHaveCount(0)
})
