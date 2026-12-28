import type { Page } from "@playwright/test"
import type { Schemas } from "../../src/api/client"
import { change, hold } from "../api"
import { comeBack, expect, test } from "../fixtures"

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
  await expect(review).toContainText("redis will be offline")
  await expect(review).toContainText("for web requires at least one ready replica")
  await expect(review).toContainText("nightly-report won't restart")
  await expect(review).toContainText("It still runs on schedule")
  const applied = page.waitForResponse("**/api/v1/projects/shop/apply")
  await review.getByRole("button", { name: "Restart" }).click()
  const body = (await (await applied).json()) as Schemas.ApplyResponse
  expect(body.applied.map((a) => a.target.name).sort()).toEqual(["redis", "web"])
  await expect(check(page, "web")).not.toBeChecked()
  await expect(check(page, "nightly-report")).toBeChecked()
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
    "redis will be offline",
  )
})

test("a second restart asked for during the first acts on its own service", async ({ page }) => {
  await page.goto(shop)
  let release!: () => void
  await hold(
    page,
    "planProject",
    ["shop", { changes: [] }],
    new Promise<void>((resolve) => {
      release = resolve
    }),
  )
  const applied = page.waitForResponse("**/api/v1/projects/shop/apply")
  for (const name of ["web", "redis"]) {
    await link(page, name).click({ button: "right" })
    await item(page, "Restart").click()
  }
  await expect(page.getByRole("status").filter({ hasText: "Checking changes" })).toHaveCount(2)
  release()
  const body = (await (await applied).json()) as Schemas.ApplyResponse
  expect(body.applied.map((a) => a.target.name)).toEqual(["web"])
  const review = page.getByRole("dialog", { name: "Restart redis" })
  await expect(review).toContainText("redis will be offline")
  await expect(review).not.toContainText("web")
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

test("renaming follows service groups and leaves databases in place", async ({ page }) => {
  await change(page, "getProject", ["shop"], (body) => {
    const ref = {
      apiVersion: "apps.example.com/v1",
      kind: "App",
      name: "site",
      uid: "site",
      controller: true,
    }
    body.owners = [{ ...ref, id: "site", metadata: { name: "site", uid: "site" }, rollup: "ok" }]
    for (const s of body.services) {
      if (s.name === "web" || s.name === "worker") s.ownerReferences = [ref]
      s.group = s.name === "web" ? "front" : "jobs"
    }
    return body
  })
  await change(page, "getProjectDatabases", ["shop"], (body) => {
    for (const db of body.items) if (db.name === "orders") db.group = "front"
    return body
  })
  // The menu opens before the databases are read.
  let answer = () => {}
  const opened = new Promise<void>((resolve) => (answer = resolve))
  await page.route("**/api/v1/projects/shop/databases", async (route) => {
    await opened
    await route.fallback()
  })
  await page.goto(shop)
  const sidebar = page.getByRole("navigation", { name: "Project sections" })
  await sidebar.getByRole("button", { name: "More actions for front", exact: true }).click()
  await item(page, "Rename group").click()
  const dialog = page.getByRole("dialog")
  await expect
    .soft(dialog.getByRole("button", { name: "Rename group" }))
    .toBeDisabled({ timeout: 1500 })
  await expect.soft(dialog).not.toContainText("worker", { timeout: 1500 })
  answer()
  await expect(dialog).toContainText("orders will stay in the group front")
  await dialog.getByRole("textbox").fill("store")
  const applied = page.waitForResponse("**/projects/shop/apply")
  await dialog.getByRole("button", { name: "Rename group" }).click()
  const body = (await (await applied).json()) as Schemas.ApplyResponse
  expect(body.applied.map((a) => a.target.name)).toEqual(["web"])
})

test("a replacement closes the menu and loses selection", async ({ page }) => {
  await page.goto(shop)
  await check(page, "web").click()
  await check(page, "worker").click()
  await link(page, "web").click({ button: "right" })
  await expect(item(page, "Restart")).toBeVisible()
  await change(page, "getProject", ["shop"], (body) => {
    for (const service of body.services)
      if (service.name === "worker") service.createdAt = "2026-10-26T06:00:00Z"
    return body
  })
  await comeBack(page)
  await expect(page.getByRole("menu")).toBeHidden()
  await expect(check(page, "worker")).not.toBeChecked()
  await expect(check(page, "web")).toBeChecked()
})

test("a paused deployment has nothing to restart", async ({ page }) => {
  await change(page, "planProject", ["shop", { changes: [] }], (plan) => {
    for (const { before } of plan.objects) if (before) before.spec = { paused: true }
    return plan
  })
  await page.goto(shop)
  await link(page, "web").click({ button: "right" })
  await item(page, "Restart").click()
  const dialog = page.getByRole("dialog")
  await expect(dialog).toContainText("web won't restart")
  await expect(dialog).toContainText("Paused")
  await expect(dialog).toContainText("No services to restart")
  await expect(dialog.getByRole("button")).toHaveAccessibleName("Close")
})

test("a removed row loses its range anchor", async ({ page }) => {
  await page.goto(shop)
  const boxes = table(page).getByRole("checkbox")
  const first = boxes.first()
  await first.click()
  const name = await first.getAttribute("aria-label")
  if (!name) throw Error("Missing row name")
  let gone = true
  await change(page, "getProject", ["shop"], (body) => {
    if (gone) body.services = body.services.filter((s) => s.name !== name)
    return body
  })
  await comeBack(page)
  await expect(check(page, name)).not.toBeAttached()
  gone = false
  await comeBack(page)
  await expect(check(page, name)).toBeAttached()
  await expect.soft(check(page, name)).not.toBeChecked({ timeout: 1000 })
  await boxes.nth(2).click({ modifiers: ["Shift"] })
  await expect(boxes.nth(1)).not.toBeChecked()
})

test("a mixed review writes only the running service", async ({ page }) => {
  await change(page, "planProject", ["shop", { changes: [] }], (plan) => {
    for (const { before, target } of plan.objects)
      if (before && target.name === "web") before.spec = { paused: true }
    for (const r of plan.preview.rollouts) if (r.workload.name === "worker") r.replicas = 0
    return plan
  })
  await page.goto(shop)
  for (const name of ["web", "worker", "redis"]) await check(page, name).click()
  await page.getByRole("button", { name: "Restart", exact: true }).click()
  const dialog = page.getByRole("dialog")
  await expect(dialog).toHaveAccessibleName("Restart 1 service")
  await expect(dialog).toContainText("web won't restart")
  await expect(dialog).toContainText("worker won't restart")
  const applied = page.waitForResponse("**/projects/shop/apply")
  await dialog.getByRole("button", { name: "Restart", exact: true }).click()
  const body = (await (await applied).json()) as Schemas.ApplyResponse
  expect(body.applied.map((a) => a.target.name)).toEqual(["redis"])
  await expect(check(page, "redis")).not.toBeChecked()
  await expect(check(page, "worker")).toBeChecked()
})
