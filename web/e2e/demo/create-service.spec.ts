import type { Page } from "@playwright/test"

import { expect, test } from "../fixtures"

const create = "/projects/shop/create"
const search = (page: Page) => page.getByRole("main").getByRole("searchbox")

test("each way to deploy is found by its word, and the sidebar row is current", async ({
  page,
}) => {
  await page.goto("/projects/shop")
  const row = page
    .getByRole("navigation", { name: "Project" })
    .getByRole("link", { name: "Create service" })
  await row.click()
  await expect(page.getByRole("heading", { level: 1, name: "Create service" })).toBeVisible()
  await expect(row).toHaveAttribute("aria-current", "page")
  for (const [word, name] of [
    ["git", /^Deploy from Git/],
    ["folder", /^Upload a folder/],
    ["docker image", /^Docker image/],
    ["compose", /^Docker Compose/],
    ["postgres", /^PostgreSQL Relational/],
    ["mysql", /^MySQL/],
    ["mariadb", /^MariaDB/],
    ["mongo", /^MongoDB/],
    ["redis", /^Dragonfly Redis/],
    ["s3", /^Object storage/],
  ] as const) {
    await search(page).fill(word)
    await expect(page.getByRole("button", { name }).first()).toBeVisible()
  }
  for (const word of ["miniflux", "template"]) {
    await search(page).fill(word)
    await expect(page.getByRole("main").getByRole("link", { name: /^Miniflux/ })).toHaveAttribute(
      "href",
      "/projects/shop/create/template/miniflux",
    )
  }
  await search(page).fill("no such thing")
  await expect(page.getByRole("status").filter({ hasText: "Nothing matches" })).toBeVisible()
  await page.getByRole("link", { name: "Open editor" }).click()
  await expect(page).toHaveURL(/\/create\/yaml$/)
  await expect(page.locator(".cm-content")).toContainText("kind: Deployment")
})

test("the keyboard opens a pasted image and a database at 390 px", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto(create)
  await expect(search(page)).toBeFocused()
  await page.keyboard.insertText("ghcr.io/example/jobs:1")
  await page.keyboard.press("Enter")
  const drawer = page.getByRole("dialog")
  await expect(drawer.getByRole("textbox", { name: "Image", exact: true })).toHaveValue(
    "ghcr.io/example/jobs:1",
  )
  await expect(drawer.getByRole("textbox", { name: "Name" })).toHaveValue("jobs")
  await page.keyboard.press("Escape")
  await expect(drawer).toBeHidden()

  await search(page).fill("mariadb")
  await search(page).press("Tab")
  await page.keyboard.press("Enter")
  await expect(page.getByRole("dialog", { name: "New database" })).toBeVisible()
})

test("a pasted repository opens the Git form with its address", async ({ page }) => {
  // The demo cluster has no Keel; here it has one.
  await page.route("**/api/v1/cluster/capabilities", async (route) => {
    const response = await route.fetch()
    const body = (await response.json()) as { items: { name: string; existing: boolean }[] }
    const items = body.items.map((c) => (c.name === "image-updates" ? { ...c, existing: true } : c))
    await route.fulfill({ response, json: { ...body, items } })
  })
  await page.goto(create)
  await search(page).fill("github.com/example/storefront")
  await page.getByRole("button", { name: /^Deploy from Git/ }).click()
  const drawer = page.getByRole("dialog", { name: "Deploy from Git" })
  await expect(drawer.getByRole("textbox", { name: "Repository" })).toHaveValue(
    "https://github.com/example/storefront",
  )
  await expect(drawer.getByRole("textbox", { name: "Name" })).toHaveValue("storefront")
})

test("what the cluster lacks is named before its install opens", async ({ page }) => {
  await page.goto(create)
  const git = page.getByRole("button", { name: /^Deploy from Git/ })
  await expect(git).toContainText("Needs Keel, which isn't installed yet")
  await git.click()
  await expect(page.getByRole("dialog", { name: /Keel/ })).toBeVisible()
})

test("someone who may only view the project sees why it is closed", async ({ page }) => {
  await page.route("**/api/v1/projects/shop/namespace", async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), readOnly: true } })
  })
  await page.route("**/api/v1/projects/shop/creatable", async (route) => {
    const response = await route.fetch()
    const body = await response.json()
    for (const kind of body.items) kind.access = { allowed: false, denied: true }
    await route.fulfill({ response, json: body })
  })
  await page.goto("/projects/shop")
  await expect(
    page.getByRole("main").getByRole("button", { name: "Create service" }),
  ).toBeDisabled()
  await page.goto(create)
  await expect(page.getByRole("main")).toContainText(
    "You can view shop but not add services to it.",
  )
  await expect(search(page)).toHaveCount(0)
})

test("a new database opens its own page", async ({ page }) => {
  await page.goto(create)
  await page.getByRole("button", { name: /^PostgreSQL Relational/ }).click()
  const drawer = page.getByRole("dialog")
  await drawer.getByRole("textbox", { name: "Name" }).fill("ledger")
  await drawer.getByRole("button", { name: "Review changes" }).click()
  await drawer.getByRole("button", { name: "Deploy", exact: true }).click()
  await expect(page).toHaveURL(/\/databases\/postgresql\/ledger/)
  await expect(page.getByRole("heading", { level: 1, name: "ledger" })).toBeVisible()
})
