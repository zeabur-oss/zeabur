import { expect, test } from "../fixtures"

test("project settings links follow the visible sections and keep the footer in place", async ({
  page,
}) => {
  await page.goto("/projects/lab/settings")
  const nav = page.getByRole("navigation", { name: "Project settings" })
  const current = nav.locator('[aria-current="location"]')
  await expect(current).toHaveText("Project")
  const footer = nav.locator('[data-slot="sidebar-footer"]')
  await expect
    .poll(() => footer.evaluate((node) => window.innerHeight - node.getBoundingClientRect().bottom))
    .toBeLessThan(32)
  for (const name of ["Builds", "All services", "Danger zone"]) {
    await nav.getByRole("link", { name, exact: true }).click()
    await expect(page.getByRole("region", { name, exact: true })).toBeInViewport()
    await expect(current).toHaveText(name)
  }
  await page.getByRole("main").evaluate((node) => node.scrollTo(0, 0))
  await expect(current).toHaveText("Project")
})

test("choosing a settings section closes the phone menu", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 780 })
  await page.goto("/projects/lab/settings")
  await page.getByRole("button", { name: "Menu", exact: true }).click()
  const menu = page.getByRole("dialog")
  await menu.getByRole("link", { name: "Builds" }).click()
  await expect(menu).toBeHidden()
  await expect(page).toHaveURL(/#builds$/)
  await expect(page.getByRole("region", { name: "Builds", exact: true })).toBeInViewport()
})
