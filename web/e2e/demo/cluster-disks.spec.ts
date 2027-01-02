import { claims } from "../api"
import { expect, test } from "../fixtures"

test("from a full server's warning, its disks are one click away", async ({ page }) => {
  await page.setViewportSize({ width: 860, height: 960 })
  await page.goto("/cluster")
  await page.getByRole("main").getByRole("link", { name: "View disks on vps-1" }).click()
  await expect(page).toHaveURL(/\/cluster\/disks\?server=vps-1$/)
  await page.setViewportSize({ width: 1280, height: 960 })
  const table = page.getByRole("main").getByRole("table")
  await expect(table.getByRole("row", { name: /old-uploads/ })).toContainText("shop")
  await expect(table.getByRole("row", { name: /redis/ })).toHaveCount(0)
})

test("every disk is in one table, and one no Pod uses is deleted", async ({ page }) => {
  await page.goto("/cluster/disks")
  const main = page.getByRole("main")
  const table = main.getByRole("table")
  await expect(page).toHaveTitle("Disks – Cluster – Zeabur")
  const component = table.getByRole("row", { name: /victoria-metrics/ })
  await expect(component).toContainText("Cluster component")
  await expect(component.getByRole("button")).toHaveCount(0)

  await main.getByRole("searchbox", { name: "Search disks" }).pressSequentially("redis")
  await expect(table.getByRole("row", { name: /old-uploads/ })).toHaveCount(0)
  await table.getByRole("button", { name: "View redis" }).click()
  await expect(page.getByRole("dialog").getByRole("textbox", { name: "Size" })).toBeVisible()
  await page.getByRole("button", { name: "Cancel" }).click()

  await main.getByRole("searchbox", { name: "Search disks" }).fill("")
  await main.getByRole("button", { name: /^No Pod using it/ }).click()
  await expect(table.getByRole("row", { name: /redis/ })).toHaveCount(0)
  await table.getByRole("button", { name: "View old-uploads" }).click()
  await page.getByRole("dialog").getByRole("button", { name: "Delete disk" }).click()
  const confirm = page.getByRole("dialog", { name: "Delete disk old-uploads" })
  await expect(confirm).toContainText("a scheduled job has no Pod, but may still need this disk.")
  await expect(confirm.getByRole("button", { name: "Delete disk" })).toBeDisabled()
  await confirm.getByRole("textbox").fill("old-uploads")
  const before = await claims(page, "shop")
  expect(before).toContain("old-uploads")
  expect(before).toContain("data-redis-0")
  await confirm.getByRole("button", { name: "Delete disk" }).click()
  await expect(table.getByRole("row", { name: /old-uploads/ })).toHaveCount(0)
  expect(await claims(page, "shop")).toEqual(before.filter((name) => name !== "old-uploads"))
})

const refusal = (kind: string) => ({
  apiVersion: "v1",
  kind: "Status",
  status: "Failure",
  message: `${kind} is forbidden`,
  reason: "Forbidden",
  code: 403,
  details: { kind },
})

test("without the right to list every disk, each project's are a link away", async ({ page }) => {
  await page.route(/\/api\/v1\/cluster\/disks$/, async (route) => {
    const response = await route.fetch()
    const disks = { error: refusal("persistentvolumeclaims") }
    await route.fulfill({ response, json: { ...(await response.json()), disks } })
  })
  await page.goto("/cluster/disks")
  const main = page.getByRole("main")
  await expect(main).toContainText("You don't have permission to list every disk in the cluster.")
  await expect(main.getByRole("table")).toHaveCount(0)
  await expect(main.getByRole("button", { name: "View disks on vps-1" })).toHaveCount(0)
  await main.getByRole("link", { name: "shop" }).click()
  await expect(page).toHaveURL(/\/projects\/shop\/data$/)
  await expect(page.getByRole("table").getByRole("row", { name: /old-uploads/ })).toBeVisible()
  await expect(page).toHaveTitle("Disks – Data – shop – Zeabur")
  await page.goto("/projects/shop/data?tab=backups")
  await expect(page).toHaveTitle("Backups – Data – shop – Zeabur")
  await page.route("**/api/v1/projects", (route) =>
    route.request().method() === "GET"
      ? route.fulfill({ status: 500, json: {} })
      : route.fallback(),
  )
  await page.goto("/cluster/disks")
  await expect(main).toContainText("You don't have permission to list every disk in the cluster.")
  await expect(main).toContainText("The request failed with HTTP 500.")
})

test("when the Pods could not be read, the page says so and not that a disk has none", async ({
  page,
}) => {
  await page.route(/\/api\/v1\/cluster\/disks$/, async (route) => {
    const response = await route.fetch()
    const body = await response.json()
    for (const disk of body.disks.items) for (const claim of disk.storage) delete claim.mounted
    const errors = [refusal("pods")]
    await route.fulfill({ response, json: { ...body, errors } })
  })
  await page.goto("/cluster/disks")
  const main = page.getByRole("main")
  await expect(main).toContainText("Viewing replicas needs more permissions.")
  const row = main.getByRole("table").getByRole("row", { name: /old-uploads/ })
  await expect(row).toBeVisible()
  await expect(row).not.toContainText("No Pod using it")
  await expect(main.getByRole("button", { name: /^No Pod using it/ })).toHaveCount(0)
})

test("a disk no Pod uses says since when, if the cluster records it", async ({ page }) => {
  const since = /No Pod using it\s*No Pod since \w+ \d+, \d{4}/
  const row = page
    .getByRole("main")
    .getByRole("table")
    .getByRole("row", { name: /old-uploads/ })
  await page.goto("/cluster/disks")
  await expect(row).toContainText(since)
  await page.goto("/projects/shop/data")
  await expect(row).toContainText(since)

  await page.route(/\/api\/v1\/cluster\/disks$/, async (route) => {
    const response = await route.fetch()
    const body = await response.json()
    for (const disk of body.disks.items) for (const claim of disk.storage) delete claim.unusedSince
    await route.fulfill({ response, json: body })
  })
  await page.goto("/cluster/disks")
  await expect(row).toContainText("No Pod using it")
  await expect(row).not.toContainText("since")
})

test("with one server there is nothing to filter by server", async ({ page }) => {
  await page.route(/\/api\/v1\/cluster\/nodes$/, async (route) => {
    // The page also asks with HEAD whether the cluster answers.
    if (route.request().method() !== "GET") return route.fallback()
    const response = await route.fetch()
    const body = await response.json()
    return route.fulfill({ response, json: { ...body, items: body.items.slice(0, 1) } })
  })
  await page.goto("/cluster/disks")
  const main = page.getByRole("main")
  await expect(main.getByRole("button", { name: /^No Pod using it/ })).toBeVisible()
  await expect(main.getByRole("button", { name: "vps-1", exact: true })).toHaveCount(0)
  await expect(main.getByRole("button", { name: "View disks on vps-1" })).toHaveCount(0)
})

test("an identical disk and server failure is explained once, distinct causes separately", async ({
  page,
}) => {
  let status = 500
  await page.route("**/api/v1/cluster/nodes", (route) =>
    route.request().method() === "GET"
      ? route.fulfill({ status: 500, json: {} })
      : route.fallback(),
  )
  await page.route("**/api/v1/cluster/disks", (route) => route.fulfill({ status, json: {} }))
  await page.goto("/cluster/disks")
  const main = page.getByRole("main")
  const failed = main.getByText("The request failed with HTTP 500.", { exact: true })
  await expect(failed).toBeVisible()
  status = 503
  await page.reload()
  await expect(main.getByText("The request failed with HTTP 503.", { exact: true })).toBeVisible()
  await expect(failed).toBeVisible()
})
