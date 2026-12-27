import type { Page } from "@playwright/test"

import type { MembersView } from "../../src/api/zeabur.ts"
import { expect, test } from "../fixtures"

/** The token as the server has it; undefined when there is none. */
async function stored(page: Page, name: string) {
  const { apiTokens } = (await (await page.request.get("/api/v1/members")).json()) as MembersView
  if ("error" in apiTokens) throw new Error(JSON.stringify(apiTokens.error))
  return apiTokens.items.find((token) => token.name === name)
}

test.beforeEach(async ({ page }) => {
  // The demo's time: later, every token in it has expired.
  await page.clock.setFixedTime(new Date("2026-10-26T09:00:00Z"))
  await page.goto("/members/tokens")
})

test("an expired token is renewed from its row, and its kubeconfig takes the address", async ({
  page,
}) => {
  await page.getByRole("button", { name: "Issue a new token for grafana" }).click()
  const token = page.getByRole("dialog", { name: "grafana" })
  await expect(token).toContainText("Programs that use this token can't connect")
  await token.getByRole("button", { name: "Issue new token" }).click()
  await expect(token).toContainText("Issues a new token for grafana")
  await token.getByRole("button", { name: "Issue new token" }).click()

  const shown = page.getByRole("dialog", { name: "Token for grafana" })
  const address = shown.getByRole("textbox", { name: "Kubernetes API address" })
  await shown.getByRole("button", { name: "Copy kubeconfig" }).click()
  await expect(shown).toContainText("Enter the address first")
  await expect(address).toBeFocused()
  await address.fill("https://k8s.example:6443")
  await expect(shown.getByLabel("kubeconfig")).toContainText("https://k8s.example:6443")
  const saved = page.waitForEvent("download")
  await shown.getByRole("button", { name: "Download file" }).click()
  expect((await saved).suggestedFilename()).toBe("grafana.yaml")
  await shown.getByRole("button", { name: "Done" }).click()
  await expect(shown).toHaveCount(0)
})

test("a token needs a project, and is not lost by closing before it is copied", async ({
  page,
}) => {
  await page.getByRole("button", { name: "Create token" }).click()
  const form = page.getByRole("dialog", { name: "Create an API token" })
  await form.getByRole("textbox", { name: "Name" }).fill("deploy-blog")
  await form.getByRole("button", { name: "Review changes" }).click()
  await expect(form.getByRole("alert")).toHaveText("Choose a role in at least one project.")
  await form.getByRole("combobox", { name: "Role in blog" }).click()
  await page.getByRole("option", { name: "Viewer" }).click()
  await form.getByRole("button", { name: "Review changes" }).click()
  await form.getByRole("button", { name: "Create token" }).click()

  const shown = page.getByRole("dialog", { name: "Token for deploy-blog" })
  await shown.getByRole("button", { name: "Close", exact: true }).click()
  await expect(shown).toContainText("You haven't copied the token yet")
  await page.keyboard.press("Escape")
  await expect(shown).toBeVisible()
  await shown.getByRole("button", { name: "Close anyway" }).click()
  await expect(page.getByRole("button", { name: "deploy-blog" })).toBeVisible()
})

test("taking a project from a token says what its programs lose", async ({ page }) => {
  await page.getByRole("button", { name: "backup-bot" }).click()
  const token = page.getByRole("dialog", { name: "backup-bot" })
  await token.getByRole("combobox", { name: "Role in billing" }).click()
  await page.getByRole("option", { name: "No access" }).click()
  await token.getByRole("button", { name: "Review changes" }).click()
  await expect(token).toContainText("backup-bot loses access to billing now")
  await token.getByRole("button", { name: "Save access" }).click()
  await expect(token).toHaveCount(0)
  expect((await stored(page, "backup-bot"))?.projects).toEqual([])
})

test("a deleted token is gone", async ({ page }) => {
  await page.getByRole("button", { name: "backup-bot" }).click()
  await page
    .getByRole("dialog", { name: "backup-bot" })
    .getByRole("button", { name: "Delete token" })
    .click()
  await page
    .getByRole("dialog", { name: "Delete backup-bot" })
    .getByRole("button", { name: "Delete token" })
    .click()
  await expect(page.getByRole("main").getByRole("button", { name: "backup-bot" })).toHaveCount(0)
  expect(await stored(page, "backup-bot")).toBeUndefined()
})

test("the tokens open for a person who may not read the members", async ({ page }) => {
  const response = await page.request.get("/api/v1/members")
  const error = {
    code: 403,
    reason: "Forbidden",
    message: "users is forbidden",
    denied: { verb: "list", group: "identity.zeabur.com", resource: "users" },
  }
  const body = await response.json()
  await page.route("**/api/v1/members", (route) =>
    route.fulfill({ response, json: { ...body, items: { error }, invitations: { error } } }),
  )
  await page.goto("/members")
  const main = page.getByRole("main")
  await expect(main.getByRole("region", { name: "Members" })).toContainText(
    "needs more permissions",
  )
  await main.getByRole("tab", { name: "API tokens" }).click()
  await expect(main.getByRole("button", { name: "backup-bot" })).toBeVisible()
})

test("rights given outside Zeabur are told apart in the token's drawer", async ({ page }) => {
  await page.goto("/members/tokens")
  await page.getByRole("button", { name: "grafana", exact: true }).click()
  const rights = page
    .getByRole("dialog")
    .getByRole("region", { name: "Permissions that differ from the roles" })
  // Its other projects agree with their roles, so nothing is said about them.
  await expect(rights.getByRole("listitem")).toHaveText([
    "Can also read secret values in payments, granted outside Zeabur OSS.RoleBinding grafana-secrets",
  ])
})
