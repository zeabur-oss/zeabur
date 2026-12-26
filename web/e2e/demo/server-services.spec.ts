import type { Page } from "@playwright/test"
import { change } from "../api"
import { test, expect } from "../fixtures"

const url = "/cluster/servers/vps-2"
const table = (page: Page) => page.getByRole("table", { name: "Running services" })
const box = (page: Page, name: string) => table(page).getByRole("checkbox", { name, exact: true })
const item = (page: Page, name: string) => page.getByRole("menuitem", { name, exact: true })
async function choose(page: Page) {
  await page.goto(url)
  await box(page, "api").click()
  await box(page, "dashboard").click()
  await page.getByRole("button", { name: "Restart", exact: true }).click()
  return page.getByRole("dialog")
}

async function review(page: Page) {
  const dialog = await choose(page)
  await expect(dialog).toContainText("shop/api")
  await expect(dialog).toContainText("analytics/dashboard")
  await expect(dialog).toContainText("other servers")
  return dialog.getByRole("button", { name: "Restart", exact: true })
}

test("headers sort and the keyboard opens resource limits", async ({ page }) => {
  await page.goto(url)
  const list = table(page)
  await expect(list.getByRole("columnheader", { name: "Memory" })).toHaveAttribute(
    "aria-sort",
    "descending",
  )
  await expect(list.getByText("Close to the limit").first()).toBeVisible()
  const cpu = list.getByRole("columnheader", { name: "CPU" })
  await cpu.getByRole("button").press("Enter")
  await expect(cpu).toHaveAttribute("aria-sort", "descending")
  await cpu.getByRole("button").click()
  await expect(cpu).toHaveAttribute("aria-sort", "ascending")
  await list.getByRole("link", { name: "api", exact: true }).press("Shift+F10")
  await expect(item(page, "Restart")).toBeVisible()
  await expect(item(page, "Move to group")).toHaveCount(0)
  await item(page, "Change resource limits").press("Enter")
  await expect(page).toHaveURL(/shop\/services\/Deployment\/api\?tab=settings#compute/)
})

test("a long press selects and a right click restarts the whole service", async ({ page }) => {
  await page.goto(url)
  const api = table(page).getByRole("link", { name: "api", exact: true })
  await api.dispatchEvent("pointerdown", { pointerType: "touch", clientX: 375, clientY: 350 })
  await expect(item(page, "Select")).toBeVisible()
  await api.dispatchEvent("pointerup", { pointerType: "touch" })
  await item(page, "Select").click()
  await expect(box(page, "api")).toBeChecked()
  await api.click({ button: "right" })
  await item(page, "Restart").click()
  await expect(page.getByRole("dialog")).toContainText("other servers")
})

test("a refused plan names every service left alone", async ({ page }) => {
  await page.route("**/api/v1/projects/analytics/plan", (route) => route.fulfill({ status: 403 }))
  const dialog = await choose(page)
  await expect(dialog).toContainText("Couldn't restart")
  await expect(dialog).toContainText("shop/api")
  await expect(dialog).toContainText("analytics/dashboard")
  await expect(dialog.getByRole("button", { name: "Restart" })).toHaveCount(0)
})

test("one confirmation restarts both projects", async ({ page }) => {
  const confirm = await review(page)
  const applied = ["shop", "analytics"].map((name) =>
    page.waitForResponse("**/projects/" + name + "/apply"),
  )
  await confirm.click()
  const [shop, analytics] = await Promise.all(applied.map(async (r) => (await r).json()))
  expect(shop.applied[0].target.name).toBe("api")
  expect(analytics.applied[0].target.name).toBe("dashboard")
})

test("a viewer can select only in writable projects", async ({ page }) => {
  await change(page, "listNodeServices", ["vps-2"], (body) => {
    for (const row of body.items)
      if (row.actions?.namespace === "shop") {
        row.actions.canChange = false
        row.actions.canReadLogs = false
      }
    return body
  })
  await page.goto(url)
  await table(page).getByRole("button", { name: "More actions for api", exact: true }).click()
  await expect(item(page, "View usage")).toBeVisible()
  for (const name of ["Restart", "View logs", "Change resource limits", "Select"])
    await expect(item(page, name)).toHaveCount(0)
  await expect(box(page, "api")).toHaveCount(0)
  await expect(box(page, "dashboard")).toBeAttached()
})

test("missing node usage leaves system usage unknown", async ({ page }) => {
  await page.goto("/cluster/servers/vps-3")
  await expect(table(page).getByRole("row", { name: /System/ })).toContainText(/Not read.*Not read/)
})

for (const kind of ["changed", "forbidden"] as const) {
  test("a second project that is " + kind + " leaves the first alone", async ({ page }) => {
    const applied: string[] = []
    await page.route("**/api/v1/projects/*/apply", async (route) => {
      const project = route.request().url().split("/").at(-2) ?? ""
      applied.push(project)
      if (applied.length !== 2) return route.continue()
      const status = kind === "changed" ? 409 : 403
      await route.fulfill({
        status,
        contentType: "application/problem+json",
        json: {
          kind,
          status,
          type: "/problems/" + kind,
          title: "",
          detail: "",
          fix: "Review the changes again.",
          summary: { key: "problem.summary." + kind },
        },
      })
    })
    const confirm = await review(page)
    await confirm.click()
    const dialog = page.getByRole("dialog")
    if (kind === "changed") {
      await expect(dialog).toContainText("Review it again")
      const second = applied[1]
      const success = page.waitForResponse("**/projects/" + second + "/apply")
      await confirm.click()
      expect((await success).ok()).toBe(true)
      expect(applied.slice(1)).toEqual([second, second])
    } else {
      await expect(dialog).toContainText("Couldn't restart")
      const missed = applied[1] === "shop" ? "shop/api" : "analytics/dashboard"
      await expect(dialog).toContainText("Couldn't restart " + missed)
      await expect(confirm).toBeDisabled()
    }
  })
}

test("a partial scan asks before restarting", async ({ page }) => {
  await change(page, "listNodeServices", ["vps-2"], (body) => {
    body.podScan = "partial"
    for (const row of body.items) if (row.actions) row.actions.elsewhere = false
    return body
  })
  await page.goto(url)
  await box(page, "api").click()
  await page.getByRole("button", { name: "Restart", exact: true }).click()
  await expect(page.getByRole("dialog")).toContainText("Replicas on other servers may restart too.")
})

test("a metrics refusal names the missing permission", async ({ page }) => {
  await change(page, "listNodeServices", ["vps-2"], (body) => ({
    ...body,
    usageError: { code: 403, message: "", reason: "Forbidden" },
  }))
  await page.goto(url)
  await page.getByRole("button", { name: "Details", exact: true }).click()
  await expect(page.getByRole("main")).toContainText("list pods.metrics.k8s.io")
})

test("only matching names need a kind", async ({ page }) => {
  await change(page, "listNodeServices", ["vps-2"], (body) => {
    const api = body.items.find((i) => i.actions?.name === "api")
    if (!api?.actions) throw Error("Missing api")
    body.items.push({
      ...api,
      workload: { ...api.workload, kind: "StatefulSet" },
      actions: { ...api.actions, id: "copy", kind: "StatefulSet" },
    })
    return body
  })
  await page.goto(url)
  await expect(box(page, "dashboard")).toBeAttached()
  await expect(table(page).getByRole("link", { name: "api (StatefulSet)" })).toBeVisible()
  await box(page, "shop/api (Deployment)").click()
  await table(page).getByRole("button", { name: "More actions for shop/api (Deployment)" }).click()
  await item(page, "Restart").click()
  const dialog = page.getByRole("dialog")
  await expect(dialog).toContainText("api (Deployment)")
  const applied = page.waitForResponse("**/projects/shop/apply")
  await dialog.getByRole("button", { name: "Restart", exact: true }).click()
  expect((await applied).ok()).toBe(true)
  await expect(dialog).toBeHidden()
  await expect(page.locator("[data-sonner-toast]")).toContainText("shop/api (Deployment)")
})

test("a conflict reviews only untouched services", async ({ page }) => {
  await change(page, "listNodeServices", ["vps-2"], (body) => {
    const api = body.items.find((i) => i.actions?.name === "api")
    if (!api?.actions) throw Error("Missing api")
    body.items = body.items.filter((i) => i.actions?.name === "dashboard")
    for (const name of ["api", "web", "worker"])
      body.items.push({
        ...api,
        usage: { memory: "40Gi", pods: String(api.replicas) },
        workload: { ...api.workload, name },
        actions: { ...api.actions, id: name, name },
      })
    return body
  })
  const target = (name: string) => ({
    name,
    namespace: "shop",
    kind: "Deployment",
    apiVersion: "apps/v1",
    verb: "patch",
  })
  await page.route("**/projects/shop/apply", (route) =>
    route.fulfill({
      status: 409,
      contentType: "application/problem+json",
      json: {
        kind: "changed",
        status: 409,
        type: "/problems/changed",
        title: "",
        detail: "",
        fix: "Review again",
        summary: { key: "problem.summary.changed" },
        applied: [target("api")],
        unknown: target("web"),
      },
    }),
  )
  await page.goto(url)
  for (const name of ["api", "web", "worker", "dashboard"]) await box(page, name).click()
  await page.getByRole("button", { name: "Restart", exact: true }).click()
  const dialog = page.getByRole("dialog")
  await dialog.getByRole("button", { name: "Restart", exact: true }).click()
  await expect(dialog).toContainText("Review it again")
  await expect(dialog).toContainText("Couldn't tell whether shop/web restarted.")
  await expect(dialog).toContainText("shop/worker")
  await expect(dialog).toContainText("analytics/dashboard")
  await expect(dialog).toHaveAccessibleName("Restart 2 services")
  await dialog.getByRole("button", { name: "Close" }).click()
  await expect(box(page, "api")).not.toBeChecked()
  await expect(box(page, "worker")).toBeChecked()
})

async function conflict(page: Page) {
  await page.route("**/projects/*/apply", (route) =>
    route.fulfill({
      status: 409,
      contentType: "application/problem+json",
      json: {
        kind: "changed",
        status: 409,
        type: "/problems/changed",
        summary: { key: "problem.summary.changed" },
        title: "",
        detail: "",
        fix: "Review again",
      },
    }),
  )
}

test("a fresh review skips a service scaled to zero", async ({ page }) => {
  const confirm = await review(page)
  for (const project of ["shop", "analytics"])
    await change(page, "planProject", [project, { changes: [] }], (plan) => {
      for (const rollout of plan.preview.rollouts) rollout.replicas = 0
      return plan
    })
  await conflict(page)
  await confirm.click()
  const dialog = page.getByRole("dialog")
  await expect(dialog).toContainText("No services to restart")
  await expect(dialog).toContainText("shop/api won't restart")
  await expect(dialog).toContainText("Set to 0 replicas.")
  await expect(dialog.getByRole("button")).toHaveAccessibleName("Close")
})

test("a new review leaves out a replacement on the server", async ({ page }) => {
  const confirm = await review(page)
  await change(page, "listNodeServices", ["vps-2"], (body) => {
    for (const { actions } of body.items)
      if (actions?.name === "api") actions.createdAt = "2026-10-26T06:00:00Z"
    body.podScan = "partial"
    return body
  })
  await conflict(page)
  await confirm.click()
  const dialog = page.getByRole("dialog")
  await expect(dialog).toContainText("Replicas on other servers may restart too.")
  await expect(dialog).toHaveAccessibleName("Restart 1 service")
  await expect(dialog).toContainText("analytics/dashboard")
  await dialog.getByRole("button", { name: "Close" }).click()
  await expect(box(page, "api")).not.toBeChecked()
  await expect(box(page, "dashboard")).toBeChecked()
})
