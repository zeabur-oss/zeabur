import type { Page } from "@playwright/test"

import type {
  ClusterNameSetting,
  DomainsSetting,
  PublicAddressesSetting,
  SignInSetting,
} from "../../src/api/zeabur.ts"
import { expect, test } from "../fixtures"

const row = (page: Page, group: string) => page.getByRole("region", { name: group })

/** Changes what the page reads of one setting. What it saves reaches the server. */
async function shown<T>(page: Page, name: string, change: (now: T) => Partial<T>) {
  await page.route(`**/api/v1/settings/${name}`, async (route) => {
    if (route.request().method() !== "GET") return route.fallback()
    const response = await route.fetch()
    const now = (await response.json()) as T
    await route.fulfill({ response, json: { ...now, ...change(now) } })
  })
}

/** One setting as the server has it. */
const stored = async <T>(page: Page, name: string) =>
  (await (await page.request.get(`/api/v1/settings/${name}`)).json()) as T

test("your own domain shows its DNS record before it is saved", async ({ page }) => {
  const generated = "203-0-113-10.sslip.io"
  await shown<DomainsSetting>(page, "domains", () => ({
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
  const { source, suffixes } = await stored<DomainsSetting>(page, "domains")
  expect(source).toBe("setting")
  expect(suffixes.map((suffix) => suffix.name)).toEqual(["apps.example.org"])
})

test("security keys only can't be saved before the administrator has one", async ({ page }) => {
  await shown<SignInSetting>(page, "sign-in", () => ({ deviceBoundPasskey: false }))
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
  await shown<SignInSetting>(page, "sign-in", () => ({ adminSignIn: "passkey" }))
  await page.goto("/cluster/settings")
  await expect(row(page, "Sign-in")).toContainText("Passkeys only")
  await page.getByRole("button", { name: "Edit: How administrators are protected" }).click()
  const form = page.getByRole("dialog", { name: "How administrators are protected" })
  await expect(form).toContainText("Set by hand: passkeys only")
  await form.getByRole("combobox").click()
  await page.getByRole("option", { name: "15 minutes" }).click()
  await form.getByRole("button", { name: "Save changes" }).click()
  await expect(form).toBeHidden()
  // Only what changed was sent, so the way to sign in is still the server's own.
  expect(await stored<SignInSetting>(page, "sign-in")).toMatchObject({
    teams: "multiple",
    adminSignIn: "two-factor",
  })
})

test("security keys only is turned on by an administrator who has one", async ({ page }) => {
  await page.goto("/cluster/settings")
  await page.getByRole("button", { name: "Edit: How administrators are protected" }).click()
  const form = page.getByRole("dialog", { name: "How administrators are protected" })
  await form.getByRole("switch", { name: "Security keys only" }).click()
  await form.getByRole("button", { name: "Save changes" }).click()
  await expect(form).toBeHidden()
  expect(await stored<SignInSetting>(page, "sign-in")).toMatchObject({
    adminSignIn: "device-bound-passkey",
  })
})

test("the address for kubectl leaves the DNS records as they are", async ({ page }) => {
  const records = [{ type: "ALIAS", value: "lb.example.org" }]
  const byHand = await page.request.patch("/api/v1/settings/public-addresses", {
    data: { records },
  })
  expect(byHand.ok()).toBe(true)
  await page.goto("/cluster/settings")
  await expect(row(page, "Addresses and HTTPS")).toContainText("lb.example.org, set by hand")
  await page.getByRole("button", { name: "Edit: Address for kubectl" }).click()
  const form = page.getByRole("dialog", { name: "Address for kubectl" })
  await form.getByRole("textbox").fill("https://k8s.example.org:6443")
  await form.getByRole("button", { name: "Save changes" }).click()
  await expect(form).toBeHidden()
  expect(await stored<PublicAddressesSetting>(page, "public-addresses")).toMatchObject({
    records,
    apiServer: "https://k8s.example.org:6443",
  })
})

test("a setting that can't be read says so, and offers no form", async ({ page }) => {
  await shown<SignInSetting>(page, "sign-in", (now) => ({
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
  await expect(signIn).toContainText("You don't have permission to view this setting")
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

test("a failed cluster name read is distinct from a name only admins can edit", async ({
  page,
}) => {
  let code = 503
  await shown<ClusterNameSetting>(page, "cluster-name", (now) => ({
    errors:
      code > 0
        ? [{ code, reason: "Unavailable", message: "Cannot read", details: { kind: "configmaps" } }]
        : [],
    storedIn:
      code === -1
        ? null
        : (now.storedIn ?? { kind: "ConfigMap", name: "settings", namespace: "zeabur" }),
    canChange: { allowed: false, denied: true },
  }))
  await page.goto("/cluster/settings")
  const main = page.getByRole("main")
  await expect(main).toContainText("Couldn't read this setting. Try again later.")
  await expect(main).not.toContainText("Only a cluster administrator can rename")
  code = 403
  await page.reload()
  await expect(main).toContainText("You don't have permission to view this setting.")
  code = 0
  await page.reload()
  await expect(main).toContainText("Only a cluster administrator can rename this cluster.")
  code = -1
  await page.reload()
  await expect(main).toContainText(
    "Zeabur OSS runs on your computer here, so it can't save a name for the cluster.",
  )
})

test("the channel type is chosen on creation and shown as text when editing", async ({ page }) => {
  await page.goto("/cluster/settings")
  const section = row(page, "Notify when the cluster has a problem")
  await section.getByRole("button", { name: "Add channel" }).click()
  const form = page.getByRole("dialog")
  const kind = form.getByRole("combobox", { name: "Send to" })
  await expect(kind).toBeEnabled()
  await page.keyboard.press("Escape")
  await section.getByRole("button", { name: "More actions for admins" }).click()
  await page.getByRole("menuitem", { name: "Edit" }).click()
  await expect(form).toContainText("Telegram")
  await expect(kind).toBeHidden()
})
