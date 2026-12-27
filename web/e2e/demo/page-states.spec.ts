import type { Page, Route } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { comeBack, expect, test } from "../fixtures"

/** Serves shop's Postgres as `change` makes it. */
async function postgres(page: Page, change: (db: Schemas.Database) => Schemas.Database) {
  const url = "/api/v1/projects/shop/databases"
  const response = await page.request.get(url)
  const list = (await response.json()) as Schemas.ProjectDatabases
  const items = list.items.map((db) => (db.name === "orders" ? change(db) : db))
  await page.route(`**${url}`, (route: Route) =>
    route.fulfill({ response, json: { ...list, items } }),
  )
  await page.goto("/projects/shop/databases/postgresql/orders")
}

test("a project that does not exist says so and leads to the projects", async ({ page }) => {
  await page.goto("/projects/shop")
  const sidebar = page.getByRole("navigation", { name: "Project sections" })
  const pages = sidebar.getByRole("link", {
    name: /^(Create service|Settings|Overview|Data|Changes)$/,
  })
  await expect(sidebar.getByRole("link", { name: "Create service" })).toBeVisible()
  await page.goto("/projects/nowhere")
  const main = page.getByRole("main")
  await expect(main).toContainText("There's no project named nowhere")
  await expect(sidebar.getByRole("link", { name: "Projects", exact: true })).toBeVisible()
  await expect(sidebar.getByRole("button", { name: "Switch project" })).toBeVisible()
  await expect(pages).toBeHidden()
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

test("Home reads the problems again when the person comes back to it, not on a timer", async ({
  page,
}) => {
  await page.clock.install()
  const problems = "**/api/v1/cluster/problems"
  const none: Schemas.ProblemList = { items: [], errors: [], unchecked: [] }
  let reads = 0
  await page.route(problems, async (route) => {
    reads += 1
    await route.fulfill({ json: none })
  })
  // Nothing else to act on either.
  for (const path of ["cluster/backups", "members"])
    await page.route(`**/api/v1/${path}`, (route) =>
      route.fulfill({ status: 403, json: { title: "Forbidden", status: 403 } }),
    )
  await page.goto("/")
  const state = page.getByRole("region", { name: "Status" })
  await expect(state).toContainText("rolling out")
  await expect(state).not.toContainText("Couldn't check everything")
  const first = reads
  await page.clock.runFor("02:00")
  expect(reads).toBe(first)

  await page.route(problems, (route) => route.abort())
  await comeBack(page)
  // The failed read is retried a few times before it counts.
  await expect(async () => {
    await page.clock.runFor(10_000)
    await expect(state).toContainText("Couldn't check everything", { timeout: 500 })
  }).toPass()
})

/** Opens a project whose backups fail and waits until all of its page is there. The line about the
 * backups comes last, and "Needs attention" is drawn anew with it: when the clock moved before, that
 * reads the project's problems again, and a check of a domain that is on its way times out. */
async function openWhole(page: Page, project: string) {
  await page.goto(`/projects/${project}`)
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible()
  await expect(
    page
      .getByRole("region", { name: "Needs attention" })
      .getByRole("link", { name: "View backups" }),
  ).toBeVisible()
  await page.waitForLoadState("networkidle")
}

/** Counts the reads of a project and of its problems, and serves the project with `change`. */
async function countReads(
  page: Page,
  project: string,
  change: () => Partial<Schemas.ProjectDocument>,
) {
  const reads = { project: 0, problems: 0 }
  const url = `/api/v1/projects/${project}`
  const document = (await (await page.request.get(url)).json()) as Schemas.ProjectDocument
  const problems = (await (await page.request.get(`${url}/problems`)).json()) as Schemas.ProblemList
  await page.route(`**${url}/problems`, async (route) => {
    reads.problems += 1
    await route.fulfill({ json: problems })
  })
  await page.route(`**${url}`, async (route) => {
    reads.project += 1
    await route.fulfill({ json: { ...document, inProgress: false, ...change() } })
  })
  return reads
}

test("a project's page reads again while something moves and stops when it is done", async ({
  page,
}) => {
  await page.clock.install()
  let moving = true
  const reads = await countReads(page, "internal-tools", () => ({ inProgress: moving }))
  await openWhole(page, "internal-tools")
  const first = { ...reads }
  await expect(async () => {
    await page.clock.runFor(5_000)
    expect(reads.project).toBeGreaterThan(first.project + 1)
  }).toPass()

  // The read that finds it done also reads its problems again.
  moving = false
  await expect(async () => {
    await page.clock.runFor(5_000)
    expect(reads.problems).toBeGreaterThan(first.problems)
  }).toPass()
  const done = { ...reads }
  await page.clock.runFor("02:00")
  expect(reads).toEqual(done)
})

test("a project's page reads on until the cluster answers in full", async ({ page }) => {
  await page.clock.install()
  let errors: Schemas.Status[] = [{ code: 503, reason: "ServiceUnavailable", message: "No answer" }]
  const reads = await countReads(page, "internal-tools", () => ({ errors }))
  await openWhole(page, "internal-tools")
  const first = { ...reads }
  await expect(async () => {
    await page.clock.runFor(5_000)
    expect(reads.project).toBeGreaterThan(first.project + 1)
  }).toPass()

  // A refusal stays: another read says the same.
  errors = [{ code: 403, reason: "Forbidden", message: "Refused" }]
  const before = reads.problems
  await expect(async () => {
    await page.clock.runFor(5_000)
    expect(reads.problems).toBeGreaterThan(before)
  }).toPass()
  const done = { ...reads }
  await page.clock.runFor("02:00")
  expect(reads).toEqual(done)
})

test("a database that could not be read shows once the cluster answers", async ({ page }) => {
  await page.clock.install()
  const url = "**/api/v1/projects/internal-tools/databases"
  let reads = 0
  await page.route(url, async (route) => {
    reads += 1
    await route.abort()
  })
  await countReads(page, "internal-tools", () => ({}))
  await page.goto("/projects/internal-tools")
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible()
  // The first read and its retries.
  await expect(async () => {
    await page.clock.runFor(5_000)
    expect(reads).toBeGreaterThan(3)
  }).toPass()

  await page.unroute(url)
  const answered = page.waitForResponse(url)
  await page.clock.runFor(30_000)
  expect((await answered).ok()).toBe(true)
})

test("a database restorable to any time does not keep an idle page reading", async ({ page }) => {
  await page.clock.install()
  const reads = await countReads(page, "internal-tools", () => ({}))
  const path = "/api/v1/projects/internal-tools/databases"
  const list = (await (await page.request.get(path)).json()) as Schemas.ProjectDatabases
  const shop = (await (
    await page.request.get("/api/v1/projects/shop/databases")
  ).json()) as Schemas.ProjectDatabases
  let asked = 0
  await page.route(`**${path}`, async (route) => {
    asked += 1
    // As the server says it: up to the time of the read, so no two answers are the same.
    const items = shop.items.slice(0, 1).map((database) => ({
      ...database,
      status: { ...database.status, health: "ok" as const },
      pods: [],
      backups: {
        ...database.backups,
        runs: [],
        standing: { ...database.backups.standing, restorableTo: new Date(asked).toISOString() },
      },
    }))
    await route.fulfill({ json: { ...list, items } })
  })
  await openWhole(page, "internal-tools")
  await expect.poll(() => asked).toBeGreaterThan(0)
  await comeBack(page)
  await expect.poll(() => reads.project).toBe(2)
  await page.clock.runFor("02:00")
  expect(asked).toBe(2)
  expect(reads.project).toBe(2)
})

test("a project's page where nothing moves reads again when the person comes back", async ({
  page,
}) => {
  await page.clock.install()
  const reads = await countReads(page, "internal-tools", () => ({}))
  await openWhole(page, "internal-tools")
  await expect.poll(() => reads.problems).toBe(1)
  // A part that mounts later would read again by itself.
  await page.waitForLoadState("networkidle")
  await page.clock.runFor("02:00")
  expect(reads).toEqual({ project: 1, problems: 1 })

  await comeBack(page)
  await expect.poll(() => reads).toEqual({ project: 2, problems: 2 })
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

test("a domain is tried again when the person comes back", async ({ page }) => {
  await page.clock.install()
  const url = "https://billing.example.com/"
  const listed = page.getByText(/^billing\.example\.com points to/)
  await page.route(url, (route) => route.abort())
  await openWhole(page, "billing")
  await expect(listed).toBeVisible()

  await page.route(url, (route) => route.fulfill({ body: "ok" }))
  await page.clock.runFor("01:30")
  await comeBack(page)
  await expect(listed).toHaveCount(0)
})

test("a database that starts says so once", async ({ page }) => {
  await postgres(page, (db) => ({
    ...db,
    ready: 0,
    status: { health: "progress", word: "rollingOut" },
  }))
  const main = page.getByRole("main")
  await expect(main.getByText(/^Rolling out/)).toHaveCount(1)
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
  await expect(page.getByRole("menu")).toHaveCount(0)
  await expect(field).toBeFocused()
  const selected = await field.evaluate((node: HTMLTextAreaElement) =>
    node.value.slice(node.selectionStart, node.selectionEnd),
  )
  expect(selected).toBe("deployment/web")
})

test("an invitation whose copy the browser refuses is copied by hand", async ({ page }) => {
  await refuseCopies(page)
  await page.goto("/members")
  await page.getByRole("button", { name: "Invite member" }).click()
  await page.getByRole("textbox", { name: "Username" }).fill("erin")
  await page.getByRole("button", { name: "Review changes" }).click()
  await page.getByRole("button", { name: "Invite erin" }).click()
  const invitation = page.getByRole("dialog", { name: "Link for erin" })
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

test("a page that loads behind an open dialog stays hidden from screen readers", async ({
  page,
}) => {
  let answer = () => {}
  const answered = new Promise<void>((resolve) => {
    answer = resolve
  })
  await page.route("**/api/v1/cluster/nodes*", async (route) => {
    await answered
    await route.fallback()
  })
  await page.goto("/cluster")
  await expect(page.getByRole("main").getByRole("status").first()).toBeVisible()
  await page.keyboard.press("ControlOrMeta+k")
  await expect(page.getByRole("dialog")).toBeVisible()
  answer()
  await expect(page.locator("main h1")).toBeVisible()
  await expect(page.getByRole("heading", { level: 1 })).toBeHidden()
  await page.keyboard.press("Escape")
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible()
})
