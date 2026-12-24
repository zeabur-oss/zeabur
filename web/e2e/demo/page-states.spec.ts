import type { Page, Route } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"

/** Serves shop's Postgres as `change` makes it. */
async function postgres(page: Page, change: (db: Schemas.Database) => Schemas.Database) {
  await page.route("**/api/v1/projects/shop/databases", async (route: Route) => {
    const response = await route.fetch()
    const list = (await response.json()) as Schemas.ProjectDatabases
    const items = list.items.map((db) => (db.name === "orders" ? change(db) : db))
    await route.fulfill({ response, json: { ...list, items } })
  })
  await page.goto("/projects/shop/databases/postgresql/orders")
}

test("a project that does not exist says so and leads to the projects", async ({ page }) => {
  await page.goto("/projects/nowhere")
  const main = page.getByRole("main")
  await expect(main).toContainText("There's no project named nowhere")
  await main.getByRole("link", { name: "Back to projects" }).click()
  await expect(page).toHaveURL(/\/projects$/)
})

test("a service that does not exist leads to its project", async ({ page }) => {
  await page.goto("/projects/shop/services/Deployment/nothing")
  const main = page.getByRole("main")
  await expect(main).toContainText("This service doesn't exist")
  await main.getByRole("link", { name: "Back to the project" }).click()
  await expect(page).toHaveURL(/\/projects\/shop$/)
})

test("Home says that it could not check once a later read of the problems fails", async ({
  page,
}) => {
  await page.clock.install()
  const problems = "**/api/v1/cluster/problems"
  const none: Schemas.ProblemList = { items: [], errors: [], unchecked: [] }
  await page.route(problems, async (route) => await route.fulfill({ json: none }))
  await page.goto("/")
  const state = page.getByRole("region", { name: "Status" })
  await expect(state).toContainText("rolling out")
  await expect(state).not.toContainText("couldn't check everything")

  await page.route(problems, (route) => route.abort())
  // The failed read is retried a few times before it counts.
  await expect(async () => {
    await page.clock.runFor(10_000)
    await expect(state).toContainText("couldn't check everything", { timeout: 500 })
  }).toPass()
})

test("Home lists a domain with a wrong or missing record only when the browser does not reach it", async ({
  page,
}) => {
  const attention = page.getByRole("region", { name: "Needs attention" })
  const elsewhere = attention.getByText(/^billing\.example\.com points to/)
  const missing = attention.getByText("hello.example.com has no DNS record")
  const domain = /^https:\/\/(billing|hello)\.example\.com\/$/
  const open = async () => {
    const checked = Promise.all(
      ["billing", "hello"].map((name) => page.waitForRequest(`https://${name}.example.com/`)),
    )
    await page.goto("/")
    await checked
    await attention.getByRole("button", { name: /more$/ }).click()
  }
  await page.route(domain, (route) => route.fulfill({ body: "ok" }))
  await open()
  await expect(elsewhere).toHaveCount(0)
  await expect(missing).toHaveCount(0)

  await page.route(domain, (route) => route.abort())
  await open()
  await expect(elsewhere).toBeVisible()
  await expect(missing).toBeVisible()
})

test("a domain is tried again while the page stays open", async ({ page }) => {
  await page.clock.install()
  const url = "https://billing.example.com/"
  const listed = page.getByText(/^billing\.example\.com points to/)
  await page.route(url, (route) => route.abort())
  await page.goto("/projects/billing")
  await expect(listed).toBeVisible()

  await page.route(url, (route) => route.fulfill({ body: "ok" }))
  await page.clock.runFor("01:30")
  await expect(listed).toHaveCount(0)
})

test("a database that starts says so once", async ({ page }) => {
  await postgres(page, (db) => ({
    ...db,
    ready: 0,
    status: { health: "progress", word: "rollingOut" },
  }))
  const main = page.getByRole("main")
  await expect(main.getByText(/^Starting/)).toHaveCount(1)
})

test("a database whose backups have no storage does not deny the ones listed", async ({ page }) => {
  await postgres(page, (db) => ({ ...db, backups: { ...db.backups, store: undefined } }))
  await page.getByRole("tab", { name: "Backups" }).click()
  const main = page.getByRole("main")
  await expect(main).toContainText("No backup to restore")
  await expect(main).not.toContainText("No backup yet")
})

test("a domain nobody checked has no mark of health", async ({ page }) => {
  await page.goto("/projects/shop?view=list")
  await page.getByRole("button", { name: "More actions for this project" }).click()
  await page.getByRole("menuitem", { name: "Domains" }).click()
  const row = page.getByRole("dialog").getByRole("listitem").first()
  await expect(row).toContainText("example.com")
  await expect(row.locator(".text-ok, .bg-ok")).toHaveCount(0)
})

test("isolating a project says what it does to other projects", async ({ page }) => {
  await page.goto("/projects/shop/settings")
  await page.getByRole("button", { name: "Edit: Connections from other projects" }).click()
  await page.getByRole("button", { name: "Isolate", exact: true }).click()
  const review = page.getByRole("dialog").last()
  await expect(review).toContainText("Other projects can then no longer reach")
  await expect(review.getByRole("button", { name: "Isolate", exact: true })).toBeVisible()
})

/** Makes the browser refuse to copy, as on a page without HTTPS. */
const refuseCopies = (page: Page) =>
  page.addInitScript(() => {
    navigator.clipboard.writeText = () => Promise.reject(new DOMException("", "NotAllowedError"))
  })

test("a copy the browser refuses shows its text selected", async ({ page }) => {
  await refuseCopies(page)
  await page.goto("/projects/shop/services/Deployment/web")
  await page.getByRole("button", { name: "More" }).last().click()
  await page.getByRole("menuitem", { name: "Copy name for kubectl" }).click()
  const field = page.getByRole("textbox", { name: "Text to copy" })
  await expect(field).toHaveValue("deployment/web")
  await expect(field).toBeFocused()
  const selected = await field.evaluate((node: HTMLTextAreaElement) =>
    node.value.slice(node.selectionStart, node.selectionEnd),
  )
  expect(selected).toBe("deployment/web")
})

test("an invitation whose copy the browser refuses is copied by hand", async ({ page }) => {
  await refuseCopies(page)
  await page.goto("/members")
  await page.getByRole("button", { name: "Invite", exact: true }).click()
  await page.getByRole("textbox", { name: "User name" }).fill("erin")
  await page.getByRole("button", { name: "Review changes" }).click()
  await page.getByRole("button", { name: "Invite erin" }).click()
  const invitation = page.getByRole("dialog", { name: "Invite a member" })
  await invitation.getByRole("button", { name: "Copy link" }).click()
  const field = page.getByRole("textbox", { name: "Text to copy" })
  await expect(field).toBeFocused()
  await field.press("ControlOrMeta+c")
  const refused = page.getByRole("dialog", { name: "Your browser didn't allow copying" })
  await refused.getByText("Close", { exact: true }).click()
  await expect(refused).toBeHidden()
  await invitation.getByRole("button", { name: "Done" }).click()
  await expect(invitation).toBeHidden()
  await expect(page.getByText("You haven't copied the link yet")).toBeHidden()
})
