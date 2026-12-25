import { type Page } from "@playwright/test"

import { startDemo } from "../demo-server.ts"
import { expect, test as base } from "../fixtures.ts"

const test = base.extend({
  baseURL: async ({ baseURL }, use) => {
    const program = process.env.ZEABUR_E2E_DEMO
    if (!program) return use(baseURL)
    const demo = await startDemo(program, { ZEABUR_DEMO_GITHUB: "unsaved" })
    await use(demo.url)
    await demo.stop()
  },
})

const github = (page: Page) => page.locator("#github-app")

test("a list to check says so, marks its projects, and is right after one save", async ({
  page,
}) => {
  await page.goto("/cluster/settings#github-app")
  const once = github(page).getByText("Check the list and save once so shop can use it")
  await expect(once).toBeVisible()
  await github(page).getByRole("button", { name: "Choose projects" }).first().click()

  const list = page.getByRole("dialog", { name: "Who can use acme" })
  await expect(list.getByRole("checkbox", { name: "shop Can use it after" })).toBeChecked()
  await expect(list.getByRole("checkbox", { name: "blog Deleted and created" })).not.toBeChecked()
  await expect(list.getByRole("checkbox", { name: "old-shop Deleted" })).toBeDisabled()

  await list.getByRole("button", { name: "Review changes" }).click()
  await page.getByRole("dialog").getByRole("button", { name: "Apply" }).click()
  await expect(github(page).getByText("shop can use it", { exact: true })).toBeVisible()
  await expect(once).toBeHidden()
  await github(page).getByRole("button", { name: "Choose projects" }).first().click()
  await expect(list.getByRole("checkbox", { name: "shop", exact: true })).toBeChecked()
  await expect(list.getByText("old-shop")).toBeHidden()
})

test("an older Zeabur Builder is updated before projects are chosen", async ({ page }) => {
  await page.route("**/api/v1/cluster/github-app", async (route) => {
    if (route.request().method() !== "GET") return route.fallback()
    const response = await route.fetch()
    const json = (await response.json()) as object
    await route.fulfill({
      response,
      json: { ...json, builderUpdate: { installed: "0.3.10", needed: "0.4.0" } },
    })
  })
  await page.goto("/cluster/settings#github-app")
  await expect(
    github(page).getByText(
      "Choosing projects needs version 0.4.0 or later. Version 0.3.10 is installed",
    ),
  ).toBeVisible()
  await github(page).getByRole("button", { name: "Choose projects" }).first().click()
  const list = page.getByRole("dialog", { name: "Who can use acme" })
  const review = list.getByRole("button", { name: "Review changes" })
  await expect(review).toBeDisabled()
  await list.getByRole("checkbox", { name: "shop Can use it after" }).click()
  await expect(review).toBeEnabled()
})
