import { expect, test } from "../fixtures"
import { changeMember } from "./change-member"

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

test("a role changes in the drawer and is reviewed there", async ({ page }) => {
  await page.getByRole("button", { name: "Bob Chen" }).click()
  const bob = page.getByRole("dialog", { name: "Bob Chen" })
  await expect(bob.getByRole("button", { name: "Review changes" })).toHaveCount(0)
  await bob.getByRole("combobox", { name: "Role in shop" }).click()
  await page.getByRole("option", { name: "Viewer" }).click()
  await bob.getByRole("button", { name: "Review changes" }).click()
  await expect(bob).toContainText("Bob Chen can no longer change shop")
  await bob.getByRole("button", { name: "Back" }).click()
  await expect(bob.getByRole("combobox", { name: "Role in shop" })).toContainText("Viewer")
})

test("a reset names what it removes before it runs", async ({ page }) => {
  await page.getByRole("button", { name: "Carol Lin" }).click()
  await page.getByRole("button", { name: "Reset sign-in" }).click()
  const reset = page.getByRole("dialog", { name: "Reset sign-in for Carol Lin?" })
  await expect(reset).toContainText("1 passkey and 1 linked account")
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
