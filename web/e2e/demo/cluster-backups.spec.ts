import type { Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { change, refuse } from "../api.ts"
import { expect, test } from "../fixtures"

test("a deleted project is restored from its row, without naming a backup", async ({ page }) => {
  await page.goto("/cluster/backups")
  const projects = page.getByRole("region", { name: "Projects" })
  await expect(projects.getByRole("row", { name: /wiki/ })).toContainText("Deleted")
  const wiki = async () => {
    const response = await page.request.get("/api/v1/cluster/backups")
    const { restores } = (await response.json()) as Schemas.ClusterBackups
    if (!("items" in restores)) throw new Error("Could not read restores")
    return restores.items.find((r) => r.namespaces.includes("wiki"))
  }
  expect(await wiki()).toBeUndefined()
  await projects.getByRole("button", { name: "Restore wiki" }).click()
  const form = page.getByRole("dialog", { name: "Restore wiki" })
  await expect(form).toContainText("under its own name")
  await form.getByRole("button", { name: "Start restore" }).click()

  const plan = page.getByRole("dialog", { name: "Restore wiki from backup" })
  await plan.getByRole("button", { name: "Start restore" }).click()
  await expect(plan).toHaveCount(0)
  await expect.poll(wiki).toMatchObject({ namespaces: ["wiki"] })
  await page.reload()
  await expect(page.getByRole("region", { name: "Restore", exact: true })).toContainText(
    "Restoring wiki",
  )
})

test("the restore form names the backup source and data without a confirmed backup", async ({
  page,
}) => {
  await page.goto("/cluster/backups")
  const projects = page.getByRole("region", { name: "Projects" })
  await expect(projects.getByRole("row", { name: /^shop/ })).toContainText("sessions")
  await projects.getByRole("button", { name: "Restore shop" }).click()
  const dialog = page.getByRole("dialog")
  await expect(dialog).toContainText("No complete backup includes sessions")
  await expect(dialog).toContainText("default")
  await expect(dialog).toContainText("Schedule zeabur")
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
    const lost = form.getByText("This backup doesn't include the files of every disk")
    const included = form.getByText(/Restore services, settings, and backed-up files/i)
    await expect(fsBackup ? included : lost).toBeVisible()
    await expect(fsBackup ? lost : included).toHaveCount(0)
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
    "In lab, replace any addresses that still point to the original project",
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

test("a restore time never hides unknown backup coverage on a phone", async ({ page }) => {
  const at = "2026-10-26T01:00:00Z"
  let point = true
  let mixed = false
  await change(page, "listClusterBackupProjects", [], (body) => ({
    ...body,
    items: body.items.map((row) =>
      row.project === "shop"
        ? {
            ...row,
            errors: [{ code: 503, reason: "Unavailable", message: "No coverage" }],
            restorableTo: point ? at : undefined,
            points: point ? [{ at, backup: "daily", partial: false, fsBackup: true }] : [],
            data: mixed ? row.data : [],
          }
        : row,
    ),
  }))
  await page.goto("/cluster/backups")
  const projects = page.getByRole("region", { name: "Projects", exact: true })
  await expect(projects.getByRole("row", { name: /shop/ })).toContainText("Couldn't read")
  await page.setViewportSize({ width: 390, height: 844 })
  const shop = projects
    .getByRole("listitem")
    .filter({ has: page.getByRole("link", { name: "shop", exact: true }) })
  await expect(shop).toContainText("Can restore to")
  await expect(shop).toContainText("Some backup records couldn’t be read.")
  mixed = true
  await page.reload()
  await expect(shop).toContainText("Without sessions")
  await expect(shop).toContainText("Some backup records couldn’t be read.")
  mixed = false
  point = false
  await page.reload()
  await expect(shop).toContainText("Couldn't read")
  await expect(shop).not.toContainText(/Without|Some backup records/)
})

test("denying new schedules and denying restores affect only those actions", async ({ page }) => {
  let scheduleDenied = true
  await change(page, "getClusterBackups", [], (body) => ({
    ...body,
    serverAvailable: true,
    schedules: { items: [] },
    verdict: { state: "noSchedule", health: "warn" } as const,
    canChange: { allowed: false, denied: scheduleDenied },
    canRestore: { allowed: false, denied: !scheduleDenied },
  }))
  await page.goto("/cluster/backups")
  const main = page.getByRole("main")
  const schedule = main.getByRole("button", { name: "Set a schedule" })
  const restore = main.getByRole("button", { name: "Restore shop", exact: true })
  await expect(main).toContainText("You don't have permission to change backups.")
  await expect(schedule).toBeHidden()
  await expect(restore).toBeEnabled()
  scheduleDenied = false
  await page.reload()
  await expect(main).toContainText("You don't have permission to restore from backups.")
  await expect(restore).toBeHidden()
  await expect(schedule.first()).toBeEnabled()
  const history = page.getByRole("region", { name: "History" })
  await history.getByRole("button", { name: "Show older entries" }).click()
  await history
    .getByRole("button", { name: /^Actions for/ })
    .last()
    .click()
  await expect(page.getByRole("menuitem", { name: "Download backup" })).toBeVisible()
  await expect(page.getByRole("menuitem", { name: "Details" })).toBeVisible()
  await expect(page.getByRole("menuitem", { name: "Restore from this backup" })).toBeHidden()
})

test("a saved location keeps its name, and a new one asks for a name", async ({ page }) => {
  await page.goto("/cluster/backups")
  const row = page.getByRole("listitem").filter({ hasText: "r2-backups" })
  await row.getByRole("button", { name: "Edit", exact: true }).click()
  const form = page.getByRole("dialog")
  const name = form.getByRole("textbox", { name: "Name", exact: true })
  await expect(form).toContainText("Edit storage location r2-backups")
  await expect(name).toBeHidden()
  await form.getByRole("button", { name: "Cancel" }).click()
  await page.getByRole("button", { name: "Add storage location" }).click()
  await expect(name).toBeEditable()
})

test("saved locations that fail to load leave manual entry available with or without cluster backups", async ({
  page,
}) => {
  await page.route("**/api/v1/cluster/s3-destinations", (route) =>
    route.fulfill({ status: 500, json: {} }),
  )
  const failed = "Couldn't load saved storage locations."
  await page.goto("/cluster/backups")
  const settings = page.getByRole("region", { name: "Settings", exact: true })
  await expect(settings).toContainText(failed)
  await settings
    .getByRole("listitem")
    .filter({ hasText: "Where backups go" })
    .getByRole("button", { name: "Edit" })
    .click()
  const form = page.getByRole("dialog")
  await expect(form).toContainText(failed)
  await expect(form.getByRole("textbox", { name: "Endpoint" })).toBeEditable()
  await change(page, "getClusterBackups", [], (body) => ({
    ...body,
    error: { code: 404, reason: "NotFound", message: "Not installed" },
  }))
  await page.reload()
  await expect(page.getByRole("region", { name: "Storage locations" })).toContainText(failed)
  await expect(page.getByRole("region", { name: "Turn on backups" })).toContainText(failed)
})

test("the schedule and each backup name the projects left out", async ({ page }) => {
  await change(page, "getClusterBackups", [], (data) => {
    if ("items" in data.schedules && "items" in data.backups) {
      for (const item of [...data.schedules.items, ...data.backups.items]) {
        item.namespaces = []
        item.excluded = ["excluded-shop"]
      }
    }
    return data
  })
  await page.goto("/cluster/backups")
  await expect(page.getByRole("region", { name: "History" })).toContainText("except excluded-shop")
  await expect(page.getByRole("region", { name: "Settings", exact: true })).toContainText(
    "except excluded-shop",
  )
})

test("backups made with another key say what to do before a restore", async ({ page }) => {
  await change(page, "getClusterBackups", [], (body) => ({
    ...body,
    verdict: { state: "unread" as const, health: "warn" as const },
    unread: ["zeabur-20261014030000", "zeabur-20261015030000"].map((name) => ({
      name,
      location: "default",
      otherKey: true,
      reason: "api error Forbidden: Forbidden",
    })),
  }))
  await change(page, "listDeletedBackupProjects", [], (body) => ({ ...body, otherKey: true }))
  await change(page, "listClusterBackupProjects", [], (body) => ({
    ...body,
    items: body.items.map((row) => ({ ...row, targets: [], errors: [], data: [] })),
  }))
  await refuse(page, "planClusterBackups", [{ op: "backupNow" }], {
    type: "/problems/conflict",
    title: "This backup was made with another backup key",
    status: 409,
    kind: "conflict",
    detail: "This backup was made with another backup key.",
    fix: "Put the key it was made with back in Velero's settings, then try again.",
    summary: { key: "problem.summary.backupKey", params: {} },
    fixKey: { key: "problem.conflict.fix.backupKey", params: {} },
    code: "backup_key",
  })
  await page.goto("/cluster/backups")
  const status = page.getByRole("status").filter({ hasText: "backup key" })
  await expect(status).toContainText("Some backups need the backup key they were made with")
  await expect(status.getByRole("button", { name: "Open Velero" })).toBeVisible()
  await expect(page.getByRole("region", { name: "History" })).toContainText(
    "Newest: zeabur-20261015030000",
  )
  await page.getByRole("button", { name: "Restore shop" }).click()
  await page.getByRole("dialog").getByRole("button", { name: "Start restore" }).click()
  const plan = page.getByRole("dialog")
  await expect(plan).toContainText("This backup was made with another backup key")
  await expect(plan).toContainText("Backup encryption key")
  await expect(plan.getByRole("button", { name: "Start restore" })).toBeDisabled()
})
