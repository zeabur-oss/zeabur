import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"

test("a project's share of the cluster is there for a keyboard and a screen reader", async ({
  page,
}) => {
  await page.goto("/projects")
  const shop = page.getByRole("listitem").filter({
    has: page.getByRole("link", { name: "shop", exact: true }),
  })
  const memory = shop.getByRole("link", { name: /^Memory: .+ of .+, \d+% of the cluster$/ })
  await memory.focus()
  await expect(page.getByText(/^\d+% of the cluster$/)).toBeVisible()
  await expect(shop.getByRole("link", { name: /^shop\.example\.com/ })).toHaveAttribute(
    "href",
    "https://shop.example.com",
  )
})

test("projects are found by domain and ordered by what they use", async ({ page }) => {
  await page.goto("/projects")
  const projects = page.getByRole("list", { name: "Projects" }).getByRole("listitem")
  await page.getByRole("searchbox", { name: "Search projects or domains" }).fill("blog.example")
  await expect(projects).toHaveText([/^Bblog|^blog/])
  await page.getByRole("searchbox", { name: "Search projects or domains" }).fill("")

  await page.getByRole("combobox", { name: "Sort by" }).click()
  await page.getByRole("option", { name: "Most memory" }).click()
  await expect(page).toHaveURL(/[?&]sort=memory/)
  const usage = (await (
    await page.request.get("/api/v1/cluster/project-usage")
  ).json()) as Schemas.ProjectsUsage
  if ("error" in usage.namespaces) throw new Error("the demo server has metrics")
  const order = usage.namespaces.items
    .toSorted((a, b) => b.memoryBytes - a.memoryBytes)
    .map((item) => item.namespace)
  const shown = await projects.getByRole("link", { name: /^[a-z-]+$/ }).allTextContents()
  const measured = shown.filter((name) => order.includes(name))
  expect(measured).toEqual(order.filter((name) => shown.includes(name)))
})

test("without metrics-server the page says how to see usage, and shows no empty bars", async ({
  page,
}) => {
  const usage: Schemas.ProjectsUsage = {
    id: "cluster/project-usage",
    namespaces: { error: { code: 404, message: "not found" } as Schemas.Status },
  }
  await page.route("**/api/v1/cluster/project-usage", (route) => route.fulfill({ json: usage }))
  await page.goto("/projects?sort=memory")
  const main = page.getByRole("main")
  await expect(main).toContainText("Install metrics-server to see usage.")
  await expect(main.getByText("Memory", { exact: true })).toHaveCount(0)
  await expect(page.getByRole("combobox", { name: "Sort by" })).toContainText(
    "Needs attention first",
  )
  await main.getByRole("button", { name: "Install" }).click()
  await expect(page.getByRole("dialog")).toContainText("metrics-server")
})

test("a project without a sample has empty bars beside their labels", async ({ page }) => {
  await page.route("**/api/v1/cluster/project-usage", async (route) => {
    const answer = await route.fetch()
    const usage = (await answer.json()) as Schemas.ProjectsUsage
    if ("error" in usage.namespaces) throw new Error("the demo server has metrics")
    const items = usage.namespaces.items.filter((item) => item.namespace !== "shop")
    await route.fulfill({ json: { ...usage, namespaces: { items } } })
  })
  await page.goto("/projects")
  const shop = page.getByRole("listitem").filter({
    has: page.getByRole("link", { name: "shop", exact: true }),
  })
  const label = await shop.getByText("Memory", { exact: true }).boundingBox()
  const bar = await shop.locator('[data-slot="segmented-bar"]').last().boundingBox()
  if (!label || !bar) throw new Error("the card shows a label and a bar")
  expect(bar.x).toBeGreaterThanOrEqual(label.x + label.width)
})

test("clearing an unmatched search keeps system components visible", async ({ page }) => {
  await page.route("**/api/v1/projects", async (route) => {
    if (route.request().method() !== "GET") return route.fallback()
    const response = await route.fetch()
    const json = await response.json()
    for (let i = 0; i < 11; i++)
      json.items.push({
        adopted: false,
        name: "outside-" + i,
        id: "projects/outside-" + i,
        system: false,
      })
    await route.fulfill({ response, json })
  })
  await page.goto("/projects")
  const other = page.getByRole("region", { name: "Other services in the cluster" })
  const system = other.getByRole("switch")
  await system.click()
  await other.getByRole("searchbox").fill("unmatched")
  await other.getByRole("button", { name: "Clear search" }).click()
  await expect(other.getByText("outside-0")).toBeVisible()
  await expect(system).toBeChecked()
})
