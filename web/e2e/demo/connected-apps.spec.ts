import type { Page } from "@playwright/test"

import type { ConnectedAppsView } from "../../src/api/zeabur.ts"
import { expect, test } from "../fixtures"

/** The app as the server has it; undefined when it is not connected. */
async function stored(page: Page, name: string) {
  const response = await page.request.get("/api/v1/members/apps")
  const { items } = (await response.json()) as ConnectedAppsView
  return items.find((app) => app.name === name)
}

test.beforeEach(async ({ page }) => {
  await page.goto("/members/apps")
})

test("an app is connected, and its secret is not lost by closing before it is copied", async ({
  page,
}) => {
  await page.getByRole("button", { name: "Connect app" }).click()
  const form = page.getByRole("dialog", { name: "Connect an app" })
  await form.getByRole("button", { name: "Review changes" }).click()
  await expect(form).toContainText("Enter a name of up to 128 characters.")
  await expect(form).toContainText("Enter the address the app returns to after sign-in.")

  await form.getByRole("textbox", { name: "App name" }).fill("Outline")
  await form
    .getByRole("textbox", { name: "Sign-in address 1" })
    .fill("https://wiki.example.com/auth/oidc.callback")
  await form.getByRole("button", { name: "Add address" }).click()
  const second = form.getByRole("textbox", { name: "Sign-in address 2" })
  await second.fill("https://*.example.com/callback")
  await form.getByRole("switch", { name: "Can act on the cluster" }).click()
  await form.getByRole("button", { name: "Review changes" }).click()
  await expect(second).toBeFocused()
  await expect(second).toHaveAccessibleDescription(/An address can't contain \*/)
  await expect(form.getByRole("textbox", { name: "Sign-in address 1" })).not.toHaveAttribute(
    "aria-invalid",
    "true",
  )

  await second.fill("https://docs.example.com/auth/oidc.callback")
  await form.getByRole("button", { name: "Review changes" }).click()
  await expect(form).toContainText("https://wiki.example.com/auth/oidc.callback")
  await expect(form).toContainText("https://docs.example.com/auth/oidc.callback")
  await expect(form).toContainText("Outline can act on the cluster")
  await form.getByRole("button", { name: "Connect app" }).click()

  const shown = page.getByRole("dialog", { name: "Outline is connected" })
  const values = shown.getByRole("textbox")
  await expect(values.first()).toHaveValue("https://identity.example.com")
  const app = await stored(page, "Outline")
  expect(app).toMatchObject({ kind: "server", clusterAccess: true })
  await expect(values.nth(1)).toHaveValue(app?.clientId ?? "no client ID")
  await shown.getByRole("button", { name: "Close", exact: true }).click()
  await expect(shown).toContainText("You haven't copied the secret yet")
  await shown.getByRole("button", { name: "Copy Client secret" }).click()
  await shown.getByRole("button", { name: "Done" }).click()
  await expect(shown).toHaveCount(0)
  await expect(page.getByRole("button", { name: "Outline", exact: true })).toBeVisible()
})

test("an app on a device gets no secret", async ({ page }) => {
  await page.getByRole("button", { name: "Connect app" }).click()
  const form = page.getByRole("dialog", { name: "Connect an app" })
  await form.getByRole("textbox", { name: "App name" }).fill("Notes")
  await form.getByRole("radio", { name: "In a browser or on a device" }).click()
  await form.getByRole("textbox", { name: "Sign-in address 1" }).fill("http://127.0.0.1:9000/")
  await form.getByRole("button", { name: "Review changes" }).click()
  await form.getByRole("button", { name: "Connect app" }).click()
  const shown = page.getByRole("dialog", { name: "Notes is connected" })
  await expect(shown.getByRole("button", { name: "Copy Client ID" })).toBeVisible()
  await expect(shown.getByRole("button", { name: "Copy Client secret" })).toHaveCount(0)
  await shown.getByRole("button", { name: "Done" }).click()
  await expect(shown).toHaveCount(0)
})

test("an app is edited, and its secret is replaced", async ({ page }) => {
  await page.getByRole("button", { name: "Grafana", exact: true }).click()
  const drawer = page.getByRole("dialog", { name: "Grafana" })
  await expect(drawer).toContainText("https://grafana.example.com/login/generic_oauth")
  await drawer.getByRole("button", { name: "Edit", exact: true }).click()
  const edit = page.getByRole("dialog", { name: "Edit Grafana" })
  await edit
    .getByRole("textbox", { name: "Sign-in address 1" })
    .fill("https://metrics.example.com/login/generic_oauth")
  await edit.getByRole("button", { name: "Review changes" }).click()
  await expect(edit).toContainText(
    "Sign-in can no longer return to https://grafana.example.com/login/generic_oauth.",
  )
  await edit.getByRole("button", { name: "Save changes" }).click()
  await expect(edit).toHaveCount(0)
  await expect(drawer).toContainText("https://metrics.example.com/login/generic_oauth")

  await drawer.getByRole("button", { name: "Replace secret" }).click()
  const replace = page.getByRole("dialog", { name: "Replace the secret of Grafana?" })
  await expect(replace).toContainText("The old secret stops working at once.")
  await replace.getByRole("button", { name: "Replace secret" }).click()
  const shown = page.getByRole("dialog", { name: "New secret for Grafana" })
  await shown.getByRole("button", { name: "Copy Client secret" }).click()
  await shown.getByRole("button", { name: "Done" }).click()
  await expect(drawer).toBeVisible()
})

test("the cluster switch of an app with tokens for other services says why it is fixed", async ({
  page,
}) => {
  await page.getByRole("button", { name: "Headlamp", exact: true }).click()
  await page.getByRole("dialog").getByRole("button", { name: "Edit", exact: true }).click()
  const edit = page.getByRole("dialog", { name: "Edit Headlamp" })
  const control = edit.getByRole("switch", { name: "Can act on the cluster" })
  await expect(control).toBeChecked()
  await expect(control).toBeDisabled()
  await expect(edit).toContainText("This app also gets tokens for other services")
})

test("the apps Zeabur uses cannot be changed, and the others can all be disconnected", async ({
  page,
}) => {
  const main = page.getByRole("main")
  const own = main.getByRole("region", { name: "Used by Zeabur" })
  await expect(own).toContainText("kubectl")
  await expect(own.getByRole("button")).toHaveCount(0)
  for (const name of ["Argo CD", "Grafana", "Headlamp"]) {
    await main.getByRole("button", { name, exact: true }).click()
    await page.getByRole("dialog", { name }).getByRole("button", { name: "Disconnect" }).click()
    const ask = page.getByRole("dialog", { name: `Disconnect ${name}?` })
    await expect(ask).toContainText(`${name} and its data stay.`)
    await ask.getByRole("button", { name: "Disconnect" }).click()
    await expect(main.getByRole("button", { name, exact: true })).toHaveCount(0)
    expect(await stored(page, name)).toBeUndefined()
  }
  await expect(main).toContainText("No apps connected yet")
})

test("a person who is no cluster administrator has no tab for it", async ({ page }) => {
  await page.route("**/api/v1/account/cluster-admin", (route) =>
    route.fulfill({ json: { allowed: false } }),
  )
  await page.goto("/members")
  const tabs = page.getByRole("main").getByRole("tablist")
  await expect(tabs.getByRole("tab", { name: "API tokens" })).toBeVisible()
  await expect(tabs.getByRole("tab", { name: "Connected apps" })).toHaveCount(0)
})
