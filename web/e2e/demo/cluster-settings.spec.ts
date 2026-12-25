import type { Page } from "@playwright/test"

import type { DomainsSetting, PublicAddressesSetting, SignInSetting } from "../../src/api/zeabur.ts"
import { expect, test } from "../fixtures"

const row = (page: Page, group: string) => page.getByRole("region", { name: group })

/** Changes what the demo answers for one setting, and keeps what the page saves. */
async function setting<T>(page: Page, name: string, change: (now: T) => Partial<T>) {
  const saved: unknown[] = []
  await page.route(`**/api/v1/settings/${name}`, async (route) => {
    const request = route.request()
    if (request.method() !== "GET") saved.push(request.postDataJSON())
    const response = await route.fetch({ method: "GET", postData: undefined })
    const now = (await response.json()) as T
    await route.fulfill({ response, json: { ...now, ...change(now) } })
  })
  return saved
}

test("your own domain shows its DNS record before it is saved", async ({ page }) => {
  const generated = "203-0-113-10.sslip.io"
  const saved = await setting<DomainsSetting>(page, "domains", () => ({
    default: [generated],
    suffixes: [{ name: generated, probe: "check", dns: "pointsHere", sslip: "203.0.113.10" }],
  }))
  await page.goto("/cluster/settings")
  const addresses = row(page, "Addresses and HTTPS")
  await expect(addresses).toContainText(`web-shop.${generated}, with no DNS to set up`)
  await addresses.getByRole("button", { name: "Use your own domain" }).click()

  const form = page.getByRole("dialog", { name: "Addresses of new services" })
  const save = form.getByRole("button", { name: "Save changes" })
  await expect(save).toBeDisabled()
  await form.getByRole("textbox", { name: "Domain" }).fill("*.apps.example.org")
  await expect(form).toContainText("web-shop.apps.example.org")
  const record = form.getByRole("definition").getByRole("textbox")
  await expect(record.nth(1)).toHaveValue("*.apps.example.org")
  await expect(record.nth(2)).toHaveValue("203.0.113.10")
  await save.click()
  await expect(form).toBeHidden()
  expect(saved).toEqual([{ suffixes: ["apps.example.org"] }])
})

test("security keys only can't be saved before the administrator has one", async ({ page }) => {
  await setting<SignInSetting>(page, "sign-in", () => ({ deviceBoundPasskey: false }))
  await page.goto("/cluster/settings")
  await page.getByRole("button", { name: "Edit: How administrators are protected" }).click()
  const form = page.getByRole("dialog", { name: "How administrators are protected" })
  const save = form.getByRole("button", { name: "Save changes" })
  await expect(save).toBeEnabled()
  await form.getByRole("switch", { name: "Security keys only" }).click()
  await expect(form).toContainText("You have no security key yet")
  await expect(form.getByRole("link", { name: /^Add/ })).toBeVisible()
  await expect(save).toBeDisabled()
})

test("changing the idle time keeps the way to sign in that was set by hand", async ({ page }) => {
  const saved = await setting<SignInSetting>(page, "sign-in", () => ({ adminSignIn: "passkey" }))
  await page.goto("/cluster/settings")
  await expect(row(page, "Sign-in")).toContainText("Passkeys only")
  await page.getByRole("button", { name: "Edit: How administrators are protected" }).click()
  const form = page.getByRole("dialog", { name: "How administrators are protected" })
  await expect(form).toContainText("Set by hand: passkeys only")
  await form.getByRole("combobox").click()
  await page.getByRole("option", { name: "15 minutes" }).click()
  await form.getByRole("button", { name: "Save changes" }).click()
  await expect(form).toBeHidden()
  expect(saved).toEqual([{ teams: "multiple" }])
})

test("changing the idle time leaves a choice that is not in effect for later", async ({ page }) => {
  const saved = await setting<SignInSetting>(page, "sign-in", () => ({ adminAal3Unread: true }))
  await page.goto("/cluster/settings")
  await page.getByRole("button", { name: "Edit: How administrators are protected" }).click()
  const form = page.getByRole("dialog", { name: "How administrators are protected" })
  await form.getByRole("combobox").click()
  await page.getByRole("option", { name: "15 minutes" }).click()
  await form.getByRole("button", { name: "Save changes" }).click()
  await expect(form).toBeHidden()
  expect(saved).toEqual([{ teams: "multiple" }])
})

test("a choice of an older version that is not in effect can be turned on", async ({ page }) => {
  const saved = await setting<SignInSetting>(page, "sign-in", () => ({
    adminAal3Unread: true,
    deviceBoundPasskey: true,
  }))
  await page.goto("/cluster/settings")
  await expect(row(page, "Sign-in")).toContainText("Security keys only is not in effect")
  await page.getByRole("button", { name: "Edit: How administrators are protected" }).click()
  const form = page.getByRole("dialog", { name: "How administrators are protected" })
  const keys = form.getByRole("switch", { name: "Security keys only" })
  await expect(keys).not.toBeChecked()
  await keys.click()
  await form.getByRole("button", { name: "Save changes" }).click()
  await expect(form).toBeHidden()
  expect(saved).toEqual([{ adminAal3: true }])
})

test("the address for kubectl leaves the DNS records as they are", async ({ page }) => {
  const records = [{ type: "ALIAS", value: "lb.example.org" }]
  const saved = await setting<PublicAddressesSetting>(page, "public-addresses", () => ({ records }))
  await page.goto("/cluster/settings")
  await expect(row(page, "Addresses and HTTPS")).toContainText("lb.example.org, set by hand")
  await page.getByRole("button", { name: "Edit: Address for kubectl" }).click()
  const form = page.getByRole("dialog", { name: "Address for kubectl" })
  await form.getByRole("textbox").fill("https://k8s.example.org:6443")
  await form.getByRole("button", { name: "Save changes" }).click()
  await expect(form).toBeHidden()
  expect(saved).toEqual([{ records, apiServer: "https://k8s.example.org:6443" }])
})

test("a setting that can't be read says so, and offers no form", async ({ page }) => {
  await setting<SignInSetting>(page, "sign-in", (now) => ({
    errors: [
      {
        code: 403,
        reason: "Forbidden",
        message: "configmaps is forbidden",
        details: { kind: "configmaps" },
      } as SignInSetting["errors"][number],
    ],
    teams: now.teams,
  }))
  await page.goto("/cluster/settings")
  const signIn = row(page, "Sign-in")
  await expect(signIn).toContainText("You don't have permission to see this setting")
  await expect(signIn.getByRole("button")).toBeHidden()
})

test("only the way to GitHub opens the form that connects it, not the way back", async ({
  page,
}) => {
  const form = page.getByRole("dialog", { name: "Connect GitHub" })
  await page.goto("/cluster/settings?project=shop")
  await expect(form).toBeVisible()
  await page.goto("/cluster/settings?project=shop&code=c&state=s")
  await expect(page.getByRole("dialog", { name: "Save the GitHub App" })).toBeVisible()
  await expect(page.getByText("Deploy from GitHub", { exact: true })).toBeAttached()
  await expect(form).toBeHidden()
})
