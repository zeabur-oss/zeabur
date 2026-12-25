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
  await expect(page.getByRole("dialog")).toContainText("wiki")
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

test("without Velero the S3 destinations of other backups can still be managed", async ({
  page,
}) => {
  await page.route("**/api/v1/cluster/backups", async (route) => {
    if (route.request().method() !== "GET") return route.fallback()
    const response = await route.fetch()
    const error = { code: 404, reason: "NotFound", message: "Velero is not installed" }
    await route.fulfill({ response, json: { ...(await response.json()), error } })
  })
  await page.goto("/cluster/backups")
  const destinations = page.getByRole("region", { name: "S3 destinations" })
  await expect(destinations.getByRole("button", { name: "Add destination" })).toBeEnabled()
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

const refusal = (group: string, kind: string) => ({
  code: 403,
  reason: "Forbidden",
  message: `${kind} is forbidden`,
  details: { group, kind },
})

for (const [what, path, answer] of [
  ["Deployments", "**/api/v1/projects/lab", { errors: [refusal("apps", "deployments")] }],
  ["Secrets", "**/api/v1/projects/lab/objects?*", { errors: [refusal("", "secrets")] }],
  ["ConfigMaps", "**/api/v1/projects/lab/configmaps", undefined],
] as const)
  test(`a copy whose ${what} were not read is not said to name nothing`, async ({ page }) => {
    await restoredCopy(page)
    await page.route(path, async (route) => {
      if (!answer)
        return route.fulfill({ status: 403, json: { detail: "configmaps is forbidden" } })
      const response = await route.fetch()
      await route.fulfill({ response, json: { ...(await response.json()), ...answer } })
    })
    await page.goto("/cluster/backups")
    const main = page.getByRole("main")
    await main.getByRole("button", { name: "Rewrite addresses" }).click()
    await expect(main).toContainText(
      answer ? `Seeing ${what} needs more rights` : "The request failed",
    )
    await expect(main).not.toContainText("in the new project names blog")
  })
