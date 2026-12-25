import type { Page } from "@playwright/test"

import { expect, test } from "../fixtures"
import { ownNodeShells } from "../node-shells"

const dock = (page: Page) => page.getByRole("region", { name: "Terminal" })
const places = (page: Page) =>
  dock(page).getByRole("navigation", { name: "Where to open a terminal" })
const openDock = (page: Page) => page.getByRole("button", { name: "Terminal", exact: true }).click()

const APPLY = "**/api/v1/cluster/node-shells/apply"

/** Makes opening a terminal need a change to the namespace the terminals run in. */
const withNamespaceChange = (page: Page) =>
  ownNodeShells(page, (plan) => {
    const [first] = plan.writes
    if (!first) throw new Error("the plan has no writes")
    const target = {
      apiVersion: "v1",
      kind: "Namespace",
      plural: "namespaces",
      namespace: "",
      name: plan.namespace,
    }
    const namespace = { ...first, target, write: { type: "patch" as const, operations: [] } }
    return { ...plan, writes: [namespace, ...plan.writes] }
  })

test.beforeEach(({ page }) => ownNodeShells(page))
test.afterEach(({ page }) => page.unrouteAll({ behavior: "ignoreErrors" }))

test("one press opens a server's terminal, and the page behind it stays", async ({ page }) => {
  await page.goto("/cluster")
  await page.getByRole("button", { name: "Server terminal on vps-3" }).click()
  await expect(dock(page).getByRole("tab", { name: "Server vps-3" })).toBeVisible()
  await expect(dock(page)).toContainText("You are root on vps-3.")
  await expect(dock(page)).toContainText("30 minutes")
  await expect(page.getByRole("dialog")).toBeHidden()
  await expect(page).toHaveURL(/\/cluster$/)
})

test("on the cluster's pages, the picker lists the servers at once", async ({ page }) => {
  await page.goto("/cluster")
  await openDock(page)
  await expect(places(page).getByRole("button", { name: "Servers" })).toHaveAttribute(
    "aria-current",
    "true",
  )
  await dock(page)
    .getByRole("listitem")
    .filter({ hasText: "vps-1" })
    .getByRole("button", { name: /Connect$/ })
    .click()
  await expect(dock(page)).toContainText("You are root on vps-1.")
})

test("a server that does not answer is listed and cannot be connected to", async ({ page }) => {
  await page.route("**/api/v1/cluster/nodes", async (route) => {
    if (route.request().method() !== "GET") return route.fallback()
    const response = await route.fetch()
    const body = await response.json()
    for (const node of body.items)
      if (node.name === "vps-3")
        node.issues = [{ id: "vps-3", kind: "notReady", health: "fail", values: {} }]
    await route.fulfill({ response, json: body })
  })
  await page.goto("/cluster")
  await openDock(page)
  const rows = dock(page).getByRole("listitem")
  await expect(rows.filter({ hasText: "vps-1" }).getByRole("button")).toBeEnabled()
  await expect(rows.filter({ hasText: "vps-3" }).getByRole("button")).toHaveCount(0)
})

test("a person who does not manage the cluster gets no server terminal", async ({ page }) => {
  await page.route("**/api/v1/account", async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), clusterAdmin: false } })
  })
  await page.goto("/projects/shop/services/Deployment/web")
  const account = page.waitForResponse("**/api/v1/account")
  await openDock(page)
  await account
  await expect(places(page).getByRole("button", { name: "web" })).toBeVisible()
  await expect(places(page).getByRole("button", { name: "Servers" })).toBeHidden()
})

test("a change to the namespace the terminals run in is reviewed first", async ({ page }) => {
  await withNamespaceChange(page)
  let applied = false
  await page.route(APPLY, async (route) => {
    applied = true
    await route.abort()
  })
  await page.goto("/cluster")
  await page.getByRole("button", { name: "Server terminal on vps-3" }).click()
  const review = page.getByRole("dialog", { name: "Open a server terminal on vps-3" })
  await expect(review.getByRole("button", { name: "Open terminal" })).toBeEnabled()
  expect(applied).toBe(false)
  await review.getByRole("button", { name: "Cancel" }).click()
  await expect(dock(page).getByRole("tab", { name: "Server vps-3" })).toBeHidden()
})

test("the terminal opens once that change is approved", async ({ page }) => {
  await withNamespaceChange(page)
  // The demo has the namespace as it should be, so only the pod is written.
  await page.route(APPLY, async (route) => {
    const { writes } = route.request().postDataJSON()
    await route.continue({ postData: { writes: writes.slice(1) } })
  })
  await page.goto("/cluster")
  await page.getByRole("button", { name: "Server terminal on vps-3" }).click()
  await page
    .getByRole("dialog", { name: "Open a server terminal on vps-3" })
    .getByRole("button", { name: "Open terminal" })
    .click()
  await expect(dock(page)).toContainText("You are root on vps-3.")
})

test("a terminal that could not start says why and can be tried again", async ({ page }) => {
  await page.route(APPLY, (route) => route.abort(), { times: 1 })
  await page.goto("/cluster")
  await page.getByRole("button", { name: "Server terminal on vps-3" }).click()
  await dock(page).getByRole("button", { name: "Try again" }).click()
  await expect(dock(page)).toContainText("You are root on vps-3.")
})

test("a terminal in use stays when asking for it again fails", async ({ page }) => {
  await page.goto("/cluster")
  const ask = page.getByRole("button", { name: "Server terminal on vps-3" })
  await ask.click()
  await expect(dock(page)).toContainText("You are root on vps-3.")
  await page.route("**/api/v1/cluster/node-shells", (route) => route.abort())
  await ask.click()
  await expect(dock(page).getByRole("button", { name: "Try again" })).toBeVisible()
  await expect(dock(page)).toContainText("You are root on vps-3.")
})

test("asking again while a terminal starts does not start a second one", async ({ page }) => {
  let applies = 0
  let release = () => {}
  const held = new Promise<void>((resolve) => {
    release = resolve
  })
  await page.route(APPLY, async (route) => {
    applies += 1
    await held
    await route.fallback()
  })
  await page.goto("/cluster")
  const ask = page.getByRole("button", { name: "Server terminal on vps-3" })
  await ask.click()
  await expect.poll(() => applies).toBe(1)
  await ask.click()
  release()
  await expect(dock(page)).toContainText("You are root on vps-3.")
  expect(applies).toBe(1)
})

test("pressing Reopen twice opens one terminal", async ({ page }) => {
  let end = () => {}
  await page.routeWebSocket(/\/node-shells\/[^/]+\/terminal/, (socket) => {
    const server = socket.connectToServer()
    end = () => {
      void server.close()
      void socket.close({ code: 1000 })
    }
  })
  await page.goto("/cluster")
  await page.getByRole("button", { name: "Server terminal on vps-3" }).click()
  await expect(dock(page).getByText("Connected", { exact: true })).toBeVisible()

  // The server removes the pod with the session; the demo's does not know that it ended.
  await page.route("**/api/v1/cluster/node-shells", async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), shells: [] } })
  })
  end()
  let applies = 0
  let release = () => {}
  const held = new Promise<void>((resolve) => {
    release = resolve
  })
  await page.route(APPLY, async (route) => {
    applies += 1
    await held
    await route.fallback()
  })
  const reopen = dock(page).getByRole("button", { name: "Reopen" })
  await reopen.click()
  await expect.poll(() => applies).toBe(1)
  await expect(reopen).toBeDisabled()
  await reopen.dispatchEvent("click")
  await page.unroute("**/api/v1/cluster/node-shells")
  release()
  await expect(dock(page).getByText("Connected", { exact: true })).toBeVisible()
  expect(applies).toBe(1)
})

test("a terminal whose pod is gone before it ran can be opened again", async ({ page }) => {
  await page.route("**/api/v1/cluster/node-shells", async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), shells: [] } })
  })
  await page.goto("/cluster")
  await page.getByRole("button", { name: "Server terminal on vps-3" }).click()
  const reopen = dock(page).getByRole("button", { name: "Reopen" })
  await expect(reopen).toBeVisible()
  await page.unroute("**/api/v1/cluster/node-shells")
  await reopen.click()
  await expect(dock(page)).toContainText("You are root on vps-3.")
})
