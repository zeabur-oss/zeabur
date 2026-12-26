import type { Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { change } from "../api.ts"
import { expect, test } from "../fixtures"

test("a deleted project is restored from its row, without naming a backup", async ({ page }) => {
  await page.goto("/cluster/backups")
  const projects = page.getByRole("region", { name: "Projects" })
  await expect(projects.getByRole("row", { name: /wiki/ })).toContainText("Deleted")
  await projects.getByRole("button", { name: "Restore wiki" }).click()
  const form = page.getByRole("dialog", { name: "Restore wiki" })
  await expect(form).toContainText("under its own name")
  await form.getByRole("button", { name: "Start restore" }).click()

  const plan = page.getByRole("dialog", { name: "Restore wiki from backup" })
  await plan.getByRole("button", { name: "Start restore" }).click()
  await expect(plan).toHaveCount(0)
  await page.reload()
  await expect(page.getByRole("region", { name: "Restore", exact: true })).toContainText(
    "Restoring wiki",
  )
})

test("the restore form names the data that will not come back", async ({ page }) => {
  await page.goto("/cluster/backups")
  const projects = page.getByRole("region", { name: "Projects" })
  await expect(projects.getByRole("row", { name: /^shop/ })).toContainText("sessions")
  await projects.getByRole("button", { name: "Restore shop" }).click()
  await expect(page.getByRole("dialog")).toContainText("The data of sessions won't come back")
})

test("a backup of the history can be downloaded and restored from", async ({ page }) => {
  await page.goto("/cluster/backups")
  const history = page.getByRole("region", { name: "History" })
  await history.getByRole("button", { name: "Show older entries" }).click()
  await history
    .getByRole("button", { name: /^Actions for/ })
    .last()
    .click()
  await expect(page.getByRole("menuitem", { name: "Download backup" })).toBeVisible()
  await page.getByRole("menuitem", { name: "Restore from this backup" }).click()
  const form = page.getByRole("dialog")
  await form.getByRole("combobox").first().click()
  await page.getByRole("option", { name: "shop", exact: true }).click()
  await expect(form.getByRole("button", { name: "Start restore" })).toBeEnabled()
})

test("a backup can be run now although the last one failed", async ({ page }) => {
  await page.goto("/cluster/backups")
  const settings = page.getByRole("region", { name: "Settings", exact: true })
  await settings.getByRole("button", { name: "Back up now" }).click()
  await expect(page.getByRole("dialog")).toContainText("Back up now")
})

test("without Velero the storage locations of other backups can still be managed", async ({
  page,
}) => {
  await page.route("**/api/v1/cluster/backups", async (route) => {
    if (route.request().method() !== "GET") return route.fallback()
    const response = await route.fetch()
    const error = { code: 404, reason: "NotFound", message: "Velero is not installed" }
    await route.fulfill({ response, json: { ...(await response.json()), error } })
  })
  await page.goto("/cluster/backups")
  const locations = page.getByRole("region", { name: "Storage locations" })
  await expect(locations.getByRole("button", { name: "Add storage location" })).toBeEnabled()
})

test("a chosen backup that is gone is not replaced by another", async ({ page }) => {
  let gone = ""
  await change(page, "listClusterBackupProjects", [], (body) => ({
    ...body,
    items: body.items.map((row) => ({
      ...row,
      points: row.points.filter((point) => point.backup !== gone),
    })),
  }))
  await page.clock.install()
  await page.goto("/cluster/backups")
  const projects = page.getByRole("region", { name: "Projects" })
  await projects.getByRole("button", { name: "Restore shop" }).click()
  const form = page.getByRole("dialog")
  const backup = form.getByRole("combobox", { name: "Restore to when" })
  await backup.click()
  await page.getByRole("option").last().click()
  await expect(form.getByRole("button", { name: "Start restore" })).toBeEnabled()

  const { items } = await (await page.request.get("/api/v1/cluster/backups/projects")).json()
  gone = items.find((row: { project: string }) => row.project === "shop").points.at(-1).backup
  await page.clock.fastForward(61_000)
  await expect(form).toContainText("This backup is gone. Choose another one.")
  await expect(backup).toContainText("Choose a backup")
  await expect(form.getByRole("button", { name: "Start restore" })).toBeDisabled()
})

for (const fsBackup of [true, false])
  test(`restoring says what is known of the disks' files, file backup ${fsBackup}`, async ({
    page,
  }) => {
    await change(page, "listClusterBackupProjects", [], (body) => ({
      ...body,
      items: body.items.map((row) => ({
        ...row,
        points: row.points.map((point) => ({ ...point, fsBackup })),
      })),
    }))
    await page.goto("/cluster/backups")
    await page.getByRole("button", { name: "Restore shop" }).click()
    const form = page.getByRole("dialog")
    const lost = form.getByText("The files on disks may not come back")
    const unsure = form.getByText("Can't tell which disks' files are in this backup.")
    await expect(fsBackup ? unsure : lost).toBeVisible()
    await expect(fsBackup ? lost : unsure).toHaveCount(0)
  })

/** The page with the project `lab` restored as a copy of `blog`. */
async function restoredCopy(page: Page, outcome: Schemas.BackupOutcome = "succeeded") {
  await page.route("**/api/v1/cluster/backups", async (route) => {
    if (route.request().method() !== "GET") return route.fallback()
    const response = await route.fetch()
    const data = (await response.json()) as Schemas.ClusterBackups
    const restores = "items" in data.restores ? data.restores.items : []
    Object.assign(restores[0] ?? {}, { into: "lab", outcome })
    await route.fulfill({ response, json: data })
  })
}

test("a restore that failed in part is not said to have restored the project", async ({ page }) => {
  await restoredCopy(page, "partiallyFailed")
  await page.goto("/cluster/backups")
  const history = page.getByRole("region", { name: "History" })
  await expect(history).toContainText("Restored part of lab from the backup of")
  await expect(history).not.toContainText("Restored lab from")
})

test("a finished copy leaves the domains and addresses to the person", async ({ page }) => {
  await restoredCopy(page)
  await page.goto("/cluster/backups")
  const restored = page.getByRole("region", { name: "Restore", exact: true })
  await expect(restored).toContainText("Domains stay on blog")
  await expect(restored).toContainText(
    "Services in lab may still use the original project's addresses",
  )
  await expect(restored.getByRole("button", { name: "Bring domains back" })).toHaveCount(0)
  await restored.getByRole("link", { name: "Open original project" }).click()
  await expect(page).toHaveURL(/\/projects\/blog$/)
})

test("a project back under its own name can bring its domains back", async ({ page }) => {
  await page.goto("/cluster/backups")
  await page.getByRole("button", { name: "Bring domains back" }).click()
  await expect(page.getByRole("dialog", { name: "Bring domains back to blog" })).toBeVisible()
})
