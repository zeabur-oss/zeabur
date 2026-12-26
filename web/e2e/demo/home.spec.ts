import type { Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"

const attention = (page: Page) => page.getByRole("region", { name: "Needs attention" })
const status = (page: Page) => page.getByRole("region", { name: "Status" })

/** Changes the answer to a read of `path`. */
const change = <T>(page: Page, path: string, to: (answer: T) => T) =>
  page.route(`**/api/v1/${path}`, async (route) => {
    if (route.request().method() !== "GET") return route.fallback()
    const response = await route.fetch()
    await route.fulfill({ response, json: to((await response.json()) as T) })
  })

const noProblems = (page: Page) =>
  change<Schemas.ProblemList>(page, "cluster/problems", () => ({
    items: [],
    errors: [],
    unchecked: [],
  }))

/** Answers 403 to `path`, to the check of whether the page opens as well as to its read. */
const refuse = (page: Page, path: string) =>
  page.route(`**/api/v1/${path}`, (route) =>
    route.fulfill({
      status: 403,
      contentType: "application/problem+json",
      json: { title: "Forbidden", status: 403 },
    }),
  )

const failBackups = (page: Page) =>
  change<Schemas.ClusterBackups>(page, "cluster/backups", (backups) => ({
    ...backups,
    verdict: { state: "failed", health: "fail" },
  }))

test("a failed cluster backup is on Home, with a button to the backups", async ({ page }) => {
  await failBackups(page)
  await page.goto("/")
  const list = attention(page)
  await list.getByRole("button", { name: /more$/ }).click()
  const row = list.getByRole("listitem").filter({ hasText: "The last backup didn't finish." })
  await row.getByRole("link", { name: "View backups" }).click()
  await expect(page).toHaveURL(/\/cluster\/backups$/)
})

test("an expired API token on Home opens the API tokens", async ({ page }) => {
  await page.clock.setFixedTime(new Date("2026-10-26T09:00:00Z"))
  await page.goto("/")
  const list = attention(page)
  await list.getByRole("button", { name: /more$/ }).click()
  await list.getByRole("link", { name: "View API tokens" }).click()
  await expect(page).toHaveURL(/\/members\/tokens$/)
  await expect(page.getByRole("tab", { name: "API tokens", selected: true })).toBeVisible()
})

test("someone who may not open the backups is told nothing about them", async ({ page }) => {
  await noProblems(page)
  await refuse(page, "cluster/backups")
  await refuse(page, "members")
  await page.goto("/")
  await expect(status(page)).not.toContainText("Couldn't check everything")
  await expect(attention(page)).toHaveCount(0)
})

test("Home says that it could not check when the backups cannot be read", async ({ page }) => {
  await noProblems(page)
  await refuse(page, "members")
  await change<Schemas.ClusterBackups>(page, "cluster/backups", (backups) => ({
    ...backups,
    verdict: { state: "unknown", health: "warn" },
  }))
  await page.goto("/")
  await expect(status(page)).toContainText("Couldn't check everything")
})

test("Home says that it could not check when a part of the members was not read", async ({
  page,
}) => {
  await noProblems(page)
  await refuse(page, "cluster/backups")
  await change<Schemas.MembersView>(page, "members", (members) => ({
    ...members,
    items: { items: [] },
    invitations: { items: [] },
    apiTokens: { error: { code: 500, message: "etcdserver: request timed out" } as Schemas.Status },
  }))
  await page.goto("/")
  await expect(status(page)).toContainText("Couldn't check everything")
})

test("a server's memory and disk are on Home, and lead to the server", async ({ page }) => {
  await change<Schemas.NodeList>(page, "cluster/nodes", (list) => ({
    ...list,
    items: [
      ...list.items,
      ...list.items.map((node) => ({
        ...node,
        name: "west-" + node.name,
        id: "west-" + node.id,
        issues: [],
      })),
    ],
  }))
  await page.goto("/")
  const servers = page.getByRole("region", { name: "Servers" })
  await servers.getByRole("button", { name: /more$/ }).click()
  const last = servers.getByRole("link", { name: "west-vps-3" })
  await expect(last).toBeVisible()
  await servers.getByRole("button", { name: "Show less" }).click()
  await expect(last).toBeHidden()
  await expect(servers.getByRole("link", { name: "View cluster" })).toHaveAttribute(
    "href",
    "/cluster",
  )
  const recent = page.getByRole("region", { name: "Recent projects" })
  await expect(recent.getByRole("link", { name: /^All .* projects$/ })).toHaveAttribute(
    "href",
    "/projects",
  )
  const memory = servers.getByRole("link", { name: /^Memory/ }).first()
  await memory.focus()
  await expect(page.getByText(/^[\d.]+( GiB)? of [\d.]+ GiB$/)).toBeVisible()
  await memory.click()
  await expect(page).toHaveURL(/\/cluster\/servers\//)
})

test("without a project, Home offers to create the first one", async ({ page }) => {
  await noProblems(page)
  await change<Schemas.ProjectList>(page, "projects", (list) => ({
    ...list,
    items: list.items.filter((project) => !project.adopted),
  }))
  await page.goto("/")
  await expect(page.getByRole("main")).toContainText("Create your first project")
  await expect(page.getByRole("button", { name: "Create project" })).toBeVisible()
  await page.getByRole("link", { name: "View services already in the cluster" }).click()
  await expect(page).toHaveURL(/\/projects#other-services$/)
})

test("a clear problems list cannot vouch for projects whose services didn't load", async ({
  page,
}) => {
  await noProblems(page)
  await refuse(page, "cluster/backups")
  await refuse(page, "members")
  let partial = false
  await change<Schemas.ProjectList>(page, "projects", (list) => ({
    ...list,
    items: list.items.map((item) => {
      if (item.name !== "shop" || !item.workloads || "error" in item.workloads) return item
      const error = { code: 500, reason: "InternalError", message: "Couldn't read services" }
      return { ...item, workloads: partial ? { ...item.workloads, errors: [error] } : { error } }
    }),
  }))
  await page.goto("/")
  await expect(status(page)).toContainText("Couldn't fully check 1 project.")
  partial = true
  await page.reload()
  await expect(status(page)).toContainText("Couldn't fully check 1 project.")
})
