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

test("the switcher says when the projects could not be read, and tries again", async ({ page }) => {
  await page.route(`**${LIST}`, (route) => route.fulfill({ status: 403, json: { code: 403 } }))
  await page.goto("/projects/shop")
  await page.getByRole("button", { name: "Switch project" }).first().click()
  const alert = page.getByRole("alert").filter({ hasText: "Couldn't read the projects." })
  await expect(alert).toBeVisible()
  await page.unroute(`**${LIST}`)
  await alert.getByRole("button", { name: "Try again" }).click()
  await expect(page.getByRole("link", { name: "blog", exact: false }).first()).toBeVisible()
  await expect(alert).toHaveCount(0)
})
