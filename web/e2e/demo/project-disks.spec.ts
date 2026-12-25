import { expect, test } from "../fixtures"

test("the disks of a project are one page, with one action on each", async ({ page }) => {
  await page.goto("/projects/shop")
  await page.getByRole("link", { name: "Data", exact: true }).click()
  await expect(page).toHaveURL(/\/projects\/shop\/data$/)
  const table = page.getByRole("main").getByRole("table")
  await expect(table.getByRole("row", { name: /redis/ })).toContainText("of 2 GiB used")
  await expect(table.getByRole("row", { name: /old-uploads/ })).toContainText("Unused")

  await table.getByRole("button", { name: "Edit redis" }).click()
  const drawer = page.getByRole("dialog")
  await drawer.getByRole("textbox", { name: "Size" }).fill("4Gi")
  await drawer.getByRole("button", { name: "Review changes" }).click()
  await expect(page.getByRole("dialog", { name: "Change a disk of redis" })).toBeVisible()
  await page.getByRole("button", { name: "Cancel" }).click()

  await table.getByRole("button", { name: "Delete old-uploads" }).click()
  const confirm = page.getByRole("dialog", { name: "Delete old-uploads" })
  await expect(confirm.getByRole("button", { name: "Delete disk" })).toBeDisabled()
  await confirm.getByRole("checkbox").check()
  await expect(confirm.getByRole("button", { name: "Delete disk" })).toBeEnabled()
})

test("claims that could not be read are not reported as no disks", async ({ page }) => {
  await page.route(/\/api\/v1\/projects\/blog\/storage$/, async (route) => {
    const response = await route.fetch()
    const error = {
      apiVersion: "v1",
      kind: "Status",
      status: "Failure",
      reason: "Forbidden",
      code: 403,
      details: { kind: "persistentvolumeclaims" },
    }
    await route.fulfill({ response, json: { ...(await response.json()), claims: { error } } })
  })
  await page.route(/\/api\/v1\/projects\/blog$/, async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), services: [] } })
  })
  await page.goto("/projects/blog/data")
  await expect(page.getByRole("main")).toContainText("Not every disk could be read")
  await expect(page.getByRole("main")).not.toContainText("This project has no disks")
})

test("a project without disks says where to add one", async ({ page }) => {
  await page.goto("/projects/internal-tools/data")
  await expect(page.getByRole("main")).toContainText("This project has no disks")
})
