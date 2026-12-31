import type { Page } from "@playwright/test"

import type { MembersView } from "../../src/api/zeabur.ts"
import { expect, test } from "../fixtures"
import { changeMember } from "./change-member"

/** The member as the server has them; undefined when there is none. */
async function stored(page: Page, username: string) {
  const { items } = (await (await page.request.get("/api/v1/members")).json()) as MembersView
  if ("error" in items) throw new Error(JSON.stringify(items.error))
  return items.items.find((member) => member.username === username)
}

test.beforeEach(async ({ page }) => {
  // The demo's time: later, every link in it has expired.
  await page.clock.setFixedTime(new Date("2026-10-26T09:00:00Z"))
  await page.goto("/members")
})

test("someone who has not joined is listed once, with the state of their link", async ({
  page,
}) => {
  const main = page.getByRole("main")
  const dan = main.getByRole("listitem").filter({ hasText: "dan" })
  await expect(dan).toHaveCount(1)
  await expect(dan).toContainText("Sign-in not set up")
  await expect(dan).toContainText("Link expires")
  await expect(main).toContainText("Frank Wu can't sign in yet and has no working link")
})

test("the review of all access names a project that another admin gave meanwhile", async ({
  page,
}) => {
  await page.getByRole("button", { name: "Bob Chen" }).click()
  const bob = page.getByRole("dialog", { name: "Bob Chen" })
  await bob.getByRole("combobox", { name: "Role in shop" }).click()
  await page.getByRole("option", { name: "Viewer" }).click()
  await changeMember(page.request, {
    op: "project",
    username: "bob",
    project: "lab",
    role: "viewer",
  })
  await bob.getByRole("button", { name: "Review changes" }).click()
  await expect(bob).toContainText("Bob Chen loses access to lab")
})

test("a role changes in the drawer once it is reviewed there", async ({ page }) => {
  await page.getByRole("button", { name: "Bob Chen" }).click()
  const bob = page.getByRole("dialog", { name: "Bob Chen" })
  await expect(bob.getByRole("button", { name: "Review changes" })).toHaveCount(0)
  await bob.getByRole("combobox", { name: "Role in shop" }).click()
  await page.getByRole("option", { name: "Viewer" }).click()
  await bob.getByRole("button", { name: "Review changes" }).click()
  await expect(bob).toContainText("Bob Chen can no longer change shop")
  await bob.getByRole("button", { name: "Back" }).click()
  await expect(bob.getByRole("combobox", { name: "Role in shop" })).toContainText("Viewer")
  await bob.getByRole("button", { name: "Review changes" }).click()
  await bob.getByRole("button", { name: "Save access" }).click()
  await expect(bob).toHaveCount(0)
  expect((await stored(page, "bob"))?.projects).toContainEqual({ project: "shop", role: "viewer" })
})

test("a reset names what it removes, removes it and gives a new link", async ({ page }) => {
  await page.getByRole("button", { name: "Carol Lin" }).click()
  await page.getByRole("button", { name: "Reset sign-in" }).click()
  const reset = page.getByRole("dialog", { name: "Reset sign-in for Carol Lin?" })
  await expect(reset).toContainText("1 passkey and 1 linked account")
  await reset.getByRole("button", { name: "Reset sign-in" }).click()
  await expect(page.getByRole("dialog", { name: "Link for Carol Lin" })).toBeVisible()
  expect(await stored(page, "carol")).toMatchObject({ passkeys: [], linked: [] })
})

test("a removed member is gone", async ({ page }) => {
  await page.getByRole("button", { name: "Bob Chen" }).click()
  await page.getByRole("button", { name: "Remove member" }).click()
  const ask = page.getByRole("dialog", { name: "Remove Bob Chen?" })
  await ask.getByRole("button", { name: "Remove Bob Chen" }).click()
  await expect(page.getByRole("main").getByRole("button", { name: "Bob Chen" })).toHaveCount(0)
  expect(await stored(page, "bob")).toBeUndefined()
})

test("a member who gets a role during their removal stays listed with it until it is reviewed", async ({
  page,
}) => {
  await page.getByRole("button", { name: "Bob Chen" }).click()
  await page.getByRole("button", { name: "Remove member" }).click()
  const ask = page.getByRole("dialog", { name: "Remove Bob Chen?" })
  const confirm = ask.getByRole("button", { name: "Remove Bob Chen" })
  await expect(confirm).toBeEnabled()
  await changeMember(page.request, {
    op: "project",
    username: "bob",
    project: "lab",
    role: "viewer",
  })
  await confirm.click()
  await expect(ask).toContainText("someone gave them access to lab after your review")
  await expect(page.getByText("Removed Bob Chen")).toHaveCount(0)
  expect((await stored(page, "bob"))?.projects).toEqual([{ project: "lab", role: "viewer" }])
  await confirm.click()
  await expect(page.getByText("Removed Bob Chen")).toBeVisible()
  expect(await stored(page, "bob")).toBeUndefined()
})

test("a role changed while another admin takes it away is still shown", async ({ page }) => {
  await page.getByRole("button", { name: "Bob Chen" }).click()
  const bob = page.getByRole("dialog", { name: "Bob Chen" })
  await bob.getByRole("combobox", { name: "Role in shop" }).click()
  await page.getByRole("option", { name: "No access" }).click()
  await bob.getByRole("button", { name: "Review changes" }).click()
  await expect(bob.getByRole("button", { name: "Save access" })).toBeEnabled()
  await changeMember(page.request, {
    op: "project",
    username: "bob",
    project: "shop",
    role: "viewer",
  })
  await bob.getByRole("button", { name: "Save access" }).click()
  await expect(bob).toHaveCount(0)
  const row = page.getByRole("main").getByRole("listitem").filter({ hasText: "Bob Chen" })
  await expect(row).toContainText(/Viewer in .*shop/)
})

test("a link that was not copied is not lost by closing the drawer", async ({ page }) => {
  await page.getByRole("button", { name: "Frank Wu" }).click()
  await page.getByRole("dialog").getByRole("button", { name: "Create link" }).click()
  const link = page.getByRole("dialog", { name: "Link for Frank Wu" })
  await link.getByRole("button", { name: "Close", exact: true }).click()
  await expect(link).toContainText("You haven't copied the link yet")
  await page.keyboard.press("Escape")
  await expect(link).toBeVisible()
  await link.getByRole("button", { name: "Close anyway" }).click()
  await expect(link).toHaveCount(0)
})

test("members without Identity says who can enable invitations", async ({ page }) => {
  await page.route("**/api/v1/members", async (route) => {
    if (route.request().method() !== "GET") return route.fallback()
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), installed: false } })
  })
  await page.goto("/members")
  await expect(page.getByRole("main")).toContainText(
    "A cluster administrator needs to install Zeabur Identity before you can invite people.",
  )
})
