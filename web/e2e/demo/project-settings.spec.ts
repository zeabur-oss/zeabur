import { expect, test } from "../fixtures"

test("the name and description change in a drawer, without a review", async ({ page }) => {
  const name = `Lab ${Date.now()}`
  await page.goto("/projects/lab/settings")
  await page.getByRole("button", { name: "Edit", exact: true }).click()
  const drawer = page.getByRole("dialog", { name: "Name and description" })
  await drawer.getByRole("textbox", { name: "Name", exact: true }).fill(name)
  await drawer.getByRole("textbox", { name: /^Description/ }).fill("Things we try")
  await drawer.getByRole("button", { name: "Save changes" }).click()
  await expect(drawer).toBeHidden()
  const main = page.getByRole("main")
  await expect(main.getByText(name)).toBeVisible()
  await expect(main.getByText("Things we try")).toBeVisible()
})

test("pausing says what stops, what stays and what still runs", async ({ page }) => {
  await page.goto("/projects/shop/settings")
  await page.getByRole("button", { name: "Pause", exact: true }).click()
  const dialog = page.getByRole("dialog", { name: "Pause all services" })
  await expect(dialog).toContainText("their domains won't open")
  await expect(dialog).toContainText("Data and settings stay")
  await expect(dialog).toContainText("nightly-report still runs on schedule")
  await expect(dialog.getByRole("button", { name: "Pause all services" })).toBeEnabled()
})

test("a channel that can't send names the reason, and its secret is typed again", async ({
  page,
}) => {
  await page.goto("/projects/shop/settings")
  const row = page.getByRole("region", { name: "Notify when something goes wrong" })
  await expect(row).toContainText("Can't send to Webhook")
  await row.getByRole("button", { name: /^Enter again/ }).click()
  await expect(page.getByRole("dialog")).toContainText("When to notify")
})

test("Settings keeps the project's menu and gives the Namespace to copy", async ({ page }) => {
  await page.goto("/projects/shop/settings")
  const nav = page.getByRole("navigation", { name: "Project sections" })
  await expect(nav.getByRole("link", { name: "Settings", exact: true })).toHaveAttribute(
    "aria-current",
    "page",
  )
  await expect(page.getByRole("button", { name: "Copy Namespace" })).toBeVisible()
})

test("the link of a build that ran out of memory opens the build's limits", async ({ page }) => {
  await page.goto("/projects/lab/settings#builds")
  const drawer = page.getByRole("dialog", { name: "Build resources" })
  await expect(drawer.getByRole("textbox", { name: /memory/i })).toBeVisible()
  await drawer.getByRole("button", { name: "Close" }).last().click()
  await expect(drawer).toBeHidden()
})
