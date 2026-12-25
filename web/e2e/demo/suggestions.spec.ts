import { change, refuse } from "../api"
import { expect, test } from "../fixtures"
import type { Page } from "@playwright/test"

const suggestions = "/projects/shop/suggestions"
const permissions = "Services aren't checked for excess permissions"

/** Adds the finding about `db`, whose data is on no disk. */
const databaseWithoutDisk = (page: Page) =>
  change(page, "listProjectGaps", ["shop"], (list) => {
    list.items.push({
      rule: "ephemeral-data",
      group: "dataLoss",
      severity: "warning",
      about: "StatefulSet/db",
      service: "StatefulSet/db",
      subject: { apiVersion: "apps/v1", kind: "StatefulSet", name: "db" },
      message: {
        key: "gap.ephemeralData.statefulSet",
        params: { container: "db", software: "postgres", path: "/var/lib/postgresql" },
      },
      fix: { type: "manual" },
      citations: [],
      skipped: false,
    })
    return list
  })

test("the suggestions name what they are about, and a button opens the setting", async ({
  page,
}) => {
  await page.goto("/projects/shop")
  await page
    .getByRole("region", { name: "Needs attention" })
    .getByRole("link", { name: "View suggestions" })
    .click()
  await expect(page).toHaveURL(/\/projects\/shop\/suggestions/)
  await expect(page.getByRole("link", { name: "Overview" }).first()).toHaveAttribute(
    "aria-current",
    "page",
  )

  const backups = page.getByRole("listitem").filter({ hasText: "orders has no backups" })
  await expect(backups.getByRole("link", { name: "Set up backups" })).toBeVisible()

  // One row for the project, whatever the number of its services.
  const connections = page
    .getByRole("listitem")
    .filter({ hasText: "7 services have no rule that limits incoming connections" })
  await expect(connections).toContainText("nightly-report, api, error-pages")
  await connections.getByRole("link", { name: "Open settings" }).click()
  await expect(page.getByRole("dialog", { name: "Connections from other projects" })).toBeVisible()
})

test("a skipped suggestion leaves the count for everyone until it is restored", async ({
  page,
}) => {
  await page.goto(suggestions)
  const skipped = page.getByRole("region", { name: "Skipped" })
  const skip = page.getByRole("button", { name: `More actions for “${permissions}”` })
  await skip.click()
  await page.getByRole("menuitem", { name: "Skip" }).click()
  await expect(skipped).toContainText(permissions)
  await expect(skip).toHaveCount(0)
  await page.reload()
  await expect(skipped).toContainText(permissions)

  await skipped.getByRole("button", { name: "Restore" }).click()
  await expect(skip).toBeVisible()
  await expect(skipped).toHaveCount(0)
})

test("a skip that the server refuses says why, and the suggestion stays", async ({ page }) => {
  await refuse(page, "planProject", ["shop", { changes: [] }], {
    type: "/problems/policy-denied",
    title: "A policy in the cluster refused this",
    status: 403,
    detail: 'admission webhook "labels.example.com" denied the request',
    fix: "Change what it names, or ask whoever runs the policy.",
    kind: "policy-denied",
    summary: { key: "problem.summary.policy-denied", params: { name: "shop" } },
  })
  await page.goto(suggestions)
  const skip = page.getByRole("button", { name: `More actions for “${permissions}”` })
  await skip.click()
  await page.getByRole("menuitem", { name: "Skip" }).click()
  const refusal = page.getByRole("main").getByRole("alert")
  await expect(refusal).toContainText("policy")
  await expect(refusal).toBeInViewport()
  await expect(skip).toBeVisible()
})

test("a database without a disk says how to keep its data, and links to the YAML", async ({
  page,
}) => {
  await databaseWithoutDisk(page)
  await page.goto(suggestions)
  await page
    .getByRole("listitem")
    .filter({ hasText: "db doesn't keep data on a disk" })
    .getByRole("button", { name: "View" })
    .click()
  const drawer = page.getByRole("dialog")
  await expect(drawer).toContainText("export the data")
  await drawer.getByRole("link", { name: "Edit YAML" }).click()
  await expect(page.getByRole("textbox", { name: "YAML of StatefulSet/db" })).toBeVisible()
  await expect(page.getByRole("navigation", { name: "Objects of db" })).toBeVisible()
})

test("a person who may only read opens a finding, without a way to change it", async ({ page }) => {
  await databaseWithoutDisk(page)
  await change(page, "getProjectNamespace", ["shop"], (now) => ({ ...now, readOnly: true }))
  await page.goto(suggestions)
  const row = page.getByRole("listitem").filter({ hasText: "db doesn't keep data on a disk" })
  await row.getByRole("button", { name: "View" }).click()
  const drawer = page.getByRole("dialog")
  await expect(drawer).toContainText("export the data")
  await expect(drawer.getByRole("link", { name: "Edit YAML" })).toHaveCount(0)
  await page.keyboard.press("Escape")
  await expect(page.getByRole("button", { name: "Turn on" })).toHaveCount(0)
})
