import type { Page } from "@playwright/test"

import { answer, refuse } from "../api"
import type { ToolsStatus } from "../../src/api/zeabur.ts"
import { expect, test } from "../fixtures"

test.use({ demoEnv: { ZEABUR_DEMO_TOOLS: "1" } })

const dock = (page: Page) => page.getByRole("region", { name: "Terminal" })

const stopped = (unavailable: ToolsStatus["unavailable"]): ToolsStatus => ({
  namespace: "zeabur-terminals",
  available: false,
  unavailable,
  pods: [],
  deleted: [],
})

async function openPicker(page: Page, unavailable: ToolsStatus["unavailable"]) {
  await answer(page, "listToolsPods", ["shop"], stopped(unavailable))
  await page.goto("/projects/shop/services/Deployment/web")
  await page
    .getByRole("navigation", { name: "Project sections" })
    .getByRole("button", { name: "Terminal" })
    .click()
}

test("the picker says that tools are off where one looks for them, and a container opens", async ({
  page,
}) => {
  await openPicker(page, "disabled-by-admin")
  await expect(dock(page)).not.toContainText("ownAccess.terminals")
  await dock(page).getByRole("button", { name: "kubectl" }).click()
  await expect(dock(page)).toContainText("ownAccess.terminals")
  await expect(dock(page).getByRole("button", { name: /Connect$/ })).toBeHidden()
  await page.keyboard.press("ControlOrMeta+k")
  await page.getByRole("combobox", { name: /^Jump to/ }).fill("terminal")
  await expect(page.getByRole("option", { name: /Hide terminal/i })).toBeVisible()
  await expect(page.getByRole("option", { name: "Open kubectl terminal" })).toBeHidden()
  await page.keyboard.press("Escape")
  await dock(page).getByRole("button", { name: "web", exact: true }).click()
  await dock(page)
    .getByRole("button", { name: /Connect$/ })
    .first()
    .click()
  await expect(dock(page).getByText("Connected", { exact: true })).toBeVisible()

  await answer(page, "getClusterTools", [], stopped("disabled-by-admin"))
  await page.goto("/cluster")
  await expect(page.getByRole("heading", { name: "Needs attention" })).toBeVisible()
  await expect(page.getByRole("button", { name: "Open kubectl terminal" })).toBeHidden()
  await expect(page.getByRole("button", { name: "Server terminal on vps-3" })).toBeHidden()
  await page.goto("/cluster/servers/vps-3")
  await expect(page.getByRole("button", { name: "Maintain", exact: true })).toBeVisible()
  await expect(page.getByRole("button", { name: "Server terminal on vps-3" })).toBeHidden()
  await page.getByRole("button", { name: "Maintain", exact: true }).click()
  await expect(page.getByRole("radio", { name: /Move the replicas/ })).toBeDisabled()
  await expect(page.getByRole("button", { name: "Start maintenance" })).toBeEnabled()
})

test("a member sees who can turn tools on", async ({ page }) => {
  await answer(page, "getClusterAdmin", [], { allowed: false })
  await openPicker(page, "disabled-by-admin")
  await dock(page).getByRole("button", { name: "kubectl" }).click()
  await expect(dock(page)).toContainText("A cluster administrator can turn them on")
  await expect(dock(page)).not.toContainText("ownAccess")
})

test("a failed check lets the person try and read the start failure", async ({ page }) => {
  await refuse(page, "planProject", ["shop", { changes: [{ op: "clusterTools" }] }], {
    status: 503,
    type: "/problems/unavailable",
    kind: "unavailable",
    code: "unavailable",
    title: "Tools check failed",
    detail: "Tools check failed",
    summary: { key: "problem.summary.toolsUnavailable" },
    fix: "Try again in a moment.",
  })
  await openPicker(page, "unavailable")
  await dock(page).getByRole("button", { name: "kubectl" }).click()
  await dock(page)
    .getByRole("button", { name: /Connect$/ })
    .click()
  await expect(page.getByText(/check whether it can open a kubectl terminal/)).toBeVisible()
})

test("the cluster launcher follows a change while the page stays open", async ({ page }) => {
  await page.clock.install()
  await page.goto("/cluster")
  const launcher = page.getByRole("button", { name: "Open kubectl terminal" })
  await expect(launcher).toBeVisible()
  await answer(page, "getClusterTools", [], stopped("disabled-by-admin"))
  await page.clock.fastForward(30_000)
  await expect(launcher).toBeHidden()
})

test("an open server terminal disconnects only when the check confirms tools are off", async ({
  page,
}) => {
  await page.clock.install()
  await page.goto("/cluster/servers/vps-3")
  await page.getByRole("button", { name: "Server terminal on vps-3" }).click()
  const connected = dock(page).getByText("Connected", { exact: true })
  await expect(connected).toBeVisible()

  await answer(page, "getClusterTools", [], stopped("unavailable"))
  const checked = page.waitForResponse("**/api/v1/cluster/tools")
  await page.clock.fastForward(16_000)
  await checked
  await expect(connected).toBeVisible()
  await answer(page, "getClusterTools", [], stopped("disabled-by-admin"))
  await page.clock.fastForward(16_000)
  await expect(dock(page)).toContainText("ownAccess.terminals")
  await expect(connected).toBeHidden()
  await expect(dock(page).getByRole("button", { name: "Reconnect" })).toBeHidden()
})
