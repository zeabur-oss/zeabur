import type { Status, Timeline, WorkloadReleaseList } from "../../src/api/zeabur.ts"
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
  await expect(warnings).toContainText(
    "web keeps failing, so the cluster waits longer between retries (2 warnings)",
  )
  await expect(warnings).toContainText("Back-off restarting failed container web")

  await warnings.getByRole("button", { name: "See all events" }).click()
  await expect(page.getByRole("region", { name: "Events" })).toContainText("BackOff")
  await page.getByRole("button", { name: "See deployments" }).click()
  await warnings.getByRole("link", { name: "Logs of web-7c9d8-fghij" }).click()
  await expect(page).toHaveURL(/tab=logs&pod=web-7c9d8-fghij/)
})

test("events that could not be read are not taken for no warnings", async ({ page }) => {
  await page.route("**/services/deployment/web/timeline", async (route) => {
    const response = await route.fetch()
    const timeline = (await response.json()) as Timeline
    const unread: Status = {
      code: 403,
      reason: "Forbidden",
      message: "events.events.k8s.io is forbidden",
      details: { group: "events.k8s.io", kind: "events" },
    }
    await route.fulfill({ response, json: { ...timeline, items: [], errors: [unread] } })
  })
  await page.goto("/projects/shop/services/Deployment/web?tab=deployments")
  const warnings = page.getByRole("region", { name: "Recent events" })
  await expect(warnings).toContainText(
    "Couldn't read the history, so recent warnings may be missing",
  )
  await expect(warnings).not.toContainText("No recent warnings")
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
