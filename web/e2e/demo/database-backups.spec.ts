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

test("a backup elsewhere is not offered, and one of an unknown place says what may happen", async ({
  page,
}) => {
  await page.route("**/api/v1/projects/lab/databases", async (route) => {
    const response = await route.fetch()
    const list = (await response.json()) as Schemas.ProjectDatabases
    const backups = list.items.find((db) => db.name === "pg")?.backups
    const [, elsewhere, unknown] = backups?.runs ?? []
    Object.assign(elsewhere ?? {}, {
      restoreFrom: undefined,
      location: { destination: "s3://old-bucket/pg" },
    })
    Object.assign(unknown ?? {}, { location: undefined, locationUnknown: true })
    await route.fulfill({ response, json: list })
  })
  await page.goto("/projects/lab/databases/postgresql/pg?tab=backups")
  const row = (text: string) =>
    page.getByRole("main").getByRole("listitem").filter({ hasText: text })
  await expect(row("s3://old-bucket/pg")).toContainText("earlier storage location")
  await expect(row("s3://old-bucket/pg").getByRole("button")).toHaveCount(0)
  await row("Oct 24")
    .getByRole("button", { name: /^Restore the backup of/ })
    .click()
  const form = page.getByRole("dialog")
  await expect(form).toContainText("Can't tell where the backup is stored")
  await form.getByText("Any time", { exact: true }).click()
  await expect(form).not.toContainText("Can't tell where the backup is stored")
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
