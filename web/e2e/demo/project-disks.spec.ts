import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"

test("the disks of a project are one page, with one action on each", async ({ page }) => {
  await page.goto("/projects/shop")
  await page.getByRole("link", { name: "Data", exact: true }).click()
  await expect(page).toHaveURL(/\/projects\/shop\/data$/)
  const table = page.getByRole("main").getByRole("table")
  await expect(table.getByRole("row", { name: /redis/ })).toContainText("of 2 GiB used")
  await expect(table.getByRole("row", { name: /old-uploads/ })).toContainText("No Pod using it")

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

test("a disk whose backups can't be restored is deleted with the offer to back up first", async ({
  page,
}) => {
  const succeeded: Schemas.BackupRun = {
    name: "old-uploads-1",
    outcome: "succeeded",
    provider: "k8up",
    targets: [{ kind: "volume", name: "old-uploads" }],
    finishedAt: "2026-10-26T02:00:00Z",
  }
  const deletionOf = async (backups: Partial<Schemas.BackupCoverage>) => {
    await page.unroute("**/api/v1/projects/shop/backups")
    await page.route("**/api/v1/projects/shop/backups", async (route) => {
      const response = await route.fetch()
      const found = (await response.json()) as Schemas.ProjectBackups
      const coverage = found.coverage.map((c) =>
        c.target.name === "old-uploads" ? { ...c, points: [succeeded], ...backups } : c,
      )
      await route.fulfill({ response, json: { ...found, coverage } })
    })
    await page.goto("/projects/shop/data")
    await page.getByRole("button", { name: "Delete old-uploads" }).click()
    return page.getByRole("dialog", { name: "Delete old-uploads" })
  }
  await expect(await deletionOf({ restorableTo: "2026-10-26T02:00:00Z" })).toContainText(
    "Its last backup is from",
  )
  const ran = await deletionOf({})
  await expect(ran).toContainText(/Its last backup ended .* Can't tell whether it can still be/)
  await expect(ran.getByRole("button", { name: "Back up first" })).toBeVisible()
  const none = await deletionOf({ points: [], backedUp: false })
  await expect(none).toContainText("This disk has no backup.")
  await expect(none.getByRole("button", { name: "Back up first" })).toBeVisible()
  await expect(await deletionOf({ state: "unknown", points: [] })).toContainText(
    "Can't tell whether this disk has a backup",
  )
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
  await expect(page.getByRole("main")).toContainText(
    "The disk list omits items from failed reads above",
  )
  await expect(page.getByRole("main")).not.toContainText("This project has no disks")
})

test("a project without disks says where to add one", async ({ page }) => {
  await page.goto("/projects/internal-tools/data")
  await expect(page.getByRole("main")).toContainText("This project has no disks")
})
