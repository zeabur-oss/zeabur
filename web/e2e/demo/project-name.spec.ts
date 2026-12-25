import { expect, test } from "../fixtures"

const LIST = "/api/v1/projects"

test("a project's page reads the project list only when the switcher opens", async ({ page }) => {
  const lists: string[] = []
  page.on("request", (request) => {
    const { pathname } = new URL(request.url())
    if (pathname === LIST) lists.push(pathname)
  })
  await page.goto("/projects/shop")
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible()
  await page.waitForLoadState("networkidle")
  expect(lists).toEqual([])
  await page.getByRole("button", { name: "Switch project" }).first().click()
  await page.getByRole("link", { name: "blog", exact: false }).first().click()
  await expect(page).toHaveURL(/\/projects\/blog/)
  expect(lists).toEqual([LIST])
})
