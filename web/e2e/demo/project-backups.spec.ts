import type { Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"
import { planAndApply } from "../full/members.ts"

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

const k8up = (kind: string, name: string, spec: object) => ({
  op: "create",
  object: { apiVersion: "k8up.io/v1", kind, metadata: { name }, spec },
})

test("a backup of a disk in an earlier place names it and can't be restored", async ({ page }) => {
  await page.route("**/api/v1/projects/shop/volumes/data-redis-0/restores", async (route) => {
    const response = await route.fetch()
    const read = (await response.json()) as Schemas.VolumeRestores
    const [newest, ...rest] = read.snapshots
    if (!newest) throw new Error("the demo has no backup of the disk")
    const repository = "s3:https://old.test/backups"
    const snapshots = [{ ...newest, repository, elsewhere: true }, ...rest]
    await route.fulfill({ response, json: { ...read, snapshots } })
  })
  await page.route("**/api/v1/projects/shop/volumes/*/users", (route) =>
    route.fulfill({ json: { items: [], errors: [] } }),
  )
  await page.goto("/projects/shop/services/StatefulSet/redis?tab=settings")
  await page.getByRole("button", { name: "Restore", exact: true }).click()
  const form = page.getByRole("dialog", { name: "Restore redis" })
  await form.getByRole("checkbox").click()
  const start = form.getByRole("button", { name: "Clear and restore" })
  await expect(start).toBeEnabled()

  await form.getByRole("combobox").click()
  await page.getByRole("option").first().click()
  await expect(form).toContainText("This backup is in https://old.test/backups")
  await expect(start).toBeDisabled()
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
  await page.goto("/projects/shop/data?tab=backups")
  const stored = await planAndApply(page, "shop", [
    k8up("Schedule", "old-uploads-backup", {
      backend: {
        repoPasswordSecretRef: { name: "old-uploads-backup", key: "RESTIC_PASSWORD" },
        s3: { endpoint: "https://s3.test", bucket: "backups" },
      },
      backup: { schedule: "0 3 * * *" },
    }),
    k8up("Snapshot", "a1b2c3d4", {
      id: "a1b2c3d4",
      date: "2026-10-26T02:00:00Z",
      repository: "s3:https://s3.test/backups",
      paths: ["/data/old-uploads"],
    }),
  ])
  expect(stored.status, JSON.stringify(stored.body)).toBe(200)

  await page.reload()
  await main(page).getByRole("button", { name: "Restore old-uploads" }).click()
  const form = page.getByRole("dialog", { name: "Restore old-uploads" })
  const name = await form.getByRole("textbox").inputValue()
  await form.getByRole("button", { name: "Start restore" }).click()
  const plan = page.getByRole("dialog", { name: "New disk from a backup point of old-uploads" })
  await plan.getByRole("button", { name: "Start restore" }).click()
  await expect(plan).toHaveCount(0)

  await page.reload()
  await expect(main(page)).toContainText(`Creating ${name}`)
  await expect(main(page).getByRole("row", { name })).toContainText("No Pod using it")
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
