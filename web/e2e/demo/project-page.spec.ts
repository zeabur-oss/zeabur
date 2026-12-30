import { change, noAnswer, unreadDatabases } from "../api"
import { expect, test } from "../fixtures"

const silent = "PostgreSQL databases may be missing here. CloudNativePG isn't answering."

test("a failure, the failing backups and the suggestions share Needs attention", async ({
  page,
}) => {
  await page.goto("/projects/shop?view=list")
  const attention = page.getByRole("region", { name: "Needs attention" })
  const worker = attention.getByRole("listitem").filter({ hasText: "worker" })
  await expect(worker.filter({ hasText: "keeps crashing" })).toBeVisible()
  await expect(attention.getByRole("link", { name: "View backups" })).toHaveAttribute(
    "href",
    "/projects/shop/data?tab=backups",
  )
  await expect(attention.getByRole("listitem").last()).toContainText("View suggestions")
})

test("a service with several domains says how many more it has", async ({ page }) => {
  await page.goto("/projects/shop?view=list")
  const web = page
    .getByRole("table", { name: "Services" })
    .getByRole("row")
    .filter({ has: page.getByRole("link", { name: "web", exact: true }) })
  await expect(web).toContainText("shop.example.com")
  await expect(web).toContainText(/\d more domains/)
})

test("Restart all services names what the server says may be down", async ({ page }) => {
  await page.goto("/projects/shop?view=list")
  await page.getByRole("button", { name: "More actions for this project" }).click()
  await page.getByRole("menuitem", { name: "Restart all services" }).click()
  const dialog = page.getByRole("dialog", { name: "Restart all services" })
  await expect(dialog).toContainText(/redis.*will be offline/)
  await expect(dialog).toContainText(/web.*stay online/)
  await expect(dialog.getByRole("button", { name: "Restart" })).toBeEnabled()
})

test("the menu opens what the page does not list", async ({ page }) => {
  await page.goto("/projects/shop?view=list")
  await page.getByRole("button", { name: "More actions for this project" }).click()
  await page.getByRole("menuitem", { name: "Domains" }).click()
  await expect(page.getByRole("dialog", { name: "Domains" })).toContainText(
    "status.shop.example.com",
  )
  await page.keyboard.press("Escape")
  await page.getByRole("button", { name: "More actions for this project" }).click()
  await page.getByRole("menuitem", { name: "Activity" }).click()
  await expect(
    page.getByRole("dialog", { name: "Activity" }).getByRole("listitem"),
  ).not.toHaveCount(0)
})

test("the services and the databases show together, from one read", async ({ page }) => {
  await page.goto("/projects")
  const reads: string[] = []
  page.on("request", (request) => {
    const read = /\/api\/v1\/projects\/shop(\/databases)?$/.exec(request.url())
    if (read) reads.push(read[1] ? "databases" : "project")
  })
  await page.getByRole("main").getByRole("link", { name: "shop" }).first().click()
  const services = page.getByRole("region", { name: "Services" })
  await expect(services).toContainText("web")
  await expect(services).toContainText("orders", { timeout: 1 })
  // The backups of the databases, for Needs attention.
  await expect.poll(() => reads).toEqual(["project", "databases"])
})

test("the databases of an operator that does not answer are named, and the rest shows", async ({
  page,
}) => {
  await unreadDatabases(page, "shop", noAnswer)
  await page.goto("/projects/shop?view=list")
  const services = page.getByRole("region", { name: "Services" })
  await expect(services).toContainText("web")
  await expect(services).toContainText(silent)
  await expect(services).not.toContainText("the read took too long")
  await services.getByRole("button", { name: "Details" }).click()
  await expect(services).toContainText("the read took too long")
})

test("Needs attention does not repeat that an operator does not answer", async ({ page }) => {
  await change(page, "getProject", ["shop"], (body) => ({
    ...body,
    databases: {
      items: body.databases.items.map((d) => ({ ...d, unmanaged: false })),
      errors: [noAnswer],
      operators: body.databases.operators.map((operator) =>
        operator.engine === "postgresql" ? { ...operator, error: noAnswer } : operator,
      ),
    },
  }))
  await page.route("**/api/v1/projects/shop/databases", (route) =>
    route.fulfill({ status: 500, json: {} }),
  )
  await page.clock.install()
  const failed = page.waitForResponse((r) => r.url().endsWith("/projects/shop/databases"))
  await page.goto("/projects/shop?view=list")
  const main = page.getByRole("main")
  await expect(main.getByText(silent)).toHaveCount(1)
  await failed
  await page.clock.runFor(30_000)
  await expect(main.getByText("Some checks failed to load")).toHaveCount(0)
})

test("a person who may read only the databases sees them and what is refused", async ({ page }) => {
  await change(page, "getProject", ["shop"], (body) => ({
    ...body,
    services: [],
    connections: [],
    claims: [],
    errors: ["deployments", "statefulsets", "pods"].map((kind) => ({
      code: 403,
      reason: "Forbidden",
      message: `${kind} is forbidden`,
      details: { kind, group: kind === "pods" ? "" : "apps" },
    })),
  }))
  await page.goto("/projects/shop?view=list")
  const main = page.getByRole("main")
  await expect(main.getByRole("link", { name: "orders" }).first()).toBeVisible()
  await expect(main).toContainText("needs more permissions")
})
