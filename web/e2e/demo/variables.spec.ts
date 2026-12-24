import type { Page } from "@playwright/test"

import { expect, test } from "../fixtures"

async function open(page: Page, service: string) {
  await page.goto(`/projects/shop/services/Deployment/${service}?tab=variables`)
  return page.getByRole("tabpanel", { name: "Variables" })
}

test("a variable is added in the list and applied after one review", async ({ page }) => {
  const panel = await open(page, "api")
  const name = `E2E_${Date.now()}`
  await panel.getByRole("button", { name: "Add variable" }).click()
  await panel.getByRole("textbox", { name: "Name", exact: true }).fill(name)
  await panel.getByRole("textbox", { name: `Value of ${name}` }).fill("300")
  await panel.getByRole("textbox", { name: `Value of ${name}` }).press("Enter")
  await expect(panel.getByRole("textbox")).toHaveCount(0)
  await expect(page.getByText(`Add ${name}`, { exact: true })).toBeVisible()
  await expect(page.getByText("Applying replaces the replicas one at a time.")).toBeVisible()

  await page.getByRole("button", { name: "Review changes", exact: true }).click()
  const plan = page.getByRole("dialog", { name: "Save changes to api" })
  await plan.getByRole("button", { name: "Save variables", exact: true }).click()
  await expect(plan).toBeHidden()
  await expect(page.getByRole("button", { name: "Review changes", exact: true })).toBeHidden()
  await expect(panel.getByRole("listitem").filter({ hasText: name })).toContainText("300")
})

test("a removed variable comes back with Undo, and Discard drops every edit", async ({ page }) => {
  const panel = await open(page, "web")
  await panel.getByRole("button", { name: "Remove NODE_ENV" }).click()
  await panel.getByRole("button", { name: "Undo" }).click()
  await expect(page.getByRole("button", { name: "Review changes", exact: true })).toBeHidden()

  await panel.getByRole("button", { name: "Edit NODE_ENV" }).click()
  await panel.getByRole("textbox", { name: "Value of NODE_ENV" }).fill("staging")
  await page.getByRole("button", { name: "Discard", exact: true }).click()
  await expect(panel.getByRole("listitem").filter({ hasText: "NODE_ENV" })).toContainText(
    "production",
  )
})

test("a secret's values show in the list and as .env only once they are asked for", async ({
  page,
}) => {
  const panel = await open(page, "worker")
  const row = panel.getByRole("listitem").filter({ hasText: "DATABASE_PASSWORD" })
  await expect(row).toContainText("••••••••")
  await panel.getByText(".env", { exact: true }).click()
  await expect(panel.getByText("DATABASE_PASSWORD=••••••••")).toBeVisible()
  await panel.getByRole("button", { name: "Show secret values" }).click()
  await expect(panel.getByText(/DATABASE_PASSWORD=[^•]/)).toBeVisible()
})
