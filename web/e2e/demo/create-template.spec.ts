import type { Page } from "@playwright/test"

import { expect, test } from "../fixtures"

const form = (id: string, project = "shop") => `/projects/${project}/create/template/${id}`
const deploy = (page: Page) => page.getByRole("button", { name: "Deploy", exact: true })
const field = (page: Page, name: string) => page.getByRole("textbox", { name, exact: true })

test("one click deploys a template, and the project then offers its upgrade", async ({ page }) => {
  await page.goto(form("memos", "payments"))
  await field(page, "Name").fill("Team notes")
  const made = page.getByRole("region", { name: "Will be created" })
  await expect(made).toContainText("Team notes")
  await expect(made).toContainText("memos-payments.apps.example.com")
  await deploy(page).click()

  await expect(page).toHaveURL(/\/projects\/payments\/services\/StatefulSet\/memos/)
  await expect(page.getByRole("heading", { level: 1, name: "Team notes" })).toBeVisible()
  const main = page.getByRole("main")
  await expect(main).toContainText("Initial password")
  await main.getByRole("button", { name: "Reveal" }).click()
  await expect(main.getByRole("button", { name: "Hide" })).toBeVisible()

  await page.goto(form("memos", "payments"))
  await expect(page.getByRole("heading", { level: 1, name: "Upgrade Memos" })).toBeVisible()
  await expect(page.getByRole("main")).toContainText("This project already has Memos")
  await page.getByRole("button", { name: "Review changes" }).click()
  const review = page.getByRole("dialog", { name: "Upgrade Memos" })
  await review.getByRole("button", { name: "Upgrade", exact: true }).click()
  await expect(page.getByRole("heading", { level: 1, name: "Team notes" })).toBeVisible()
})

test("a missing field is named next to it, and nothing is planned", async ({ page }) => {
  let planned = false
  page.on("request", (request) => {
    planned ||= request.url().endsWith("/plan")
  })
  await page.goto(form("ghost"))
  await deploy(page).click()
  const email = field(page, "Owner email")
  await expect(email).toBeFocused()
  await expect(email).toHaveAccessibleDescription(/Fill this in/)
  expect(planned).toBe(false)
})

test("a refused deploy says why in the form", async ({ page }) => {
  await page.goto(form("error-pages"))
  await deploy(page).click()
  await expect(page.getByRole("alert")).toContainText("already exist in project shop")
  await expect(page).toHaveURL(/\/create\/template\/error-pages$/)
})

test("a plan with something to decide is shown before anything is applied", async ({ page }) => {
  let applied = false
  page.on("request", (request) => {
    applied ||= request.url().endsWith("/apply")
  })
  await page.route("**/api/v1/projects/shop/plan", async (route) => {
    const response = await route.fetch()
    const plan = await response.json()
    await route.fulfill({
      response,
      json: { ...plan, risk: { level: "high", reasons: plan.risk.reasons } },
    })
  })
  await page.goto(form("memos"))
  await deploy(page).click()
  const review = page.getByRole("dialog", { name: "Deploy memos" })
  await expect(review).toBeVisible()
  expect(applied).toBe(false)
  await page.keyboard.press("Escape")
  await expect(review).toBeHidden()
  await expect(deploy(page)).toBeEnabled()
})

test("a service's settings and the YAML are edited from the form", async ({ page }) => {
  const sent: string[] = []
  page.on("request", (request) => {
    const { pathname } = new URL(request.url())
    if (request.method() === "POST" && /\/(plans?|apply)$/.test(pathname)) sent.push(pathname)
  })
  await page.goto(form("memos"))
  await page.getByRole("button", { name: "More settings" }).click()
  await page.getByRole("button", { name: "Configure memos" }).click()
  const settings = page.getByRole("dialog", { name: "Configure memos" })
  await expect(settings.getByRole("textbox", { name: "Volume size" })).toBeVisible()
  // Done keeps the edit; only Deploy sends the form.
  await settings.getByRole("button", { name: "Done" }).click()
  await expect(settings).toBeHidden()
  await expect(deploy(page)).toBeEnabled()
  expect(sent).toEqual([])

  await page.getByRole("button", { name: "View YAML" }).click()
  const yaml = page.getByRole("dialog", { name: "YAML of this deployment" })
  await yaml.getByRole("button", { name: "Edit as YAML" }).first().click()
  await expect(page.locator(".cm-content")).toBeVisible()
})
