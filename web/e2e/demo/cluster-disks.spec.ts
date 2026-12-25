import { expect, test } from "../fixtures"

test("from a full server's warning, its disks are one click away", async ({ page }) => {
  await page.goto("/cluster")
  await page.getByRole("main").getByRole("link", { name: "View disks on vps-1" }).click()
  await expect(page).toHaveURL(/\/cluster\/disks\?server=vps-1$/)
  const table = page.getByRole("main").getByRole("table")
  await expect(table.getByRole("row", { name: /old-uploads/ })).toContainText("shop")
  await expect(table.getByRole("row", { name: /redis/ })).toHaveCount(0)
})

test("every disk is in one table, and one nothing uses can be deleted", async ({ page }) => {
  await page.goto("/cluster/disks")
  const main = page.getByRole("main")
  const table = main.getByRole("table")
  const component = table.getByRole("row", { name: /victoria-metrics/ })
  await expect(component).toContainText("Cluster component")
  await expect(component.getByRole("button")).toHaveCount(0)

  await main.getByRole("searchbox", { name: "Search disks" }).pressSequentially("redis")
  await expect(table.getByRole("row", { name: /old-uploads/ })).toHaveCount(0)
  await table.getByRole("button", { name: "View redis" }).click()
  await expect(page.getByRole("dialog").getByRole("textbox", { name: "Size" })).toBeVisible()
  await page.getByRole("button", { name: "Cancel" }).click()

  await main.getByRole("searchbox", { name: "Search disks" }).fill("")
  await main.getByRole("button", { name: /^Unused/ }).click()
  await expect(table.getByRole("row", { name: /redis/ })).toHaveCount(0)
  await table.getByRole("button", { name: "View old-uploads" }).click()
  await page.getByRole("dialog").getByRole("button", { name: "Delete disk" }).click()
  const confirm = page.getByRole("dialog", { name: "Delete old-uploads" })
  await expect(confirm.getByRole("button", { name: "Delete disk" })).toBeDisabled()
  await confirm.getByRole("checkbox").check()
  await expect(confirm.getByRole("button", { name: "Delete disk" })).toBeEnabled()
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
})

test("when what uses the disks was not all read, none is called unused", async ({ page }) => {
  await page.route(/\/api\/v1\/cluster\/disks$/, async (route) => {
    const response = await route.fetch()
    const body = await response.json()
    for (const disk of body.disks.items)
      if (disk.usedBy.type === "unused") disk.usedBy = { type: "other" }
    const errors = [refusal("pods")]
    await route.fulfill({ response, json: { ...body, unusedKnown: false, errors } })
  })
  await page.goto("/cluster/disks")
  const main = page.getByRole("main")
  await expect(main).toContainText("Zeabur can't tell which disks are unused.")
  await expect(main.getByRole("table").getByRole("row", { name: /old-uploads/ })).toBeVisible()
  await expect(main.getByRole("button", { name: /^Unused/ })).toHaveCount(0)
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
