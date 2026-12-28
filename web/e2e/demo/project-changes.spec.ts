import { expect, test } from "../fixtures"

test("a project's changes say what, who and when, and one service can be picked", async ({
  page,
}) => {
  await page.clock.setFixedTime(new Date("2026-10-26T09:00:00Z"))
  await page.goto("/projects/shop")
  await page.getByRole("link", { name: "Changes", exact: true }).click()
  const main = page.getByRole("main")
  const today = main.getByRole("region", { name: "Today" }).getByRole("listitem")
  await expect(today).toContainText(/api.*Settings changed.*Zeabur/)
  await expect(today.locator("time")).toHaveText(/^\d\d:\d\d$/)
  const image = main.getByRole("listitem").filter({ hasText: "Image updated" })
  await expect(image).toContainText(/web.*Zeabur.*1\.4\.1 → 1\.4\.2/)

  await main.getByRole("combobox", { name: "Service" }).click()
  await expect(page.getByRole("option", { name: /^restore-/ })).toHaveCount(0)
  await page.getByRole("option", { name: "redis" }).click()
  await expect(page).toHaveURL(/service=StatefulSet/)
  await expect(main.getByRole("listitem")).toHaveCount(1)
  await expect(main.getByRole("listitem")).toContainText("kubectl")

  await main.getByRole("combobox", { name: "Service" }).click()
  await page.getByRole("option", { name: "worker" }).click()
  await expect(main).toContainText("No changes are recorded for worker")
  await main.getByRole("button", { name: "Show all services" }).click()
  await expect(today).toContainText(/api.*Settings changed.*Zeabur/)
})

test("a change opens the service where it can be rolled back", async ({ page }) => {
  await page.goto("/projects/shop/changes?service=Deployment/web")
  await page.getByRole("link", { name: "View the changes of web" }).first().click()
  await expect(page.getByRole("region", { name: "Deployments" })).toContainText("Image updated")
})
