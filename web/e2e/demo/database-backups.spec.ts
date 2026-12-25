import type { Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"

const backups = (page: Page) => page.getByRole("region", { name: "Backups" })

test("a restore over a volume starts only once the person confirms that its files go", async ({
  page,
}) => {
  await page.goto("/projects/shop/services/StatefulSet/redis?tab=settings")
  await page.getByRole("button", { name: "Restore", exact: true }).click()
  const form = page.getByRole("dialog", { name: "Restore redis" })
  // A StatefulSet cannot switch to a new volume, so only the current one is left to choose.
  await expect(form.getByRole("radio", { name: /A new disk/ })).toBeDisabled()
  const start = form.getByRole("button", { name: "Clear and restore" })
  await expect(start).toBeDisabled()
  await form.getByRole("checkbox").click()
  await expect(start).toBeEnabled()
  await start.click()
  await expect(page.getByRole("dialog")).toContainText("redis stops and can't be used meanwhile")
})

test("backups that could not be read do not read as no backup", async ({ page }) => {
  await page.route("**/api/v1/projects/lab/databases", async (route) => {
    const response = await route.fetch()
    const list = (await response.json()) as Schemas.ProjectDatabases
    const items = list.items.map((db): Schemas.Database =>
      db.name === "pg"
        ? {
            ...db,
            backups: { ready: true, runs: [], schedules: [], standing: { state: "unknown" } },
          }
        : db,
    )
    await route.fulfill({ response, json: { ...list, items } })
  })
  await page.goto("/projects/lab/databases/postgresql/pg?tab=backups")
  await expect(backups(page)).toContainText("Can't tell how backups stand")
  await expect(page.getByRole("main")).not.toContainText(/No backup/)
  await expect(backups(page).getByRole("button", { name: /Start backups|Set up/ })).toHaveCount(0)
})

test("a backup that is not in the storage location of today is not offered to restore", async ({
  page,
}) => {
  const places = [{ location: { destination: "s3://old-bucket/pg" } }, {}]
  await page.route("**/api/v1/projects/lab/databases", async (route) => {
    const response = await route.fetch()
    const list = (await response.json()) as Schemas.ProjectDatabases
    for (const run of list.items.find((db) => db.name === "pg")?.backups.runs.slice(1, 3) ?? []) {
      delete run.restoreFrom
      delete run.location
      Object.assign(run, places.shift())
    }
    await route.fulfill({ response, json: list })
  })
  await page.goto("/projects/lab/databases/postgresql/pg?tab=backups")
  const main = page.getByRole("main")
  const row = (text: string) => main.getByRole("listitem").filter({ hasText: text })
  await expect(row("s3://old-bucket/pg")).toContainText("earlier storage location")
  await expect(row("s3://old-bucket/pg").getByRole("button")).toHaveCount(0)
  await expect(row("Can't tell where this backup is stored").getByRole("button")).toHaveCount(0)
  await expect(row("Oct 23").getByRole("button", { name: /^Restore the backup of/ })).toBeVisible()
})

test("each engine offers only what its operator can do", async ({ page }) => {
  await page.goto("/projects/lab/databases/postgresql/pg?tab=backups")
  await expect(backups(page)).toContainText("Restorable to")
  await expect(backups(page).getByRole("button", { name: "Back up now" })).toBeVisible()
  await backups(page).getByRole("button", { name: "Restore", exact: true }).click()
  await expect(page.getByRole("button", { name: "Any time" })).toBeVisible()

  await page.goto("/projects/lab/databases/mysql/mysql?tab=backups")
  await expect(backups(page)).toContainText("every backup is kept")
  await expect(backups(page).getByRole("button", { name: "Back up now" })).toHaveCount(0)
  await backups(page).getByRole("button", { name: "Restore", exact: true }).click()
  await expect(page.getByRole("dialog", { name: "Restore mysql" })).toBeVisible()
  await expect(page.getByRole("button", { name: "Any time" })).toHaveCount(0)
})
