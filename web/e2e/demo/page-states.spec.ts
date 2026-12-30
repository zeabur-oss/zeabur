import type { Page, Route } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { noAnswer, unreadDatabases } from "../api"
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
  await expect(pages).toHaveCount(0)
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
  await expect(state).not.toContainText("Some checks failed to load (cluster problems)")
  const first = reads
  await page.clock.runFor("02:00")
  expect(reads).toBe(first)

  await page.route(problems, (route) => route.abort())
  await comeBack(page)
  // The failed read is retried a few times before it counts.
  await expect(async () => {
    await page.clock.runFor(10_000)
    await expect(state).toContainText("Some checks failed to load (cluster problems)", {
      timeout: 500,
    })
  }).toPass()
})

/** Opens a project whose backups fail and waits until all of its page is there. The line about the
 * backups comes last, and "Needs attention" is drawn anew with it: when the clock moved before, that
 * reads the project's problems again, and a check of a domain that is on its way times out. Parts
 * that load while the browser is idle come after that line, and read the project again too when the
 * clock moved before them. */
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
  change: () => Partial<Schemas.ProjectWithDatabases>,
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

const unavailable = { code: 503, reason: "ServiceUnavailable", message: "No answer" }
const refused = { code: 403, reason: "Forbidden", message: "Refused" }
for (const { title, inProgress, errors, finalErrors } of [
  {
    title: "a project's page reads again while something moves and stops when it is done",
    inProgress: true,
    errors: [],
    finalErrors: [],
  },
  {
    title: "a project's page reads on until the cluster answers in full",
    inProgress: false,
    errors: [unavailable],
    finalErrors: [],
  },
  {
    title: "a project's page reads on until the cluster refuses access",
    inProgress: false,
    errors: [unavailable],
    finalErrors: [refused],
  },
]) {
  test(title, async ({ page }) => {
    await page.clock.install()
    let project = { inProgress, errors }
    const reads = await countReads(page, "internal-tools", () => project)
    await openWhole(page, "internal-tools")
    const first = reads.project
    await expect(async () => {
      await page.clock.runFor(5_000)
      expect(reads.project).toBeGreaterThan(first + 1)
    }).toPass()

    const complete = page.waitForResponse(async (response) => {
      if (!response.url().endsWith("/api/v1/projects/internal-tools")) return false
      const body = (await response.json()) as Schemas.ProjectDocument
      return !body.inProgress && body.errors[0]?.code === finalErrors[0]?.code
    })
    project = { inProgress: false, errors: finalErrors }
    const before = reads.problems
    await expect(async () => {
      await page.clock.runFor(5_000)
      expect(reads.problems).toBeGreaterThan(before)
    }).toPass()
    const response = await complete
    expect(response.ok()).toBe(true)
    expect((await response.json()).errors).toEqual(finalErrors)
    const done = { ...reads }
    await page.clock.runFor("02:00")
    expect(reads).toEqual(done)
  })
}

test("a database that could not be read shows once the cluster answers", async ({ page }) => {
  await page.clock.install()
  await unreadDatabases(page, "shop", noAnswer)
  await page.goto("/projects/shop?view=list")
  const main = page.getByRole("main")
  await expect(main).toContainText("PostgreSQL databases may be missing here")
  await page.unrouteAll()
  await page.clock.runFor(30_000)
  await expect(main.getByRole("link", { name: "orders" }).first()).toBeVisible()
  await expect(main).not.toContainText("may be missing here")
})

test("a database restorable to any time does not keep an idle page reading", async ({ page }) => {
  await page.clock.install()
  const listed = (await (
    await page.request.get("/api/v1/projects/shop")
  ).json()) as Schemas.ProjectWithDatabases
  const reads = await countReads(page, "internal-tools", () => ({
    databases: {
      ...listed.databases,
      items: listed.databases.items
        .slice(0, 1)
        .map((d) => ({ ...d, status: { ...d.status, health: "ok" as const }, pods: [] })),
    },
  }))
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
  await page.goto("/projects/internal-tools/data?tab=backups")
  await expect(page.getByRole("main")).toContainText("orders")
  // A read still open when the person comes back is not made again.
  await page.waitForLoadState("networkidle")
  expect(asked).toBe(1)
  await comeBack(page)
  await expect.poll(() => reads.project).toBe(2)
  await page.clock.runFor("02:00")
  expect(asked).toBe(2)
  expect(reads.project).toBe(2)
})

test("a backup that ran on a page the person left does not keep the project reading", async ({
  page,
}) => {
  await page.clock.install()
  const reads = await countReads(page, "internal-tools", () => ({}))
  const shop = (await (
    await page.request.get("/api/v1/projects/shop/databases")
  ).json()) as Schemas.ProjectDatabases
  await page.route("**/api/v1/projects/internal-tools/databases", (route) =>
    route.fulfill({
      json: {
        ...shop,
        items: shop.items.slice(0, 1).map((database) => ({
          ...database,
          backups: {
            ...database.backups,
            runs: database.backups.runs
              .slice(0, 1)
              .map((run) => ({ ...run, outcome: "running" as const })),
          },
        })),
      },
    }),
  )
  await page.goto("/projects/internal-tools/data?tab=backups")
  await expect(page.getByRole("main")).toContainText("orders")
  await page.waitForLoadState("networkidle")
  await page
    .getByRole("navigation", { name: "Project sections" })
    .getByRole("link", { name: "Overview" })
    .click()
  await expect(page).toHaveURL(/\/internal-tools$/)
  await expect(page.getByRole("region", { name: "Needs attention" })).toBeVisible()
  await page.waitForLoadState("networkidle")
  const before = reads.project
  await page.clock.runFor("02:00")
  expect(reads.project).toBe(before)
})

test("a project's page where nothing moves reads again when the person comes back", async ({
  page,
}) => {
  await page.clock.install()
  const reads = await countReads(page, "internal-tools", () => ({}))
  await openWhole(page, "internal-tools")
  await expect.poll(() => reads.problems).toBe(1)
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
  await page.locator("main").getByRole("button", { name: "More", exact: true }).click()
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
