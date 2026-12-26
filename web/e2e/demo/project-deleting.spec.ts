import type { Page, Route } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"

const started = "2026-01-01T00:00:00Z"
const held: Schemas.ProjectDeleting = {
  startedAt: started,
  stalled: true,
  remaining: [{ group: "postgresql.cnpg.io", resource: "clusters", count: 1 }],
  finalizers: [{ finalizer: "cnpg.io/cleanup", count: 1 }],
  held: [
    {
      group: "postgresql.cnpg.io",
      resource: "clusters",
      kind: "Cluster",
      name: "ledger",
      finalizers: ["cnpg.io/cleanup"],
    },
  ],
}

/** Serves `lab` as a project being deleted, until `gone` is set. */
async function deleting(page: Page, state: Schemas.ProjectDeleting) {
  const cluster = { gone: false }
  await page.route("**/api/v1/projects", async (route: Route) => {
    const response = await route.fetch()
    const list = (await response.json()) as Schemas.ProjectList
    const items = list.items
      .filter((p) => !(cluster.gone && p.name === "lab"))
      .map((p) => (p.name === "lab" ? { ...p, deleting: true } : p))
    await route.fulfill({ response, json: { ...list, items } })
  })
  await page.route("**/api/v1/projects/lab/namespace", async (route: Route) => {
    if (cluster.gone) return await route.fulfill({ status: 403, json: { code: 403 } })
    const response = await route.fetch()
    const namespace = (await response.json()) as Schemas.ProjectNamespace
    await route.fulfill({ response, json: { ...namespace, deleting: state } })
  })
  return cluster
}

test("a project being deleted shows only its deletion", async ({ page }) => {
  await deleting(page, held)
  await page.goto("/projects/lab/settings")
  await expect(page).toHaveURL(/\/projects\/lab$/)
  const main = page.getByRole("main")
  const cleaning = main.getByRole("region", { name: "Still cleaning up" })
  await expect(cleaning.getByRole("listitem")).toHaveText(/ledger.*PostgreSQL/)
  await expect(cleaning.getByRole("button", { name: "Force delete" })).toBeVisible()
  await expect(page.getByRole("button", { name: /^Add/ })).toHaveCount(0)
  await expect(page.getByRole("link", { name: "Settings", exact: true })).toHaveCount(0)
})

test("Force delete is offered only once the deletion stalls", async ({ page }) => {
  await deleting(page, { ...held, stalled: false })
  await page.goto("/projects/lab")
  await expect(page.getByRole("region", { name: "Still cleaning up" })).toBeVisible()
  await expect(page.getByRole("button", { name: "Force delete" })).toHaveCount(0)
})

test("a project is deleted from its settings once its name is typed", async ({ page }) => {
  await page.goto("/projects/lab/settings")
  await page.getByRole("main").getByRole("button", { name: "Delete", exact: true }).click()
  const dialog = page.getByRole("dialog", { name: "Delete project lab" })
  const confirm = dialog.getByRole("button", { name: "Delete project" })
  await expect(confirm).toBeDisabled()
  await dialog.getByRole("textbox", { name: "Type lab to confirm" }).fill("lab")
  await confirm.click()
  await expect(dialog).toHaveCount(0)
  // The dialog closes when the deletion is sent, not when it is done.
  await expect
    .poll(async () => {
      const answer = await page.request.get("/api/v1/projects")
      const { items } = (await answer.json()) as Schemas.ProjectList
      const names = items.map((project) => project.name)
      return names.filter((name) => ["shop", "lab"].includes(name))
    })
    .toEqual(["shop"])
})

test("the page says the project is deleted when it has left the list", async ({ page }) => {
  const cluster = await deleting(page, held)
  await page.goto("/projects/lab")
  await expect(page.getByRole("region", { name: "Still cleaning up" })).toBeVisible()
  cluster.gone = true
  await expect(page.getByRole("link", { name: "Back to projects" })).toBeVisible({
    timeout: 20_000,
  })
})

test("a cluster backup that couldn't be read is not offered to restore the project", async ({
  page,
}) => {
  await page.route("**/api/v1/projects/lab/plan", async (route) => {
    const response = await route.fetch()
    const plan = (await response.json()) as Schemas.Plan
    for (const warning of plan.warnings)
      if (warning.type === "deletesProject")
        Object.assign(warning, {
          backups: warning.backups.filter((b) => b.kind !== "project"),
          projectBackupUnknown: true,
        })
    await route.fulfill({ response, json: plan })
  })
  await page.goto("/projects/lab/settings")
  await page.getByRole("main").getByRole("button", { name: "Delete", exact: true }).click()
  const review = page.getByRole("dialog")
  await expect(review).toContainText("Can't tell whether it has this project")
  await expect(review).not.toContainText("This project has a cluster backup")
})

test("the review names the last cluster backup of the project and says which volume is unread", async ({
  page,
}) => {
  await page.route("**/api/v1/projects/lab/plan", async (route) => {
    const response = await route.fetch()
    const plan = (await response.json()) as Schemas.Plan
    for (const warning of plan.warnings)
      if (warning.type === "deletesProject")
        Object.assign(warning, {
          backups: [{ kind: "project", name: "lab", fate: "unknown" }],
          volumes: [{ claim: "data", volume: "pv-1" }],
        })
    await route.fulfill({ response, json: plan })
  })
  await page.route("**/api/v1/projects/lab/backups", async (route) => {
    const response = await route.fetch()
    const read = (await response.json()) as Schemas.ProjectBackups
    const coverage = read.coverage.map((c) =>
      c.target.kind === "namespace" ? { ...c, restorableTo: "2026-10-26T02:00:00Z" } : c,
    )
    await route.fulfill({ response, json: { ...read, coverage } })
  })
  await page.goto("/projects/lab/settings")
  await page.getByRole("main").getByRole("button", { name: "Delete", exact: true }).click()
  const review = page.getByRole("dialog")
  await expect(review).toContainText(/This project has a cluster backup\s*The last one ended \w+/)
  await expect(review).not.toContainText(/can (only )?be restored/i)
  await expect(review).toContainText("Couldn't read the settings of data")
})
