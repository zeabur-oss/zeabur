import type { Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"
import { change } from "../api"

const backups = (page: Page) => page.getByRole("region", { name: "Backups" })

test("a running service gets its files in a new disk and is told to stop for its own", async ({
  page,
}) => {
  await page.goto("/projects/shop/services/StatefulSet/redis?tab=settings")
  await page.getByRole("button", { name: "Restore", exact: true }).click()
  const form = page.getByRole("dialog", { name: "Restore redis" })
  await expect(form).toContainText("To restore to that disk, stop redis first")
  await expect(form.getByRole("radio")).toHaveCount(0)
})

test("a restore over a disk waits until the last pod is gone, then for the person's word", async ({
  page,
}) => {
  const claim = "data-redis-0"
  await change(page, "getVolumeRestores", ["shop", claim], (read) => ({ ...read, overClaim: true }))
  const items = [{ kind: "StatefulSet", name: "redis", replicas: 0 }]
  await page.route("**/api/v1/projects/shop/volumes/*/users", (route) =>
    route.fulfill({ json: { items, errors: [] } }),
  )
  await page.goto("/projects/shop/services/StatefulSet/redis?tab=settings")
  await page.getByRole("button", { name: "Restore", exact: true }).click()
  const form = page.getByRole("dialog", { name: "Restore redis" })
  await expect(form.getByRole("radio", { name: /A new disk/ })).toBeChecked()
  await form.getByRole("radio", { name: /The current disk/ }).click()
  const start = form.getByRole("button", { name: "Clear and restore" })
  await expect(form).toContainText("redis is stopping")
  await expect(start).toBeDisabled()

  items.length = 0
  await form.getByRole("checkbox").click()
  await expect(start).toBeEnabled()
  await expect(form).toContainText("redis stays stopped until you start it")
})

test("an unconfirmed copy warns before switching and can be hidden", async ({ page }) => {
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
  await expect(page.getByText("orders-copy is restored")).toBeVisible()
  await expect(move).toHaveClass(/button-primary/)
  stage = "unknown"
  await page.reload()
  await expect(page.getByText("No restore result for orders-copy")).toBeVisible()
  await expect(page.getByText(/see your data in the new database/)).toBeVisible()
  await expect(move).toHaveClass(/button-secondary/)
  await expect(page.getByText("Open database", { exact: true })).toHaveClass(/button-primary/)
  await page.getByRole("button", { name: "Hide", exact: true }).click()
  await expect(move).toHaveCount(0)
  await page.goto("/projects/shop/databases/postgresql/orders-copy")
  const warning = page.getByRole("note").filter({ hasText: "see your data in the new database" })
  const point = page.getByRole("button", { name: "Switch services to this database" })
  await expect(warning.getByRole("button", { name: "Switch services" })).toBeVisible()
  const steps = warning.getByRole("listitem")
  await expect(steps.first()).toContainText("The original database is kept")
  await expect(steps.nth(1)).toContainText("Switch")
  await expect(steps.last()).toContainText("When you no longer need orders, delete it.")
  for (const next of ["restoring", "failed"] as const) {
    stage = next
    await page.reload()
    await expect(
      page.getByRole("note").filter({
        hasText: next === "restoring" ? "Creating orders-copy" : "orders-copy couldn't be restored",
      }),
    ).toBeVisible()
    await expect(point).toHaveCount(0)
  }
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
  await expect(backups(page)).toContainText("Backup status unavailable")
  await expect(page.getByRole("main")).not.toContainText(/No backup/)
  await expect(backups(page).getByRole("button", { name: /Start backups|Set up/ })).toHaveCount(0)
})

test("a backup elsewhere or of an unknown place says so and is not offered", async ({ page }) => {
  await page.route("**/api/v1/projects/lab/databases", async (route) => {
    const response = await route.fetch()
    const list = (await response.json()) as Schemas.ProjectDatabases
    const backups = list.items.find((db) => db.name === "pg")?.backups
    const [, elsewhere, unknown] = backups?.runs ?? []
    Object.assign(elsewhere ?? {}, {
      restoreFrom: undefined,
      location: { destination: "s3://old-bucket/pg" },
    })
    Object.assign(unknown ?? {}, {
      restoreFrom: undefined,
      location: undefined,
      locationUnknown: true,
    })
    await route.fulfill({ response, json: list })
  })
  await page.goto("/projects/lab/databases/postgresql/pg?tab=backups")
  const row = (text: string) =>
    page.getByRole("main").getByRole("listitem").filter({ hasText: text })
  await expect(row("s3://old-bucket/pg")).toContainText("earlier storage location")
  await expect(row("s3://old-bucket/pg").getByRole("button")).toHaveCount(0)
  await expect(row("Oct 24")).toContainText("The backup settings changed after this backup")
  await expect(row("Oct 24").getByRole("button")).toHaveCount(0)
})

test("a backup in an earlier place is restored from there, with the keys of now", async ({
  page,
}) => {
  await page.route("**/api/v1/projects/lab/databases", async (route) => {
    const response = await route.fetch()
    const list = (await response.json()) as Schemas.ProjectDatabases
    const [, earlier] = list.items.find((db) => db.name === "mysql")?.backups.runs ?? []
    if (earlier) earlier.location = { destination: "s3://old-bucket/moco/lab/mysql" }
    await route.fulfill({ response, json: list })
  })
  await page.goto("/projects/lab/databases/mysql/mysql?tab=backups")
  await backups(page).getByRole("button", { name: "Restore", exact: true }).click()
  const form = page.getByRole("dialog", { name: "Restore mysql" })
  await expect(form).not.toContainText("mysql-backups-s3")
  await form.getByRole("button", { name: /Restore to/ }).click()
  await expect(page.getByRole("menu").getByRole("group")).toContainText([
    "Current storage location s3://lab-backups/moco/lab/mysql",
    "Earlier storage location s3://old-bucket/moco/lab/mysql",
  ])
  await page
    .getByRole("group", { name: /Earlier storage location/ })
    .getByRole("menuitem")
    .click()
  await expect(form).toContainText("s3://old-bucket/moco/lab/mysql")
  await expect(form).toContainText("mysql-backups-s3")
  await expect(form.getByRole("button", { name: "Start restore" })).toBeEnabled()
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
  await expect(page.getByRole("button", { name: "Any time" })).toBeVisible()

  await page.goto("/projects/lab/databases/mariadb/maria?tab=backups")
  await backups(page).getByRole("button", { name: "Restore", exact: true }).click()
  await expect(page.getByRole("dialog", { name: "Restore maria" })).toBeVisible()
  await expect(page.getByRole("button", { name: "Any time" })).toHaveCount(0)
})

test("a MySQL backup that is no longer listed is restored by its time", async ({ page }) => {
  await page.goto("/projects/lab/databases/mysql/mysql?tab=backups")
  await backups(page).getByRole("button", { name: "Restore", exact: true }).click()
  const form = page.getByRole("dialog", { name: "Restore mysql" })
  const when = form.getByRole("textbox", { name: "Restore to when" })
  const start = form.getByRole("button", { name: "Start restore" })
  await expect(form).toContainText("The restore fails if no backup is old enough.")
  await when.fill("2027-01-01T00:00:00")
  await expect(start).toBeDisabled()
  await when.fill("2026-09-25T12:30:05")
  const plan = page.waitForRequest("**/databases/mysql/mysql/restore/plan")
  await start.click()
  expect((await plan).postDataJSON().from).toMatchObject({ type: "time" })
  await expect(page.getByRole("dialog", { name: /^Restore mysql to a new database/ })).toBeVisible()
})

test("a MySQL restore without an old enough backup says so and which copy to delete", async ({
  page,
}) => {
  await change(page, "getProjectDatabases", ["lab"], (data) => {
    const copy = data.items.find((db) => db.name === "mysql-restored-1022")
    if (copy?.restored) Object.assign(copy.restored, { stage: "failed", cause: "noEarlierBackup" })
    return data
  })
  await page.goto("/projects/lab/databases/mysql/mysql?tab=backups")
  await expect(page.getByRole("main")).toContainText(
    "Delete mysql-restored-1022, then restore to a later time.",
  )
})

test("a time with missing changes can't be restored, and the times around it can", async ({
  page,
}) => {
  await page.route("**/api/v1/projects/lab/databases", async (route) => {
    const response = await route.fetch()
    const list = (await response.json()) as Schemas.ProjectDatabases
    const standing: Partial<Schemas.DatabaseBackupStanding> = {
      anyTime: true,
      anyTimeFrom: "2026-10-20T03:00:00Z",
      restorableTo: "2026-10-28T10:00:00Z",
      beforeBreakTo: "2026-10-24T20:00:00Z",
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
  const when = form.getByRole("textbox", { name: "Restore to when" })
  const start = form.getByRole("button", { name: "Start restore" })
  await expect(form.getByText("Choose a time before or after it")).toBeVisible()
  await when.fill("2026-10-23T12:00:05")
  await expect(start).toBeEnabled()
  await when.fill("2026-10-25T07:00:05")
  await expect(start).toBeDisabled()
  await when.fill("2026-10-27T12:00:05")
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
  await expect(refused).toContainText("Couldn't read which services use mysql")
  await expect(refused).not.toContainText("No service that uses")

  const partly = await open({
    json: {
      items: [],
      errors: [{ code: 403, message: "", metadata: {}, reason: "Forbidden", status: "Failure" }],
    },
  })
  await expect(partly).toContainText("Couldn't read which services use mysql")

  await change(page, "getProject", ["lab"], (project) => ({ ...project, services: [] }))
  const alone = await open({ json: { items: [], errors: [] } })
  await expect(alone).toContainText(
    "No service that uses mysql was found. If you have one, change its connection to mysql-restored-1022.",
  )
})

test("a failed MariaDB restore explains what to check until the warning expires", async ({
  page,
}) => {
  let stage: Schemas.DatabaseRestoreStage = "failed"
  await page.route("**/api/v1/projects/lab/databases", async (route) => {
    const answer = (await (await route.fetch()).json()) as Schemas.ProjectDatabases
    const maria = answer.items.find((db) => db.name === "mariadb")
    if (maria)
      answer.items.push({
        ...maria,
        name: "copy",
        message: "Job has reached the specified backoff limit",
        restored: { from: maria.name, stage },
      })
    await route.fulfill({ json: answer })
  })
  const message =
    "The restore ran out of retries. mariadb is unchanged. Restore the backup to a new database."
  await page.goto("/projects/lab/databases/mariadb/copy")
  const note = page.getByRole("note").filter({ hasText: "couldn't be restored" })
  await expect(note).toContainText(message)
  await expect(note).not.toContainText("backoff limit")
  await expect(note.getByRole("button", { name: "Try again" })).toHaveCount(0)

  await page.goto("/projects/lab/databases/mariadb/mariadb?tab=backups")
  const row = page.getByRole("region", { name: "Restore" }).getByRole("listitem")
  await expect(row).toContainText(message)
  await expect(row).not.toContainText("backoff limit")
  await expect(row.getByRole("button", { name: "Try again" })).toHaveCount(0)
  await row.getByRole("button", { name: "Hide" }).click()
  await expect(row).toHaveCount(0)
  stage = "unknown"
  await page.reload()
  await expect(row).toContainText("No restore result for copy")
  await expect(row).toContainText("The original database is kept")
})

test("a failed MongoDB restore says why and is tried again from either database", async ({
  page,
}) => {
  const again = {
    apiVersion: "psmdb.percona.com/v1",
    kind: "PerconaServerMongoDBRestore",
    metadata: { name: "mongo-restored-1022-restore-2" },
    spec: { clusterName: "mongo-restored-1022", backupSource: { type: "logical" } },
  }
  const databases = "**/api/v1/projects/lab/databases"
  let restored: Schemas.DatabaseRestored = {
    from: "mongo",
    stage: "failed",
    takenAt: "2026-10-22T03:00:41Z",
    failure: { message: "resync storage: start resync: wait for resync to start" },
  }
  await page.route(databases, async (route) => {
    const answer = (await (await route.fetch()).json()) as Schemas.ProjectDatabases
    const mongo = answer.items.find((d) => d.name === "mongo")
    if (mongo) answer.items.push({ ...mongo, name: "mongo-restored-1022", restored })
    await route.fulfill({ json: answer })
  })
  await page.route("**/databases/mongodb/mongo-restored-1022/restore/again/plan", (route) =>
    route.fulfill({ json: { changes: [{ op: "create", object: again }], notes: [] } }),
  )

  await page.goto("/projects/lab/databases/mongodb/mongo-restored-1022")
  const note = page.getByRole("note").filter({ hasText: "couldn't be restored" })
  await expect(note).toContainText("Keep services off this database")
  await expect(note.getByRole("link", { name: "Open mongo" })).toBeVisible()
  await expect(note).toContainText("wait for resync to start")
  await expect(note).not.toContainText("delete it")
  await expect(note.getByRole("button", { name: "Try again" })).toBeEnabled()

  await page.goto("/projects/lab/databases/mongodb/mongo?tab=backups")
  const row = page.getByRole("region", { name: "Restore" }).getByRole("listitem")
  await expect(row).toContainText("wait for resync to start")
  await row.getByRole("button", { name: "Try again" }).click()
  const plan = page.getByRole("dialog", {
    name: "Restore the backup into mongo-restored-1022 again",
  })
  await expect(plan).toContainText("will be lost")
  await expect(plan).toContainText("The backup from Oct 22")
  await expect(plan).not.toContainText("PerconaServerMongoDBRestore")
  const attempt = () =>
    page.request.get(
      `/api/v1/projects/lab/objects/psmdb.percona.com/v1/perconaservermongodbrestores/${again.metadata.name}`,
    )
  expect((await attempt()).status()).toBe(404)
  restored = { from: "mongo", stage: "restoring" }
  await plan.getByRole("button", { name: "Restore again" }).click()
  await expect.poll(async () => (await attempt()).status()).toBe(200)
  const saved = (await (await attempt()).json()) as Schemas.ObjectDocument
  expect(saved.yaml).toContain("clusterName: mongo-restored-1022")
  await expect(row).toContainText("Creating mongo-restored-1022")
  await expect(row.getByRole("button", { name: "Try again" })).toHaveCount(0)
})

test("database backup settings still accept a location if saved locations are unreadable", async ({
  page,
}) => {
  await page.route("**/api/v1/cluster/s3-destinations", (route) =>
    route.fulfill({ status: 500, json: {} }),
  )
  await page.goto("/projects/lab/databases/postgresql/pg?tab=backups")
  await page.getByRole("button", { name: "Backup settings", exact: true }).click()
  const form = page.getByRole("dialog")
  await expect(form).toContainText("Couldn't load saved storage locations.")
  await form.getByRole("button", { name: "Location details" }).click()
  await expect(form.getByRole("textbox", { name: "Endpoint" })).toBeEditable()
})

test.describe("when clocks go back", () => {
  test.use({ timezoneId: "America/New_York" })
  for (const [offset, hour] of [
    ["UTC-04:00", "05"],
    ["UTC-05:00", "06"],
  ] as const) {
    test(`review and plan keep ${offset}`, async ({ page }) => {
      await change(page, "getProjectDatabases", ["lab"], (data) => {
        const pg = data.items.find((db) => db.name === "pg")
        if (pg)
          Object.assign(pg.backups.standing, {
            anyTime: true,
            anyTimeFrom: "2026-11-01T05:15:00Z",
            restorableTo: "2026-11-01T06:45:00Z",
          })
        return data
      })
      await page.goto("/projects/lab/databases/postgresql/pg?tab=backups")
      await backups(page).getByRole("button", { name: "Restore", exact: true }).click()
      const form = page.getByRole("dialog", { name: "Restore pg" })
      const when = form.getByRole("textbox", { name: "Restore to when" })
      await when.fill("2026-11-01T01:30")
      const selected = form.getByRole("radio", { name: offset })
      await selected.click()
      await when.fill("2026-11-01T01:31")
      await expect(selected).toBeChecked()
      await when.fill("2026-11-01T01:30")
      await expect(form).toContainText(`(${offset})`)
      const endpoint = "**/databases/postgresql/pg/restore/plan"
      const name = await form.getByRole("textbox", { name: "New database name" }).inputValue()
      await page.route(endpoint, (route) =>
        route.fulfill({
          json: {
            changes: [
              {
                op: "create",
                object: {
                  apiVersion: "postgresql.cnpg.io/v1",
                  kind: "Cluster",
                  metadata: { name, namespace: "lab" },
                  spec: {
                    instances: 1,
                    storage: { size: "5Gi" },
                    bootstrap: {
                      recovery: {
                        source: "pg",
                        recoveryTarget: { targetTime: route.request().postDataJSON().from.at },
                      },
                    },
                  },
                },
              },
            ],
          },
        }),
      )
      const at = `2026-11-01T${hour}:30:00Z`
      const request = page.waitForRequest(endpoint)
      await form.getByRole("button", { name: "Start restore" }).click()
      expect((await request).postDataJSON().from).toEqual({
        type: "time",
        at,
      })
      await expect(
        page.getByRole("dialog", { name: /Restore pg to a new database/ }),
      ).toContainText(at)
    })
  }
})
