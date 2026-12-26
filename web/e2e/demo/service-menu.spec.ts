import type { Page } from "@playwright/test"
import type { Schemas } from "../../src/api/client"
import { change, hold } from "../api"
import { expect, test } from "../fixtures"

const shop = "/projects/shop?view=list"
const table = (page: Page) => page.getByRole("table", { name: "Services" })
const link = (page: Page, name: string) => table(page).getByRole("link", { name, exact: true })
const check = (page: Page, name: string) => table(page).getByRole("checkbox", { name, exact: true })
const item = (page: Page, name: string) => page.getByRole("menuitem", { name, exact: true })

test("right click and the keyboard open service actions", async ({ page }) => {
  await page.goto(shop)
  const web = link(page, "web")
  await web.click({ button: "right" })
  await expect(item(page, "View usage")).toBeVisible()
  await page.keyboard.press("Escape")
  await web.focus()
  await page.setViewportSize({ width: 390, height: 844 })
  await web.press("Shift+F10")
  await expect(page.getByRole("menu")).toBeInViewport({ ratio: 0.99 })
  await item(page, "Select").press("Enter")
  await expect(check(page, "web")).toBeChecked()
  await page.keyboard.press("Escape")
  await expect(check(page, "web")).not.toBeChecked()
  await table(page).getByRole("button", { name: "More actions for web" }).press("Enter")
  await item(page, "View logs").press("Enter")
  await expect(page).toHaveURL(/web\?.*tab=logs/)
})

test("a long press in the sidebar leaves the project open", async ({ page }) => {
  await page.goto(shop)
  const sidebar = page.getByRole("navigation", { name: "Project sections" })
  const web = sidebar.getByRole("link", { name: /^web\b/ })
  await web.dispatchEvent("pointerdown", { pointerType: "touch", clientX: 60, clientY: 250 })
  await expect(item(page, "View usage")).toBeVisible()
  await web.dispatchEvent("pointerup", { pointerType: "touch" })
  await expect(item(page, "Select")).toHaveCount(0)
  await expect(page).toHaveURL(/shop\?view=list/)
})

test("shift selects the rows in between and a search counts hidden services", async ({ page }) => {
  await page.goto("/projects/analytics?view=list")
  const boxes = table(page).getByRole("checkbox")
  await boxes.first().click()
  await boxes.nth(2).click({ modifiers: ["Shift"] })
  await expect(boxes.nth(1)).toBeChecked()
  await page
    .getByRole("searchbox", { name: "Search by name, image, or domain" })
    .fill("no-such-service")
  await expect(page.getByText("3 services selected (3 hidden)")).toBeVisible()
  await page.getByRole("button", { name: "Clear selection" }).click()
  await expect(page.getByText(/services selected/)).toHaveCount(0)
})

test("one restart skips the scheduled job and writes both other services", async ({ page }) => {
  await page.goto(shop)
  for (const name of ["web", "redis", "nightly-report"]) await check(page, name).click()
  await link(page, "worker").click({ button: "right" })
  await expect(item(page, "View usage")).toBeVisible()
  await page.keyboard.press("Escape")
  await link(page, "web").click({ button: "right" })
  await item(page, "Restart").click()
  const review = page.getByRole("dialog", { name: "Restart 2 services" })
  await expect(review).toContainText("redis may be down")
  await expect(review).toContainText("one at a time for web")
  await expect(review).toContainText("nightly-report won't restart")
  await expect(review).toContainText("It still runs on schedule")
  const applied = page.waitForResponse("**/api/v1/projects/shop/apply")
  await review.getByRole("button", { name: "Restart" }).click()
  const body = (await (await applied).json()) as Schemas.ApplyResponse
  expect(body.applied.map((a) => a.target.name).sort()).toEqual(["redis", "web"])
})

test("view only has no selection", async ({ page }) => {
  await change(page, "getProjectNamespace", ["shop"], (now) => ({ ...now, readOnly: true }))
  await page.goto(shop)
  await link(page, "web").click({ button: "right" })
  await expect(item(page, "View usage")).toBeVisible()
  for (const name of ["Restart", "Move to group", "Edit YAML", "Open terminal"])
    await expect(item(page, name)).toHaveCount(0)
  await expect(item(page, "Select")).toHaveCount(0)
  await expect(table(page).getByRole("checkbox")).toHaveCount(0)
})

test("a rolling restart goes ahead and an interruption waits for confirmation", async ({
  page,
}) => {
  await page.goto(shop)
  await link(page, "web").click({ button: "right" })
  let release!: () => void
  await hold(
    page,
    "planProject",
    ["shop", { changes: [] }],
    new Promise<void>((resolve) => {
      release = resolve
    }),
  )
  await page.evaluate(() => {
    new MutationObserver(() => {
      if (document.querySelector('[role="dialog"]')) document.body.dataset.dialog = "opened"
    }).observe(document.body, { childList: true, subtree: true })
  })
  const applied = page.waitForResponse("**/api/v1/projects/shop/apply")
  const restart = item(page, "Restart")
  await restart.click({ trial: true })
  const before = await restart.boundingBox()
  await restart.click()
  const pending = page.getByRole("status").filter({ hasText: "Checking changes" })
  await expect(pending).toBeVisible()
  const after = await pending.boundingBox()
  if (!before || !after) throw new Error("Missing feedback")
  expect(Math.abs(before.y + before.height / 2 - after.y - after.height / 2)).toBeLessThan(3)
  release()
  const body = (await (await applied).json()) as Schemas.ApplyResponse
  expect(body.applied.map((a) => a.target.name)).toEqual(["web"])
  expect(await page.locator("body").getAttribute("data-dialog")).toBeNull()
  await link(page, "redis").click({ button: "right" })
  await item(page, "Restart").click()
  await expect(page.getByRole("dialog", { name: "Restart redis" })).toContainText(
    "redis may be down",
  )
})

test("a new group can be renamed from the sidebar", async ({ page }) => {
  await page.goto(shop)
  await check(page, "web").click()
  await check(page, "worker").click()
  await page.getByRole("button", { name: "Move to group" }).click()
  const dialog = page.getByRole("dialog")
  await expect(dialog.getByRole("radio", { name: /shop.*Current group/ })).toBeVisible()
  await dialog.getByRole("radio", { name: "New group" }).click()
  const save = async (name: string, action: string) => {
    await dialog.getByRole("textbox").fill(name)
    const applied = page.waitForResponse("**/api/v1/projects/shop/apply")
    await dialog.getByRole("button", { name: action }).click()
    const body = (await (await applied).json()) as Schemas.ApplyResponse
    expect(body.applied.map((a) => a.target.name).sort()).toEqual(["web", "worker"])
  }
  await save("front", "Move to group")
  const sidebar = page.getByRole("navigation", { name: "Project sections" })
  await sidebar.getByRole("button", { name: "More actions for front", exact: true }).click()
  await expect(item(page, "Restart")).toBeVisible()
  await item(page, "Rename group").click()
  await save("storefront", "Rename group")
  await expect(sidebar.getByRole("button", { name: "More actions for storefront" })).toBeVisible()
})
