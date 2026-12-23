import { expect, test } from "../fixtures"

test("the cluster's events start with warnings, and filters stay in the address", async ({
  page,
}) => {
  await page.goto("/cluster/events")
  const main = page.getByRole("main")
  await expect(main).toContainText("BackOff")
  await expect(main).not.toContainText("SawCompletedJob")

  await page.getByRole("button", { name: "All", exact: true }).click()
  await expect(main).toContainText("SawCompletedJob")

  await page.getByRole("searchbox", { name: "Filter events" }).fill("multi-attach")
  await expect(page).toHaveURL(/q=multi-attach/)
  await expect(main).toContainText("FailedAttachVolume")
  await expect(main).not.toContainText("SawCompletedJob")

  await page.reload()
  await expect(page.getByRole("searchbox", { name: "Filter events" })).toHaveValue("multi-attach")
  await expect(main).not.toContainText("SawCompletedJob")
})

test("an event links to its service, and an empty list says how long events are kept", async ({
  page,
}) => {
  await page.goto("/cluster/events?namespace=shop&reason=Unhealthy")
  await expect(page.getByRole("link", { name: "worker", exact: true })).toHaveAttribute(
    "href",
    /\/projects\/shop\/services\/Deployment\/worker/,
  )

  await page.goto("/cluster/events?reason=Nothing")
  const main = page.getByRole("main")
  await expect(main).toContainText("one hour by default")
  await page.getByRole("button", { name: "Clear filters" }).click()
  await expect(main).toContainText("BackOff")
})

test("an empty list says when not every event was read", async ({ page }) => {
  await page.route("**/api/v1/cluster/events?*", async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), partial: true } })
  })
  await page.goto("/cluster/events?reason=Nothing")
  const main = page.getByRole("main")
  await expect(main).toContainText("No events match.")
  await expect(main).toContainText("some may be missing")
})

test("without the right to list events, the tab names it and the other tabs stay", async ({
  page,
}) => {
  await page.route("**/api/v1/cluster/events*", (route) =>
    route.fulfill({
      status: 403,
      contentType: "application/problem+json",
      json: { title: "Forbidden", status: 403 },
    }),
  )
  await page.goto("/cluster")
  await page.getByRole("tab", { name: "Events" }).click()
  await page.getByRole("button", { name: "Details" }).click()
  await expect(page.getByRole("main")).toContainText("list events.events.k8s.io")
  await expect(page.getByRole("button", { name: "Copy ClusterRole" })).toBeEnabled()
  await expect(page.getByRole("tab", { name: "Overview" })).toBeVisible()
})

test("only Refresh reads the events again", async ({ page }) => {
  let reads = 0
  page.on("request", (request) => {
    if (request.method() === "GET" && request.url().includes("/api/v1/cluster/events")) reads += 1
  })
  await page.goto("/cluster/events")
  await expect(page.getByRole("main")).toContainText("BackOff")
  const before = reads
  await page.getByRole("button", { name: "Refresh", exact: true }).click()
  await expect.poll(() => reads).toBe(before + 1)
})
