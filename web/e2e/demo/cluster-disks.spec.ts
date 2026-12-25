import type { ClusterClaimList } from "../../src/api/zeabur.ts"
import { expect, test } from "../fixtures"

test("from a full server's warning, its disks are one click away", async ({ page }) => {
  await page.goto("/cluster")
  await page.getByRole("main").getByRole("link", { name: "View disks on vps-1" }).click()
  await expect(page).toHaveURL(/\/cluster\/disks\?server=vps-1$/)
  const table = page.getByRole("main").getByRole("table")
  await expect(table.getByRole("row", { name: /old-uploads/ })).toContainText("shop")
  await expect(table.getByRole("row", { name: /redis/ })).toHaveCount(0)
})

test("every disk is in one table, and one nothing uses is deleted", async ({ page }) => {
  await page.goto("/cluster/disks")
  const main = page.getByRole("main")
  const table = main.getByRole("table")
  const component = table.getByRole("row", { name: /victoria-metrics/ })
  await expect(component).toContainText("Cluster component")
  await expect(component.getByRole("button")).toHaveCount(0)

  await main.getByRole("searchbox", { name: "Search disks" }).pressSequentially("redis")
  await expect(table.getByRole("row", { name: /old-uploads/ })).toHaveCount(0)
  await table.getByRole("button", { name: "Edit redis" }).click()
  await expect(page.getByRole("dialog").getByRole("textbox", { name: "Size" })).toBeVisible()
  await page.getByRole("button", { name: "Cancel" }).click()

  await main.getByRole("searchbox", { name: "Search disks" }).fill("")
  await main.getByRole("button", { name: /^Unused/ }).click()
  await expect(table.getByRole("row", { name: /redis/ })).toHaveCount(0)
  await table.getByRole("button", { name: "Delete old-uploads" }).click()
  const confirm = page.getByRole("dialog", { name: "Delete old-uploads" })
  await expect(confirm.getByRole("button", { name: "Delete disk" })).toBeDisabled()
  await confirm.getByRole("checkbox").check()
  await confirm.getByRole("button", { name: "Delete disk" }).click()
  await expect(table.getByRole("row", { name: /old-uploads/ })).toHaveCount(0)
  const { items } = (await (
    await page.request.get("/api/v1/cluster/claims")
  ).json()) as ClusterClaimList
  const shop = items.filter((claim) => claim.namespace === "shop").map((claim) => claim.name)
  expect(shop).toContain("data-redis-0")
  expect(shop).not.toContain("old-uploads")
})

test("a list that misses disks says so", async ({ page }) => {
  await page.route(/\/api\/v1\/cluster\/claims$/, async (route) => {
    const response = await route.fetch()
    const error = {
      apiVersion: "v1",
      kind: "Status",
      status: "Failure",
      reason: "Forbidden",
      code: 403,
      details: { kind: "persistentvolumeclaims" },
    }
    await route.fulfill({ response, json: { ...(await response.json()), errors: [error] } })
  })
  await page.goto("/cluster/disks")
  await expect(page.getByRole("main")).toContainText("Not every disk could be read")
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
  await expect(main.getByRole("button", { name: /^Unused/ })).toBeVisible()
  await expect(main.getByRole("button", { name: "vps-1", exact: true })).toHaveCount(0)
  await expect(main.getByRole("button", { name: "View disks on vps-1" })).toHaveCount(0)
})
