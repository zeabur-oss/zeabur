import type { Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import * as api from "../api"
import { expect, test } from "../fixtures"
import { planAndApply } from "../full/members.ts"

const NOW = "s3:https://s3.example.com/backups"
const BEFORE = "s3:https://s3.example.com/old-bucket"

const stored = (id: string, day: number, elsewhere = false): Schemas.VolumeSnapshot => ({
  id,
  takenAt: `2026-10-${day}T03:00:00Z`,
  repository: elsewhere ? BEFORE : NOW,
  ...(elsewhere ? { elsewhere } : {}),
})

const finished = (into: string): Schemas.VolumeRestore => ({
  name: `restore-${into}`,
  into,
  snapshot: "a",
  outcome: "succeeded",
  delete: false,
  replicas: 1,
})

/** The server's answers about one disk of the project "shop". */
async function answer(page: Page, claim: string, says: Partial<Schemas.VolumeRestores>) {
  const read: Schemas.VolumeRestores = {
    snapshots: [stored("a", 25), stored("b", 24)],
    restores: [],
    errors: [],
    schedule: `${claim}-backup`,
    ...says,
  }
  await api.change(page, "listVolumeRestores", ["shop", { claims: claim }], ({ items }) => ({
    items: items.map((item) => (item.claim === claim ? { claim, read } : item)),
  }))
  await api.answer(page, "getVolumeRestores", ["shop", claim], read)
}

const main = (page: Page) => page.getByRole("main")
const row = (page: Page, name: RegExp) => main(page).getByRole("table").getByRole("row", { name })

async function openForm(page: Page, name: string) {
  await page.goto("/projects/shop/data?tab=backups")
  await main(page)
    .getByRole("button", { name: `Restore ${name}` })
    .click()
  return page.getByRole("dialog", { name: `Restore ${name}` })
}

test("a disk no StatefulSet made is restored into a new disk, without a choice", async ({
  page,
}) => {
  await answer(page, "data-redis-0", {})
  const form = await openForm(page, "redis")
  await expect(form.getByRole("textbox", { name: "New disk name" })).not.toHaveValue("")
  await expect(form.getByRole("radio")).toHaveCount(0)
  await expect(form).toContainText("Switch redis to the new disk after the restore")
  await expect(form.getByRole("button", { name: "Start restore" })).toBeEnabled()
})

test("the backups in an earlier place are listed, and can't be chosen", async ({ page }) => {
  await answer(page, "data-redis-0", {
    snapshots: [stored("a", 25), stored("b", 24), stored("c", 18, true)],
  })
  const form = await openForm(page, "redis")
  await form.getByRole("button", { name: /^Restore to when/ }).click()
  const menu = page.getByRole("menu")
  await expect(menu).toContainText("Current storage location s3.example.com/backups")
  await expect(menu).toContainText(
    "Earlier storage location s3.example.com/old-bucket, can't be restored yet",
  )
  const earlier = menu.getByRole("group", { name: /^Earlier storage location/ })
  await expect(earlier.getByRole("menuitem").first()).toBeDisabled()
  await expect(menu.locator("[aria-current=true]")).toHaveCount(1)
  const items = menu.getByRole("menuitem")
  await expect(items).toHaveCount(3)
  await expect(items.last()).toBeDisabled()
  await items.nth(1).click()
  await expect(form).toContainText(/with the files as of .*24/)
})

test("a disk with backups only in an earlier place says where they are", async ({ page }) => {
  await answer(page, "old-uploads", { snapshots: [stored("c", 18, true), stored("d", 17, true)] })
  await page.goto("/projects/shop/data?tab=backups")
  const disk = row(page, /old-uploads/)
  await expect(disk).toContainText("No separate disk backup")
  await expect(disk).toContainText("2 backups in s3.example.com/old-bucket can't be restored yet")
  await expect(disk.getByRole("button", { name: /^Restore/ })).toHaveCount(0)
})

test("a disk whose backups were stopped is restored with the keys they left", async ({ page }) => {
  const keys = { secret: "old-uploads-backup" }
  await answer(page, "old-uploads", { schedule: null, keys })
  const form = await openForm(page, "old-uploads")
  await expect(form).toContainText("s3.example.com/backups")
  await expect(form).toContainText("Secret old-uploads-backup")
  // Whether it is there is not known, which is no fault.
  await expect(form).not.toContainText("is gone")
  await expect(form.getByRole("button", { name: "Start restore" })).toBeEnabled()
  await form.getByRole("button", { name: "Cancel" }).click()
  await expect(
    row(page, /old-uploads/).getByRole("button", { name: "Start backups old-uploads" }),
  ).toBeVisible()

  await answer(page, "old-uploads", { schedule: null, keys: { ...keys, exists: false } })
  await page.reload()
  const disk = row(page, /old-uploads/)
  await expect(disk).toContainText("The secret old-uploads-backup is gone")
  await expect(disk.getByRole("button", { name: /^Restore/ })).toHaveCount(0)
})

test("after a restore into a new disk the service switches to it, and can switch back", async ({
  page,
}) => {
  await answer(page, "data-redis-0", { restores: [finished("redis-copy")] })
  await page.goto("/projects/shop/data?tab=backups")
  const restores = main(page).getByRole("region", { name: "Restore" })
  await expect(restores).toContainText("redis-copy is restored")
  await expect(restores.getByRole("button", { name: "Switch redis" })).toBeVisible()

  await answer(page, "data-redis-0", { restoredFrom: "redis-original" })
  await page.reload()
  await expect(restores).toContainText("The original disk redis-original is kept")
  await expect(
    restores.getByRole("button", { name: "Switch back to the original disk" }),
  ).toBeVisible()
})

test("a service that only uses its own disk gets the same backup restored over it", async ({
  page,
}) => {
  await answer(page, "data-redis-0", {
    overClaim: true,
    snapshots: [stored("z", 26), stored("a", 25)],
    restores: [finished("redis-copy")],
  })
  await page.goto("/projects/shop/data?tab=backups")
  const restores = main(page).getByRole("region", { name: "Restore" })
  await expect(restores).toContainText("redis-copy is restored")
  await expect(restores).toContainText("redis can only use its own disk")
  await expect(restores.getByRole("button", { name: "Switch redis" })).toHaveCount(0)
  await restores.getByRole("button", { name: "Restore to the current disk" }).click()
  const form = page.getByRole("dialog", { name: "Restore redis" })
  await expect(form.getByRole("radio", { name: "The current disk" })).toBeChecked()
  await expect(form).toContainText(/gets the files as of .*25/)
})

test("after a restore over its disk the stopped service is started from the same row", async ({
  page,
}) => {
  await answer(page, "data-redis-0", { overClaim: true, restores: [finished("data-redis-0")] })
  await page.goto("/projects/shop/data?tab=backups")
  const restores = main(page).getByRole("region", { name: "Restore" })
  await expect(restores).toContainText("The disk of redis is restored")
  await expect(restores.getByRole("button", { name: "Start redis" })).toHaveCount(0)

  const stopped = await planAndApply(page, "shop", [
    { op: "scale", workload: { kind: "StatefulSet", name: "redis" }, replicas: 0 },
  ])
  expect(stopped.status, JSON.stringify(stopped.body)).toBe(200)
  await page.reload()
  await expect(restores).toContainText("redis is still stopped")
  const replicas = async () =>
    (await api.projectDocument(page, "shop")).services.find((s) => s.name === "redis")?.replicas
      ?.desired
  expect(await replicas()).toBe(0)
  await restores.getByRole("button", { name: "Start redis" }).click()
  await page.getByRole("dialog").getByRole("button", { name: "Scale to 1" }).click()
  await expect.poll(replicas).toBe(1)
})

test("a missing log leaves the restore unresolved", async ({ page }) => {
  await answer(page, "data-redis-0", {
    restores: [
      { ...finished("running-copy"), outcome: "running" },
      {
        ...finished("unchecked"),
        outcome: "unknown",
        logError: { code: 404, reason: "NotFound", message: "gone" },
        finishedAt: "2026-10-25T04:00:00Z",
      },
    ],
  })
  await page.goto("/projects/shop/data?tab=backups")
  const restores = main(page).getByRole("region", { name: "Restore" })
  await expect(restores).toContainText("running-copy")
  await expect(restores).toContainText("The restore log is gone")
  await expect(restores).not.toContainText("unchecked is restored")
})

test("a failed file copy offers a retry instead of switching", async ({ page }) => {
  await answer(page, "data-redis-0", {
    restores: [
      { ...finished("redis-copy"), outcome: "failed", message: "no space left on device" },
    ],
  })
  await page.goto("/projects/shop/data?tab=backups")
  const restores = main(page).getByRole("region", { name: "Restore" })
  await expect(restores).toContainText("no space left on device")
  await expect(restores.getByRole("button", { name: "Switch redis" })).not.toBeVisible()
  await restores.getByRole("button", { name: "Try restore again" }).click()
  await expect(page.getByRole("dialog", { name: "Restore redis" })).toBeVisible()
})

test("a reader without log access sees the permission and no switch", async ({ page }) => {
  await answer(page, "data-redis-0", {
    restores: [
      {
        ...finished("redis-copy"),
        outcome: "unknown",
        finishedAt: "2026-10-25T04:00:00Z",
        logError: { code: 403, reason: "Forbidden", message: "Forbidden" },
      },
    ],
  })
  await page.goto("/projects/shop/data?tab=backups")
  const restores = main(page).getByRole("region", { name: "Restore" })
  await expect(restores).toContainText("read replica logs")
  await expect(restores.getByRole("button", { name: "Switch redis" })).not.toBeVisible()
})
