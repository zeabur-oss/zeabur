import type { Schemas } from "../../src/api/client"
import { change } from "../api.ts"
import { expect, test } from "../fixtures"
import { changeMember } from "./change-member"

const address = "/projects/shop/settings/members"

test.beforeEach(async ({ page }) => {
  // The demo's time: later, every link in it has expired.
  await page.clock.setFixedTime(new Date("2026-10-26T09:00:00Z"))
})

test("settings open the project's members, with its API tokens", async ({ page }) => {
  await page.goto("/projects/shop/settings")
  await page.getByRole("link", { name: "Manage members" }).click()
  const people = page.getByRole("region", { name: "Members", exact: true })
  await expect(people.getByRole("listitem").filter({ hasText: "Bob Chen" })).toContainText(
    "Developer",
  )
  const tokens = page.getByRole("region", { name: "API tokens that can use this project" })
  await expect(tokens.getByRole("listitem").filter({ hasText: "grafana" })).toContainText("Viewer")
  await expect(tokens).not.toContainText("backup-bot")
  await people.getByRole("button", { name: "Bob Chen" }).click()
  await expect(page.getByRole("dialog", { name: "Bob Chen" })).toContainText("Access")
})

test("a refusal for API tokens leaves the project's members visible", async ({ page }) => {
  await change(page, "listMembers", [], (members) => ({
    ...members,
    apiTokens: {
      error: {
        code: 403,
        reason: "Forbidden",
        details: { kind: "serviceaccounts" },
      } as Schemas.Status,
    },
  }))
  await page.goto(address)
  const tokens = page.getByRole("region", { name: "API tokens that can use this project" })
  await expect(tokens).toContainText("Viewing API tokens needs more permissions.")
  await expect(
    page
      .getByRole("region", { name: "Members", exact: true })
      .getByRole("button", { name: "Bob Chen" }),
  ).toBeVisible()
})

test("a member is added to the project and their other projects stay as they are now", async ({
  page,
}) => {
  await page.goto("/projects/lab/settings/members")
  await page.getByRole("button", { name: "Add member" }).click()
  const drawer = page.getByRole("dialog")
  await expect(drawer.getByRole("button", { name: "Review changes" })).toBeDisabled()
  await drawer.getByRole("combobox", { name: "Member" }).fill("bob")
  await page.getByRole("option", { name: /Bob Chen/ }).click()
  // Meanwhile another admin takes the member out of one project and adds them to another.
  await changeMember(page.request, { op: "project", username: "bob", project: "shop" })
  await changeMember(page.request, {
    op: "project",
    username: "bob",
    project: "billing",
    role: "viewer",
  })
  await drawer.getByRole("radio", { name: /^Viewer/ }).click()
  await drawer.getByRole("button", { name: "Review changes" }).click()
  await expect(drawer).toContainText("lab")
  await expect(drawer).not.toContainText("shop")
  await drawer.getByRole("button", { name: "Add member" }).click()
  await expect(drawer).toHaveCount(0)
  const people = page.getByRole("region", { name: "Members", exact: true })
  const bob = people.getByRole("listitem").filter({ hasText: "Bob Chen" })
  await expect(bob).toContainText("Viewer")
  await page.goto("/members")
  const row = page.getByRole("main").getByRole("listitem").filter({ hasText: "Bob Chen" })
  await expect(row).toContainText("billing")
  await expect(row).toContainText("lab")
  await expect(row).not.toContainText("shop")
})

test("someone who is not a member is invited with this project filled in", async ({ page }) => {
  await page.goto(address)
  await page.getByRole("button", { name: "Add member" }).click()
  await page.getByRole("dialog").getByRole("button", { name: "Invite member" }).click()
  const invite = page.getByRole("dialog", { name: "Invite a member" })
  await expect(invite.getByRole("combobox", { name: "Role in shop" })).toContainText("Developer")
  await expect(invite.getByRole("combobox", { name: "Role in blog" })).toContainText("No access")
})

test("a person who may not read the members sees no way to them", async ({ page }) => {
  await page.route("**/api/v1/members", (route) =>
    route.fulfill({
      status: 403,
      contentType: "application/problem+json",
      json: { title: "Forbidden", status: 403 },
    }),
  )
  await page.goto("/projects/shop/settings")
  await expect(page.getByRole("button", { name: "Copy Namespace" })).toBeVisible()
  await expect(page.getByRole("link", { name: /members/i })).toHaveCount(0)
})
