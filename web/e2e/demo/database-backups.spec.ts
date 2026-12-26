import type { Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"
import { change } from "../api"

const backups = (page: Page) => page.getByRole("region", { name: "Backups" })

test("a restore over a volume waits until its service has stopped, then for the person's word", async ({
  page,
}) => {
  const users = "**/api/v1/projects/shop/volumes/*/users"
  await page.goto("/projects/shop/services/StatefulSet/redis?tab=settings")
  await page.getByRole("button", { name: "Restore", exact: true }).click()
  const form = page.getByRole("dialog", { name: "Restore redis" })
  await expect(form.getByRole("radio", { name: /A new disk/ })).toBeChecked()
  await expect(form).toContainText("redis can't switch to this disk")
  await form.getByRole("radio", { name: /The current disk/ }).click()
  const start = form.getByRole("button", { name: "Clear and restore" })
  await expect(form).toContainText("redis uses this disk. Stop it before you restore.")
  await expect(form.getByRole("checkbox")).toHaveCount(0)
  await expect(start).toBeDisabled()

  await form.getByRole("button", { name: "Stop redis" }).click()
  const plan = page.getByRole("dialog", { name: "Stop redis" })
  await plan.getByRole("button", { name: "Pause" }).click()
  await expect(form.getByRole("button", { name: "Stop redis" })).toHaveCount(0)
  const items = [{ kind: "StatefulSet", name: "redis", replicas: 0 }]
  await page.route(users, (route) => route.fulfill({ json: { items, errors: [] } }))
  await expect(form).toContainText("redis is stopping")
  await expect(start).toBeDisabled()

  items.length = 0
  await form.getByRole("checkbox").click()
  await expect(start).toBeEnabled()
  await expect(form).toContainText("redis stays stopped until you start it")
})

test("a copy whose restore is not confirmed offers no way to move services to it", async ({
  page,
}) => {
  let stage: Schemas.DatabaseRestoreStage = "restored"
  await page.route("**/api/v1/projects/shop/databases", async (route) => {
    const response = await route.fetch()
    const list = (await response.json()) as Schemas.ProjectDatabases
    const copies = list.items
      .filter((db) => db.name === "orders")
      .map((db): Schemas.Database => ({
        ...db,
        name: "orders-copy",
        status: { health: "ok", word: "ready" },
        app: db.app && { ...db.app, secretName: "orders-copy-app" },
        connection: { ...db.connection, secretName: "orders-copy-app" },
        restored: { from: "orders", stage },
      }))
    await route.fulfill({ response, json: { ...list, items: [...list.items, ...copies] } })
  })
  const move = page.getByRole("button", { name: "Switch api" })
  await page.goto("/projects/shop/databases/postgresql/orders?tab=backups")
  await expect(page.getByText("orders-copy is restored. Check its data")).toBeVisible()
  await expect(move).toBeVisible()
  stage = "unknown"
  await page.reload()
  await expect(
    page.getByText("Couldn't confirm that orders-copy has the restored data"),
  ).toBeVisible()
  await expect(move).toHaveCount(0)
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

test("a time that may not be reachable says so, and can still be tried", async ({ page }) => {
  await page.route("**/api/v1/projects/lab/databases", async (route) => {
    const response = await route.fetch()
    const list = (await response.json()) as Schemas.ProjectDatabases
    const standing: Partial<Schemas.DatabaseBackupStanding> = {
      anyTimeFrom: "2026-10-20T03:00:00Z",
      restorableTo: "2026-10-28T10:00:00Z",
      archiveBreak: {
        reason: "primaryChanged",
        at: "2026-10-24T20:00:00Z",
        completeFrom: "2026-10-25T10:00:00Z",
      },
    }
    const items = list.items.map((db): Schemas.Database => {
      const { backups } = db
      return db.name === "pg"
        ? { ...db, backups: { ...backups, standing: { ...backups.standing, ...standing } } }
        : db
    })
    await route.fulfill({ response, json: { ...list, items } })
  })
  await page.goto("/projects/lab/databases/postgresql/pg?tab=backups")
  await backups(page).getByRole("button", { name: "Restore", exact: true }).click()
  const form = page.getByRole("dialog", { name: "Restore pg" })
  const gap = form.getByText("may not be backed up")
  const start = form.getByRole("button", { name: "Start restore" })
  await form.getByRole("textbox", { name: "Restore to when" }).fill("2026-10-23T12:00:05")
  await expect(gap).toBeVisible()
  await expect(start).toBeEnabled()
  await form.getByRole("textbox", { name: "Restore to when" }).fill("2026-10-27T12:00:05")
  await expect(gap).toHaveCount(0)
  await expect(start).toBeEnabled()
})

test("a restored database says who still reads the original only once that is known", async ({
  page,
}) => {
  const readers = "**/api/v1/projects/lab/databases/mysql/mysql/readers"
  const open = async (answer: { status?: number; json: Schemas.DatabaseReaders | object }) => {
    await page.unroute(readers)
    await page.route(readers, (route) => route.fulfill(answer))
    await page.goto("/projects/lab/databases/mysql/mysql-restored-1022")
    return page.getByRole("note").filter({ hasText: "Restored from mysql" })
  }
  const read = await open({
    json: { items: [{ kind: "Deployment", name: "importer" }], errors: [] },
  })
  await expect(read).toContainText("Services that can be switched from mysql: importer")

  const none = await open({ json: { items: [], errors: [] } })
  await expect(none.getByRole("button", { name: "Switch services to this database" })).toBeVisible()
  await expect(none).not.toContainText("No service that uses")

  const refused = await open({ status: 403, json: { title: "Forbidden", status: 403 } })
  await expect(refused).toContainText("Can't tell which services use mysql")
  await expect(refused).not.toContainText("No service that uses")

  const partly = await open({
    json: {
      items: [],
      errors: [{ code: 403, message: "", metadata: {}, reason: "Forbidden", status: "Failure" }],
    },
  })
  await expect(partly).toContainText("Can't tell which services use mysql")

  await change(page, "getProject", ["lab"], (project) => ({ ...project, services: [] }))
  const alone = await open({ json: { items: [], errors: [] } })
  await expect(alone).toContainText(
    "No service that uses mysql was found. If you have one, change its connection to mysql-restored-1022.",
  )
})
