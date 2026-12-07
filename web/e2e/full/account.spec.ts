import type { Page } from "@playwright/test"

import { expect, test } from "../fixtures.ts"
import { authenticator, enrol, signInAtZeaburIdentity } from "./identity.ts"

// A member manages their passkeys on Zeabur Identity's account page, reached from Zeabur's.
// scripts/e2e-browser.sh sets, besides ZEABUR_E2E_URL:
//
//   ZEABUR_E2E_MEMBER_LINK   an invitation `zeabur-identityctl invite` printed for `e2e-member`,
//                           in no group
const env = (name: string, fallback = "") => process.env[name] ?? fallback
const memberLink = env("ZEABUR_E2E_MEMBER_LINK")
const zeabur = env("ZEABUR_E2E_URL")
const identity = memberLink ? new URL(memberLink).origin : ""

test.beforeAll(() => {
  if (!memberLink) throw new Error("ZEABUR_E2E_MEMBER_LINK is not set")
})

// Passkeys are one item of the "Sign-in methods" list, next to the password and linked accounts;
// the passkeys themselves are the list inside that item.
const passkeys = (page: Page) =>
  page
    .getByRole("region", { name: "Sign-in methods" })
    .getByRole("listitem")
    .filter({ has: page.getByRole("heading", { level: 3, name: "Passkeys" }) })
const sessions = (page: Page) => page.getByRole("region", { name: "Sessions" })
const passkey = (page: Page, label: string) =>
  passkeys(page).getByRole("list", { name: "Passkeys" }).getByRole("listitem").filter({
    hasText: label,
  })
const confirmRemove = async (row: ReturnType<typeof passkey>) => {
  await row.getByRole("button", { name: "Remove" }).click()
  const dialog = row.getByRole("dialog", { name: "Remove this passkey?" })
  await expect(dialog).toBeVisible()
  await dialog.getByRole("button", { name: "Remove" }).click()
}
// The sessions other than the page's own sit in a disclosure, closed until it is opened.
const otherSessions = async (page: Page) => {
  await sessions(page)
    .getByText(/^Other sessions/)
    .click()
  return sessions(page).getByRole("listitem")
}

async function signInToAccount(page: Page) {
  await page.getByRole("button", { name: "Sign in with a passkey" }).click()
  await expect(page.getByText("Signed in as e2e-member")).toBeVisible({ timeout: 30_000 })
}

test("a member renames, adds and removes passkeys, and cannot remove the last one", async ({
  page,
  browser,
}) => {
  test.setTimeout(180_000)
  // The member's laptop: they enrol with it and sign in to Zeabur with it.
  const laptop = await authenticator(page)

  const [accountPage, laptopOnAccountPage] =
    await test.step("the member signs in to Zeabur and follows the link to manage sign-in", async () => {
      await enrol(page, memberLink)
      await page.goto("/")
      await signInAtZeaburIdentity(page, identity)
      await expect(page.getByRole("heading", { level: 1, name: "Home" })).toBeVisible()

      // The old address of the account page opens the settings page.
      await page.goto("/account")
      await expect(page).toHaveURL(/\/settings$/)
      await expect(page.getByRole("heading", { level: 1, name: "Settings" })).toBeVisible()
      const manage = page.getByRole("link", { name: /^Manage sign-in methods/ })
      await expect(manage).toHaveAttribute("href", `${identity}/account`)
      const opened = page.waitForEvent("popup")
      await manage.click()
      const account = await opened
      const device = await authenticator(account, await laptop.passkeys())
      await expect(account).toHaveURL(`${identity}/account`)
      await signInToAccount(account)
      return [account, device] as const
    })

  await test.step("their one passkey is listed, cannot be removed, and takes a new name", async () => {
    const only = passkeys(accountPage).getByRole("list", { name: "Passkeys" }).getByRole("listitem")
    await expect(passkeys(accountPage).getByText("Add a backup passkey")).toBeVisible()
    await expect(only).toContainText("This device")
    // With one passkey, the row has no Remove button.
    await expect(only.getByRole("button", { name: "Remove" })).toHaveCount(0)

    await only.getByRole("button", { name: "Rename" }).click()
    const rename = only.getByRole("dialog", { name: "Rename" })
    await rename.getByRole("textbox", { name: "Passkey name" }).fill("Work laptop")
    await rename.getByRole("button", { name: "Save" }).click()
    await expect(passkey(accountPage, "Work laptop")).toBeVisible({ timeout: 30_000 })
    await expect((await otherSessions(accountPage)).filter({ hasText: "Zeabur" })).toContainText(
      "Work laptop",
    )
  })

  // The page excludes passkeys the member already has, so the laptop is put away meanwhile.
  const phone = await test.step("they add a second passkey on their phone", async () => {
    await laptopOnAccountPage.remove()
    const device = await authenticator(accountPage)
    await passkeys(accountPage).getByRole("button", { name: "Add", exact: true }).click()
    const add = passkeys(accountPage).getByRole("dialog", { name: "Add a passkey" })
    await add.getByRole("textbox", { name: "Passkey name" }).fill("Phone")
    await add.getByRole("button", { name: "Add", exact: true }).click()
    await expect(passkey(accountPage, "Phone")).toBeVisible({ timeout: 30_000 })
    await expect(passkeys(accountPage).getByText("Add a backup passkey")).toBeHidden()
    expect(await device.passkeys()).not.toEqual([])
    return device
  })

  // On the phone, the account page lists both passkeys and stays open, not reloaded.
  const other = await browser.newContext({ baseURL: identity, locale: "en-US" })
  const onPhone = await other.newPage()
  await authenticator(onPhone, await phone.passkeys())
  await onPhone.goto("/account")
  await signInToAccount(onPhone)
  await expect(passkey(onPhone, "Work laptop")).toBeVisible()
  await expect(passkey(onPhone, "Phone")).toBeVisible()

  await test.step("removing the laptop's passkey signs out what it signed in", async () => {
    // Signing in a moment ago counts as the passkey confirmation, which lasts five minutes;
    // after that the page asks for one first (Zeabur Identity's own tests cover it).
    await confirmRemove(passkey(accountPage, "Work laptop"))
    // The account page's own session signed in with that passkey.
    await expect(
      accountPage.getByText("Sign in to see your passkeys and where you’re signed in."),
    ).toBeVisible({ timeout: 30_000 })
  })

  await test.step("the phone's page still lists two, but the last passkey is refused", async () => {
    const row = passkey(onPhone, "Phone")
    await confirmRemove(row)
    // The page lists the passkeys again and says why on the row.
    await expect(
      row.getByRole("alert").filter({
        hasText:
          "Your other passkeys were removed in the meantime. Add another before removing this one.",
      }),
    ).toBeVisible({ timeout: 30_000 })
    await expect(passkey(onPhone, "Work laptop")).toHaveCount(0)
    await expect(row.getByText("Remove this passkey?")).toBeHidden()
    await expect(passkeys(onPhone).getByText("Add a backup passkey")).toBeVisible()
    await expect(row.getByRole("button", { name: "Remove" })).toHaveCount(0)
    // Zeabur renews its session with a grant the removed passkey made, so that grant is revoked:
    // the access token Zeabur holds works until it expires, within minutes, then renewing fails.
    await expect(sessions(onPhone).getByText("Zeabur")).toHaveCount(0)
    await other.close()
  })

  await test.step("the removed passkey no longer signs in to Zeabur", async () => {
    const elsewhere = await browser.newContext({ baseURL: zeabur, locale: "en-US" })
    const signIn = await elsewhere.newPage()
    await authenticator(signIn, await laptop.passkeys())
    // The page's passkey autofill may send the passkey before the button is pressed.
    const answered = signIn.waitForResponse(
      (response) =>
        response.url() === `${identity}/login` && response.request().method() === "POST",
    )
    await signIn.goto("/")
    await expect(signIn).toHaveURL((url) => url.origin === identity)
    await Promise.race([
      answered,
      signIn
        .getByRole("button", { name: "Sign in with a passkey" })
        .click()
        .catch(() => answered),
    ])
    expect((await answered).ok()).toBe(false)
    await expect(signIn.getByRole("alert")).toHaveText(
      "Unable to verify the passkey. Try again or use another passkey.",
    )
    await expect(signIn).toHaveURL((url) => url.origin === identity)
    await elsewhere.close()
  })
})
