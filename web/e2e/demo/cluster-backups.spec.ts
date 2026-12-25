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
