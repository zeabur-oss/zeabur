import type { Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"

const manageSignInUrl = "https://identity.example.com/account"

/** Serves the person's account with `change`. */
async function account(page: Page, change: Partial<Schemas.AccountView>) {
  const response = await page.request.get("/api/v1/account")
  const body = (await response.json()) as Schemas.AccountView
  await page.route("**/api/v1/account", (route) =>
    route.fulfill({ response, json: { ...body, manageSignInUrl, ...change } }),
  )
}

test("a member reads what they can do in each project, and which could not be read", async ({
  page,
}) => {
  await account(page, {
    clusterAdmin: false,
    projects: [
      { name: "billing" },
      { name: "blog", role: "viewer" },
      { name: "lab", role: "none" },
      { name: "shop", role: "developer" },
    ],
  })
  await page.route("**/api/v1/members", (route) =>
    route.fulfill({
      status: 403,
      json: { code: 403, reason: "Forbidden", message: "users is forbidden" },
    }),
  )
  await page.goto("/settings")
  const access = page.getByRole("region", { name: "Projects you can use" })
  const row = (project: string) => access.getByRole("listitem").filter({ hasText: project })
  await expect(row("shop")).toContainText("Deploys, changes variables")
  await expect(row("blog")).toContainText("Sees status and events only")
  await expect(row("billing")).toContainText("Couldn't read what you can do here")
  await expect(row("lab")).toHaveCount(0)
  await expect(page.getByRole("main")).toContainText("ask a cluster administrator")
  // A member cannot read their own sign-in methods, so the page gives the advice, not a count.
  await expect(page.getByRole("region", { name: "Account" })).toContainText("Set up at least two")
})

test("a person with one way to sign in is told so, with the step to add another", async ({
  page,
}) => {
  await account(page, {})
  const response = await page.request.get("/api/v1/members")
  const body = (await response.json()) as Schemas.MembersView
  if (!("items" in body.items)) throw new Error("the demo's members are readable")
  const items = body.items.items.map((m) =>
    m.you ? { ...m, passkeys: m.passkeys.slice(0, 1) } : m,
  )
  await page.route("**/api/v1/members", (route) =>
    route.fulfill({ response, json: { ...body, items: { items } } }),
  )
  await page.goto("/settings")
  const you = page.getByRole("region", { name: "Account" })
  await expect(you).toContainText("Only MacBook Pro. If you lose it, you can't sign in.")
  await expect(you.getByRole("link", { name: "Add a way to sign in" })).toHaveAttribute(
    "href",
    manageSignInUrl,
  )
})

test("clearing a search brings back the projects a member can use", async ({ page }) => {
  await account(page, {
    clusterAdmin: false,
    projects: Array.from({ length: 11 }, (_, i) => ({ name: "shop-" + i, role: "viewer" })),
  })
  await page.goto("/settings")
  await expect(page).toHaveTitle("Settings – Zeabur")
  const access = page.getByRole("region", { name: "Projects you can use" })
  await access.getByRole("searchbox").fill("books")
  await expect(access).toContainText("No projects match")
  await access.getByRole("button", { name: "Clear search" }).click()
  await expect(access.getByText("shop-0", { exact: true })).toBeVisible()
  for (const [projects, message] of [
    [undefined, "Couldn't list the projects"],
    [[], "You can't use any project yet."],
  ] as const) {
    await account(page, { clusterAdmin: false, projects: projects && [...projects] })
    await page.reload()
    await expect(access).toContainText(message)
    await expect(access.getByRole("button", { name: "Clear search" })).toBeHidden()
  }
  await account(page, { clusterAdmin: true })
  await page.reload()
  await expect(access).toContainText("All projects")
  await expect(access.getByRole("searchbox")).toBeHidden()
})
