import type { ProjectNamespace } from "../../src/api/zeabur.ts"
import { expect, test } from "../fixtures"

const web = "/projects/shop/services/Deployment/web"

test("a service's events are on Logs, a row for each cause", async ({ page }) => {
  await page.goto(`${web}?tab=logs`)
  await page
    .getByRole("group", { name: "Show", exact: true })
    .getByRole("button", { name: "Events" })
    .click()
  await expect(page).toHaveURL(/tab=logs&source=events/)
  const events = page.getByRole("region", { name: "Events" })
  await expect(events.getByRole("listitem")).toContainText("web-7c9d8-fghij")
  await expect(events).toContainText("Back-off restarting failed container web")
  await expect(events).toContainText("about one hour")
})

test("the old address of a replica's events still opens them", async ({ page }) => {
  await page.goto(`${web}?tab=deployments&mode=events&pod=web-7c9d8-abcde`)
  const events = page.getByRole("region", { name: "Events" })
  await expect(events).toContainText("No events for this replica in the last hour")
  await events.getByRole("button", { name: "Show all replicas" }).click()
  await expect(events).toContainText("web-7c9d8-fghij")
})

test("a person who may not read logs finds the events in the same place", async ({ page }) => {
  await page.route("**/api/v1/projects/shop/namespace", async (route) => {
    const response = await route.fetch()
    const namespace = (await response.json()) as ProjectNamespace
    const canReadLogs = { allowed: false, denied: true }
    await route.fulfill({ response, json: { ...namespace, canReadLogs } })
  })
  await page.goto(web)
  await page.getByRole("tab", { name: "Events" }).click()
  await expect(page.getByRole("region", { name: "Events" })).toContainText("Back-off restarting")
  await expect(page.getByRole("group", { name: "Show", exact: true })).toHaveCount(0)
})

test("a service's warning shows however many events the rest of the project has", async ({
  page,
}) => {
  // In a busy project the newest hundred events are all about other objects.
  await page.route(
    (url) => url.pathname === "/api/v1/projects/shop/events" && !url.searchParams.has("regarding"),
    (route) => route.fulfill({ json: { items: [], totalSize: 400 } }),
  )
  await page.goto(`${web}?tab=logs&source=events`)
  await expect(page.getByRole("region", { name: "Events" })).toContainText("Back-off restarting")
})
