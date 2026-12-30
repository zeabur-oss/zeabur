import { expect, test } from "../fixtures"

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

test("the databases do not wait for the services", async ({ page }) => {
  await page.goto("/projects")
  const reads: string[] = []
  page.on("request", (request) => {
    const read = /\/api\/v1\/projects\/shop(\/databases)?$/.exec(request.url())
    if (read) reads.push(read[1] ? "databases" : "services")
  })
  await page.getByRole("main").getByRole("link", { name: "shop" }).first().click()
  await expect(page.getByRole("region", { name: "Services" })).toBeVisible()
  expect(reads.slice(0, 2)).toEqual(["databases", "services"])
})
