import { expect, openReplicas, openTerminalFromLogs, test } from "../fixtures"
import type { Page } from "@playwright/test"

const logs = (service: string) => `/projects/shop/services/Deployment/${service}?tab=logs`
const lines = (page: Page) => page.getByRole("log", { name: "Log lines" })
const run = (page: Page) => page.getByRole("combobox", { name: "Run" })

async function chooseRun(page: Page, name: string) {
  await run(page).click()
  await page.getByRole("option", { name }).click()
  await expect(run(page)).toHaveText(name)
}

test("a crashing replica opens on the run with the error, and a healthy one on its current run", async ({
  page,
}) => {
  await page.goto(logs("worker"))
  await expect(run(page)).toHaveText("Before the last restart")
  await expect(lines(page)).toContainText("connection refused")
  await chooseRun(page, "Current run")
  await page.reload()
  await expect(run(page)).toHaveText("Current run")

  await page.goto(logs("web"))
  await expect(run(page)).toHaveText("Current run")
  await expect(lines(page)).toContainText("GET /products")
})

test("a link to the run before a restart leaves the saved logs", async ({ page }) => {
  await page.goto(logs("worker"))
  await chooseRun(page, "Last 24 hours")
  await expect(lines(page)).toContainText("receipt sent")
  const crashing = (await openReplicas(page)).getByRole("listitem").first()
  await crashing.getByRole("link", { name: "Logs from before the restart" }).click()
  await expect(run(page)).toHaveText("Before the last restart")
  await chooseRun(page, "Last hour")
  await expect(page.getByText("All replicas")).toBeVisible()
})

test("a replica that never restarted leads back to its current run", async ({ page }) => {
  await page.goto(logs("web"))
  await chooseRun(page, "Before the last restart")
  await page.getByRole("button", { name: "Show current run" }).click()
  await expect(run(page)).toHaveText("Current run")
  await expect(lines(page)).toContainText("GET /products")
})

test("the search and the level leave their lines, and the menu holds the rest", async ({
  page,
}) => {
  await page.goto(logs("web"))
  const levels = page.getByRole("group", { name: "Level" })
  const search = page.getByRole("searchbox", { name: "Search logs" })
  await expect(lines(page)).toContainText("products")
  await search.fill("-products")
  await expect(search).toHaveJSProperty("placeholder", "")
  await expect(levels.getByRole("button", { name: /^All/ })).toHaveText("All0")
  await search.press("Escape")
  await expect(lines(page)).toContainText("products")
  await search.fill("products")
  await expect(levels.getByRole("button", { name: /^Info/ })).toHaveText(/^Info[1-9]/)
  await levels.getByRole("button", { name: /^Error/ }).click()
  await expect(page.getByText("No lines match")).toBeVisible()
  await page.getByRole("button", { name: "Show all lines" }).click()
  await expect(page.getByRole("searchbox", { name: "Search logs" })).toHaveValue("")

  const options = page.getByRole("button", { name: "Log options" })
  await expect(lines(page)).toContainText(/\d\d:\d\d:\d\d/)
  await options.click()
  await page.getByRole("menuitemcheckbox", { name: "Show time" }).click()
  await expect(lines(page)).not.toContainText(/\d\d:\d\d:\d\d/)

  await options.click()
  const download = page.waitForEvent("download")
  await page.getByRole("menuitem", { name: "Download logs" }).click()
  expect((await download).suggestedFilename()).toMatch(/^web-.*\.log$/)
  await page.routeWebSocket(/\/exec/, (socket) => {
    socket.send(JSON.stringify({ type: "ready", container: "web" }))
  })
  await openTerminalFromLogs(page)
  await expect(page.getByRole("region", { name: "Terminal" })).toBeVisible()
  // The keyboard is in the terminal, not back on the menu's button.
  await expect
    .poll(() => page.evaluate(() => !!document.activeElement?.closest(".xterm")))
    .toBe(true)
})
