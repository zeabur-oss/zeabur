import type { Page } from "@playwright/test"

import { expect, test } from "../fixtures"

test.use({ demoEnv: { ZEABUR_DEMO_TOOLS: "1" } })

const dock = (page: Page) => page.getByRole("region", { name: "Terminal" })
const places = (page: Page) =>
  dock(page).getByRole("navigation", { name: "Where to open a terminal" })
const openDock = (page: Page) => page.getByRole("button", { name: "Terminal", exact: true }).click()
const prompt = (server: string) => `root@${server}:~#`

/** As on the person's own computer: in Zeabur Desktop, or in a browser. */
const onThisComputer = (page: Page, ownTerminal: "app" | "command") =>
  page.route("**/api/v1/account", async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), ownTerminal } })
  })

/** Answers each terminal the page asks for, and keeps what it asked. */
async function terminals(page: Page, answer: object) {
  const asked: unknown[] = []
  await page.route("**/api/v1/terminals", async (route) => {
    asked.push(route.request().postDataJSON())
    await route.fulfill({ json: answer })
  })
  return asked
}

test("one press opens a server's terminal, and the page behind it stays", async ({ page }) => {
  await page.goto("/cluster")
  await page.getByRole("button", { name: "Server terminal on vps-3" }).click()
  await expect(dock(page).getByRole("tab", { name: "Server vps-3" })).toBeVisible()
  await expect(dock(page)).toContainText(prompt("vps-3"))
  await expect(dock(page)).toContainText(
    "You are root on vps-3. A cluster event records who opened",
  )
  await expect(page.getByRole("dialog")).toBeHidden()
  await expect(page).toHaveURL(/\/cluster$/)
})

test("each server has a terminal of its own", async ({ page }) => {
  await page.goto("/cluster")
  await page.getByRole("button", { name: "Server terminal on vps-3" }).click()
  await expect(dock(page)).toContainText(prompt("vps-3"))
  await page.getByRole("button", { name: "Server terminal on vps-2" }).click()
  await expect(dock(page).getByRole("tab", { name: "Server vps-2" })).toHaveAttribute(
    "aria-selected",
    "true",
  )
  await expect(dock(page)).toContainText(prompt("vps-2"))
  await expect(dock(page).getByRole("tab", { name: "Server vps-3" })).toBeVisible()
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
  await expect(dock(page)).toContainText(prompt("vps-1"))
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

test("in Zeabur Desktop, each terminal opens outside the page", async ({ page }) => {
  await onThisComputer(page, "app")
  const asked = await terminals(page, { type: "opened", debug: false })
  await page.goto("/cluster")
  await page.getByRole("button", { name: "Server terminal on vps-3" }).click()
  await expect.poll(() => asked).toEqual([{ op: "server", node: "vps-3" }])
  await expect(page.getByRole("button", { name: "Terminal", exact: true })).toBeHidden()
  await page.keyboard.press("Control+Backquote")
  await expect(dock(page)).toBeHidden()

  await page.goto("/projects/shop/databases/postgresql/orders?tab=logs")
  await page.getByRole("button", { name: "Log options" }).click()
  await page.getByRole("menuitem", { name: /terminal/i }).click()
  await expect
    .poll(() => asked.at(-1))
    .toMatchObject({ op: "database", project: "shop", name: "orders" })
})

test("Zeabur Desktop says what it did when it is not what the person chose", async ({ page }) => {
  await onThisComputer(page, "app")
  await terminals(page, { type: "opened", debug: false, limitHours: 4, missingApp: "Ghostty" })
  await page.goto("/cluster")
  await page.getByRole("button", { name: "Server terminal on vps-3" }).click()
  await expect(page.getByText("Couldn't find Ghostty")).toBeVisible()
  await expect(page.getByText("as root")).toBeVisible()
})

test("a second press while a terminal opens does not open another", async ({ page }) => {
  await onThisComputer(page, "app")
  let answer = () => {}
  const answered = new Promise<void>((resolve) => (answer = resolve))
  let asked = 0
  await page.route("**/api/v1/terminals", async (route) => {
    asked += 1
    await answered
    await route.fulfill({ json: { type: "opened", debug: false, limitHours: 4 } })
  })
  await page.goto("/cluster")
  const button = page.getByRole("button", { name: "Server terminal on vps-3" })
  await button.click()
  await expect(button).toHaveAttribute("aria-busy", "true")
  await button.click({ force: true })
  answer()
  await expect(page.getByText("Opened a terminal for vps-3 as root")).toBeVisible()
  await expect(button).toBeEnabled()
  expect(asked).toBe(1)
})

test("a terminal app that does not start leaves its reason and the command", async ({ page }) => {
  await onThisComputer(page, "app")
  const said = "The application cannot be opened."
  await terminals(page, { type: "command", why: "notStarted", command: "kubectl version", said })
  await page.goto("/cluster")
  await page.getByRole("button", { name: "Server terminal on vps-3" }).click()
  const dialog = page.getByRole("dialog", { name: "Open a terminal for vps-3" })
  await expect(dialog.getByText(said)).toBeVisible()
  await expect(dialog.getByText("kubectl version")).toBeVisible()
})

test("without a way to open one, the command is there to copy", async ({ page }) => {
  await onThisComputer(page, "command")
  const command = "kubectl --context=home debug node/vps-3 -it"
  await terminals(page, { type: "command", why: "browser", command })
  await page.goto("/cluster")
  await page.getByRole("button", { name: "Server terminal on vps-3" }).click()
  const dialog = page.getByRole("dialog", { name: "Open a terminal for vps-3" })
  await expect(dialog.getByText(command)).toBeVisible()
  await expect(dialog.getByText("shell as root on vps-3")).toBeVisible()
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"])
  await dialog.getByRole("button", { name: "Copy the command" }).click()
  await expect(dialog.getByRole("button", { name: "Copied" })).toBeVisible()
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(command)
  await dialog.getByRole("button", { name: "Close" }).last().click()
  // The other terminals stay in the page.
  await openDock(page)
  await expect(places(page).getByRole("button", { name: "Servers" })).toBeVisible()
})
