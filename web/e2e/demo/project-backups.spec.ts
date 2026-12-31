import type { Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { claims } from "../api"
import { expect, test } from "../fixtures"
import { planAndApply } from "../full/members.ts"

const main = (page: Page) => page.getByRole("main")

test("the backups of a project are a tab with an address, and each row has one action", async ({
  page,
}) => {
  await page.goto("/projects/shop/data")
  await main(page).getByRole("tab", { name: "Backups" }).click()
  await expect(page).toHaveURL(/\/projects\/shop\/data\?tab=backups$/)
  await expect(main(page).getByRole("region", { name: "Restore", exact: true })).toContainText(
    "data-redis-0-copy is restored",
  )
  // The Disks tab's table can still be there while the new tab loads.
  const table = main(page).getByRole("tabpanel", { name: "Backups" }).getByRole("table")
  const disk = table.getByRole("row", { name: /old-uploads/ })
  await expect(disk).toContainText("Files included in the project backup")
  await expect(disk).toContainText("No separate disk backup")
  const schedule = table.getByRole("row", { name: /redis/ }).getByText(/^Every day at/)
  await expect(schedule).toBeVisible()
  const daily = await schedule.innerText()
  await page.setViewportSize({ width: 390, height: 844 })
  await expect(
    main(page).getByText(daily, { exact: true }).filter({ visible: true }).first(),
  ).toBeVisible()
  await expect(main(page).getByRole("button", { name: "Start backups old-uploads" })).toBeVisible()
  await page.setViewportSize({ width: 1440, height: 900 })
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
  await expect(form.getByRole("radio")).toHaveCount(0)
  const name = await form.getByRole("textbox").inputValue()
  const before = await claims(page, "shop")
  expect(before).toContain("old-uploads")
  expect(before).not.toContain(name)
  await form.getByRole("button", { name: "Start restore" }).click()
  const plan = page.getByRole("dialog", { name: "New disk from a backup point of old-uploads" })
  await plan.getByRole("button", { name: "Start restore" }).click()
  await expect(plan).toHaveCount(0)
  await expect.poll(() => claims(page, "shop")).toEqual([...before, name].sort())
  const answer = await page.request.get("/api/v1/projects/shop/volumes/old-uploads/restores")
  const saved = (await answer.json()) as Schemas.VolumeRestores
  expect(saved.restores).toContainEqual(
    expect.objectContaining({ into: name, snapshot: "a1b2c3d4" }),
  )

  await page.reload()
  await expect(main(page)).toContainText(`Creating ${name}`)
  await expect(main(page).getByRole("row", { name })).toContainText("No Pod using it")
})

test("the whole project offers a restore only when a backup of it can be restored", async ({
  page,
}) => {
  let restorableTo: string | undefined
  await page.route(/\/api\/v1\/projects\/shop\/backups$/, async (route) => {
    const response = await route.fetch()
    const read = (await response.json()) as Schemas.ProjectBackups
    const failed: Schemas.BackupRun = {
      name: "daily-2",
      provider: "velero",
      targets: [{ kind: "namespace", name: "shop" }],
      outcome: "failed",
      startedAt: "2026-10-26T02:00:00Z",
    }
    const coverage = read.coverage.map((c) =>
      c.target.kind === "namespace"
        ? { ...c, state: "failing", points: [failed], restorableTo }
        : c,
    )
    await route.fulfill({ response, json: { ...read, coverage } })
  })
  await page.goto("/projects/shop/data?tab=backups")
  await expect(main(page)).toContainText("The last project backup failed")
  await expect(main(page).getByRole("link", { name: "Open cluster backups" })).toBeVisible()
  await expect(main(page).getByRole("link", { name: "Restore project" })).toHaveCount(0)

  restorableTo = "2026-10-25T02:00:00Z"
  await page.reload()
  await expect(main(page).getByRole("link", { name: "Restore project" })).toBeVisible()
  await expect(main(page)).toContainText("The last project backup failed")
})

test("backups that could not be read do not read as no backup", async ({ page }) => {
  await page.route(/\/api\/v1\/projects\/shop\/backups$/, async (route) => {
    await route.fulfill({
      status: 403,
      json: { type: "about:blank", title: "Forbidden", status: 403, detail: "forbidden" },
    })
  })
  await page.goto("/projects/shop/data?tab=backups")
  await expect(main(page)).toContainText("Viewing backups needs more permissions")
  const disk = main(page).getByRole("row", { name: /old-uploads/ })
  await expect(disk).toContainText("Restore time unavailable")
  await expect(disk).not.toContainText("No backup")
})
