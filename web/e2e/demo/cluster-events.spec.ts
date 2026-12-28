import { expect, test } from "../fixtures"

const search = { name: "Search services and messages" }

test("the cluster's events start with warnings, and filters stay in the address", async ({
  page,
}) => {
  await page.goto("/cluster/events")
  const main = page.getByRole("main")
  await expect(main).toContainText("worker keeps restarting")
  await expect(main).not.toContainText("nightly-report")

  await page.getByRole("button", { name: "All", exact: true }).click()
  await expect(main).toContainText("nightly-report ended a run")

  await page.getByRole("searchbox", search).fill("multi-attach")
  await expect(page).toHaveURL(/q=multi-attach/)
  await expect(main).toContainText("couldn't set up storage")
  await expect(main).not.toContainText("nightly-report")

  await page.reload()
  await expect(page.getByRole("searchbox", search)).toHaveValue("multi-attach")
  await expect(main).not.toContainText("nightly-report")
})

test("a service that cannot pull its image has one row, which opens the service", async ({
  page,
}) => {
  await page.goto("/cluster/events?namespace=blog")
  const row = page.getByRole("main").getByRole("link", { name: /web can't pull its image/ })
  await expect(row).toHaveCount(1)
  await expect(row).toContainText("not found")
  await expect(row).toHaveAttribute("href", /\/projects\/blog\/services\/Deployment\/web/)
})

test("the search finds an event by its original reason", async ({ page }) => {
  await page.goto("/cluster/events?q=NodeNotSchedulable")
  const main = page.getByRole("main")
  await expect(main).toContainText("vps-2 takes no new replicas")
  await expect(main).not.toContainText("worker")

  await page.goto("/cluster/events?q=Nothing")
  await expect(main).toContainText("No events match")
  await expect(main).toContainText("about one hour")
  await page.getByRole("button", { name: "Clear filters" }).click()
  await expect(main).toContainText("worker keeps restarting")
})

test("an empty list says when not every event was read", async ({ page }) => {
  await page.route("**/api/v1/cluster/events?*", async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), partial: true } })
  })
  await page.goto("/cluster/events?q=Nothing")
  const main = page.getByRole("main")
  await expect(main).toContainText("None of the events that were read match")
  await expect(main).toContainText("This read stopped at 5,000 events")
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
  let failed = true
  await page.route("**/api/v1/cluster/roles/overview?*", (route) =>
    failed ? route.fulfill({ status: 500, json: {} }) : route.fallback(),
  )
  await page.goto("/cluster")
  await page.getByRole("tab", { name: "Events" }).click()
  // The overview has a "Details" button too.
  await expect(page.getByRole("main")).toContainText("You can't see the cluster's events")
  await page.getByRole("button", { name: "Details" }).click()
  await expect(page.getByRole("main")).toContainText("list events.events.k8s.io")
  await expect(page.getByText("Couldn't load the ClusterRole.")).toBeVisible()
  failed = false
  await page.getByRole("button", { name: "Try again" }).click()
  await page.getByRole("button", { name: "Copy ClusterRole" }).click()
  await expect(page.getByRole("button", { name: "Copied" })).toBeVisible()
  await expect(page.getByRole("tab", { name: "Overview" })).toBeVisible()
})

test("only Refresh reads the events again", async ({ page }) => {
  await page.clock.install()
  await page.goto("/cluster/events")
  const main = page.getByRole("main")
  await expect(main).toContainText("worker keeps restarting")
  const events = "**/api/v1/cluster/events*"
  const reads: string[] = []
  await page.route(events, (route) => {
    reads.push(route.request().method())
    return route.fulfill({
      json: { items: [], partial: false, totalSize: 0, kinds: [], namespaces: [], reasons: [] },
    })
  })
  await page.clock.runFor("02:00")
  expect(reads).toEqual([])
  await page.getByRole("button", { name: "Refresh", exact: true }).click()
  await expect(main).toContainText("No warnings in the last hour")
  expect(reads).toEqual(["GET"])
})

test("an empty warning check says how much was checked", async ({ page }) => {
  let partial = false
  await page.route("**/api/v1/cluster/events*", (route) =>
    route.fulfill({
      json: { items: [], partial, totalSize: 0, kinds: [], namespaces: [], reasons: [] },
    }),
  )
  await page.goto("/cluster/events")
  const main = page.getByRole("main")
  await expect(main).toContainText("No warnings in the last hour")
  partial = true
  await page.reload()
  await expect(main).toContainText("No warnings in the events that were read")
  await page.goto("/cluster/events?q=missing")
  await main.getByRole("button", { name: "Clear filters" }).click()
  await expect(main).toContainText("No warnings in the events that were read")
  await main.getByRole("button", { name: "All", exact: true }).click()
  await expect(main).toContainText("No events in the last hour")
})
