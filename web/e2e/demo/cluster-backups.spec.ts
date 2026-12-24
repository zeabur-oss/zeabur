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
  await expect(page.getByRole("dialog")).toBeVisible()
})

test("a backup can be run now although the last one failed", async ({ page }) => {
  await page.goto("/cluster/backups")
  const settings = page.getByRole("region", { name: "Settings", exact: true })
  await settings.getByRole("button", { name: "Back up now" }).click()
  await expect(page.getByRole("dialog")).toContainText("Back up now")
})
