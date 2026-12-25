import type { Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"

const main = (page: Page) => page.getByRole("main")

test("the backups of a project are a tab with an address, and each row has one action", async ({
  page,
}) => {
  await page.goto("/projects/shop/data")
  await main(page).getByRole("tab", { name: "Backups" }).click()
  await expect(page).toHaveURL(/\/projects\/shop\/data\?tab=backups$/)
  // The Disks tab's table can still be there while the new tab loads.
  const table = main(page).getByRole("tabpanel", { name: "Backups" }).getByRole("table")
  await expect(table.getByRole("row", { name: /old-uploads/ })).toContainText("No backup")
  await expect(table.getByRole("button", { name: /^Restore/ })).not.toHaveCount(0)

  await table.getByRole("button", { name: "Start backups old-uploads" }).click()
  await expect(page.getByRole("dialog")).toContainText("old-uploads")
  await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click()

  await table.getByRole("link", { name: "orders" }).click()
  await page.goBack()
  await expect(main(page).getByRole("tab", { name: "Backups" })).toHaveAttribute(
    "aria-selected",
    "true",
  )
})

test("a stored backup of a disk no service uses restores into a new disk", async ({ page }) => {
  await page.route(/\/api\/v1\/projects\/shop\/backups$/, async (route) => {
    const response = await route.fetch()
    const read = (await response.json()) as Schemas.ProjectBackups
    const coverage = read.coverage.map((c) =>
      c.target.name === "old-uploads" ? { ...c, restorableTo: "2026-10-26T02:00:00Z" } : c,
    )
    await route.fulfill({ response, json: { ...read, coverage } })
  })
  await page.route("**/api/v1/projects/shop/volumes/old-uploads/restores", async (route) => {
    const stored: Schemas.VolumeRestores = {
      schedule: "old-uploads-backup",
      snapshots: [{ id: "a1b2", takenAt: "2026-10-26T02:00:00Z" }],
      restores: [],
      errors: [],
    }
    await route.fulfill({ json: stored })
  })
  await page.goto("/projects/shop/data?tab=backups")
  await main(page).getByRole("button", { name: "Restore old-uploads" }).click()
  const form = page.getByRole("dialog", { name: "Restore old-uploads" })
  await expect(form.getByRole("radio", { name: /current/i })).toBeDisabled()
  await expect(form).toContainText("Zeabur can't tell which service to stop first")
  await expect(form).not.toContainText("No service uses this disk")
  await expect(form.getByRole("button", { name: "Start restore" })).toBeEnabled()
})

test("backups that could not be read do not read as no backup", async ({ page }) => {
  await page.route(/\/api\/v1\/projects\/shop\/backups$/, async (route) => {
    await route.fulfill({
      status: 403,
      json: { type: "about:blank", title: "Forbidden", status: 403, detail: "forbidden" },
    })
  })
  await page.goto("/projects/shop/data?tab=backups")
  await expect(main(page)).toContainText("Not every backup could be read")
  const disk = main(page).getByRole("row", { name: /old-uploads/ })
  await expect(disk).toContainText("Can't tell")
  await expect(disk).not.toContainText("No backup")
})
