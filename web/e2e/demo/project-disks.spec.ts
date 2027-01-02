import type { Locator } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { change } from "../api"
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
  await expect(drawer.getByRole("button", { name: "Save", exact: true })).toBeEnabled()
  await page.getByRole("button", { name: "Cancel" }).click()

  await table.getByRole("button", { name: "Delete old-uploads" }).click()
  const confirm = page.getByRole("dialog", { name: "Delete disk old-uploads" })
  await expect(confirm.getByRole("button", { name: "Delete disk" })).toBeDisabled()
  await confirm.getByRole("textbox").fill("old-uploads")
  await expect(confirm.getByRole("button", { name: "Delete disk" })).toBeEnabled()
})

test("a disk whose backups can't be restored is deleted with the offer to back up first", async ({
  page,
}) => {
  const at = "2026-10-26T02:00:00Z"
  const deletionOf = async (
    lastBackup: Schemas.LastBackup,
    backups: Partial<Schemas.BackupCoverage>,
  ) => {
    await page.unrouteAll()
    // The plan says what the newest backup is; the list of backups, whether to offer one.
    await page.route("**/api/v1/projects/shop/plan", async (route) => {
      const response = await route.fetch()
      const plan = (await response.json()) as Schemas.PlanResponse
      const deletion = plan.decision.deletion
      if (!deletion) throw new Error("the plan deletes nothing")
      const data = (deletion.data ?? []).map((facts) => ({ ...facts, lastBackup }))
      const decision = { ...plan.decision, deletion: { ...deletion, data } }
      await route.fulfill({ response, json: { ...plan, decision } })
    })
    await change(page, "getProjectBackups", ["shop"], (found) => ({
      ...found,
      coverage: found.coverage.map((c) =>
        c.target.name === "old-uploads" ? { ...c, ...backups } : c,
      ),
    }))
    await page.goto("/projects/shop/data")
    await page.getByRole("button", { name: "Delete old-uploads" }).click()
    return page.getByRole("dialog", { name: "Delete disk old-uploads" })
  }
  const first = (dialog: Locator) => dialog.getByRole("button", { name: "Back up first" })
  const good = await deletionOf({ type: "restorable", at }, { restorableTo: at })
  await expect(good).toContainText("Last backup Oct 26")
  await expect(first(good)).toHaveCount(0)
  const ran = await deletionOf({ type: "finished", at }, {})
  await expect(ran).toContainText(/Last backup finished .* but no restore point is listed/)
  await expect(first(ran)).toBeVisible()
  const none = await deletionOf({ type: "none" }, { points: [], backedUp: false })
  await expect(none).toContainText("No backup")
  await expect(first(none)).toBeVisible()
  const unread = await deletionOf({ type: "unread" }, { state: "unknown", points: [] })
  await expect(unread).toContainText("Couldn't read the backup records")
  await expect(unread).not.toContainText("No backup")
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
    const json = { ...(await response.json()), services: [], disks: [] }
    await route.fulfill({ response, json })
  })
  await page.goto("/projects/blog/data")
  await expect(page.getByRole("main")).toContainText("The disk list is incomplete")
  await expect(page.getByRole("main")).not.toContainText("This project has no disks")
})

test("a project without disks says where to add one", async ({ page }) => {
  await page.goto("/projects/internal-tools/data")
  await expect(page.getByRole("main")).toContainText("This project has no disks")
})
