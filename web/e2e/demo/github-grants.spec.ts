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
