import type { Page } from "@playwright/test"

import { change } from "../api"
import { expect, test } from "../fixtures"

async function open(page: Page, service: string) {
  await page.goto(`/projects/shop/services/Deployment/${service}?tab=variables`)
  return page.getByRole("tabpanel", { name: "Variables" })
}

test("a variable is added in the list and applied after one review", async ({ page }) => {
  const panel = await open(page, "api")
  const name = `E2E_${Date.now()}`
  await panel.getByRole("button", { name: "Add variable" }).click()
  await panel.getByRole("textbox", { name: "Name", exact: true }).fill(name)
  await panel.getByRole("textbox", { name: `Value of ${name}` }).fill("300")
  await panel.getByRole("textbox", { name: `Value of ${name}` }).press("Enter")
  await expect(panel.getByRole("textbox")).toHaveCount(0)
  await expect(page.getByText(`Add ${name}`, { exact: true })).toBeVisible()
  await expect(page.getByText("stay online while replicas are replaced")).toBeVisible()

  await page
    .locator("[data-slot=draft-bar]")
    .getByRole("button", { name: "Details", exact: true })
    .click()
  const plan = page.getByRole("dialog", { name: "Save changes to api" })
  await plan.getByRole("button", { name: "Save variables", exact: true }).click()
  await expect(plan).toBeHidden()
  await expect(
    page.locator("[data-slot=draft-bar]").getByRole("button", { name: "Details", exact: true }),
  ).toBeHidden()
  await expect(panel.getByRole("listitem").filter({ hasText: name })).toContainText("300")
})

test("a removed variable comes back with Undo, and Discard drops every edit", async ({ page }) => {
  const panel = await open(page, "web")
  await panel.getByRole("button", { name: "Remove NODE_ENV" }).click()
  await panel.getByRole("button", { name: "Undo" }).click()
  await expect(
    page.locator("[data-slot=draft-bar]").getByRole("button", { name: "Details", exact: true }),
  ).toBeHidden()

  await panel.getByRole("button", { name: "Edit NODE_ENV" }).click()
  await panel.getByRole("textbox", { name: "Value of NODE_ENV" }).fill("staging")
  await page.getByRole("button", { name: "Discard", exact: true }).click()
  await expect(panel.getByRole("listitem").filter({ hasText: "NODE_ENV" })).toContainText(
    "production",
  )
})

test("an open quote keeps the text until it is closed", async ({ page }) => {
  const panel = await open(page, "web")
  await panel.getByText(".env", { exact: true }).click()
  const text = panel.getByRole("textbox", { name: "Variables as .env" })
  const unfinished = 'NODE_ENV="staging\nPORT="3000"'
  await text.fill(unfinished)
  const list = panel.getByText("List", { exact: true })
  for (const button of [list, panel.getByRole("button", { name: "Add variable" })]) {
    await button.click()
    await expect(text).toHaveValue(unfinished)
    await expect(text).toBeFocused()
    await expect(page.getByText("Line 1 is not NAME=value.")).toBeVisible()
  }
  await text.fill('NODE_ENV="staging"\nPORT=3000')
  await list.click()
  await expect(panel.getByRole("listitem").filter({ hasText: "PORT" })).toContainText("3000")
})

test("a secret's values show in the list and as .env only once they are asked for", async ({
  page,
}) => {
  const panel = await open(page, "worker")
  const row = panel.getByRole("listitem").filter({ hasText: "DATABASE_PASSWORD" })
  await expect(row).toContainText("••••••••")
  await panel.getByText(".env", { exact: true }).click()
  await expect(panel.getByText("DATABASE_PASSWORD=••••••••")).toBeVisible()
  await panel.getByRole("button", { name: "Show secret values" }).click()
  await expect(panel.getByText(/DATABASE_PASSWORD=[^•]/)).toBeVisible()
})

test("a new value for a secret's key is covered until it is shown", async ({ page }) => {
  const panel = await open(page, "worker")
  await panel.getByRole("button", { name: "Edit DATABASE_PASSWORD" }).click()
  const dialog = page.getByRole("dialog")
  const value = dialog.getByLabel("password", { exact: true })
  const show = dialog.getByRole("button", { name: "Show the value of password" })
  const hide = dialog.getByRole("button", { name: "Hide the value of password" })
  await expect(value).toHaveAttribute("type", "password")
  await expect(value).toHaveAttribute("autocomplete", "new-password")
  await expect(value).toHaveValue("")
  await expect(value).toHaveAttribute("placeholder", "••••••••")
  const typed = "typed-in-a-meeting"
  await value.pressSequentially(typed)
  await expect(value).toBeFocused()
  await expect(value).toHaveValue(typed)
  await show.click()
  const plain = dialog.getByRole("textbox", { name: "password", exact: true })
  await expect(plain).toHaveValue(typed)
  for (const edit of [typed, "first-secret-line\nsecond-secret-line"]) {
    await plain.fill(edit)
    await hide.click()
    await expect(value).toHaveAttribute("type", "password")
    await expect(value).toHaveValue(edit.includes("\n") ? "" : edit)
    for (const line of edit.split("\n")) {
      await expect(page.locator("body")).not.toContainText(line)
      const readable = page.locator('textarea, input:not([type="password"])')
      expect(
        await readable.evaluateAll(
          (fields, text) =>
            fields.some((field) => (field as HTMLInputElement).value.includes(text)),
          line,
        ),
      ).toBe(false)
    }
    await show.click()
    await expect(plain).toHaveValue(edit)
  }
})

test("pasting lines replaces the selection and keeps the whole edit until typing starts again", async ({
  page,
}) => {
  const panel = await open(page, "worker")
  await panel.getByRole("button", { name: "Edit DATABASE_PASSWORD" }).click()
  const dialog = page.getByRole("dialog")
  const value = dialog.getByLabel("password", { exact: true })
  await value.fill("before-after")
  await value.evaluate((field) => {
    ;(field as HTMLInputElement).setSelectionRange(6, 7)
    const clipboardData = new DataTransfer()
    clipboardData.setData("text/plain", "first\nsecond\n")
    field.dispatchEvent(
      new ClipboardEvent("paste", { clipboardData, bubbles: true, cancelable: true }),
    )
  })
  await expect(value).toBeFocused()
  await expect(value).toHaveValue("")
  await expect(value).toHaveAttribute("placeholder", "••••••••")
  const show = dialog.getByRole("button", { name: "Show the value of password" })
  await show.click()
  await expect(value).toHaveValue("beforefirst\nsecond\nafter")
  await dialog.getByRole("button", { name: "Hide the value of password" }).click()
  await value.pressSequentially("replacement")
  await show.click()
  await expect(value).toHaveValue("replacement")
})

/** The page's requests that answer with a Secret's values. */
function valueReads(page: Page) {
  const seen: string[] = []
  page.on("request", (request) => {
    const { pathname } = new URL(request.url())
    if (/\/secrets\/[^/]+/.test(pathname)) seen.push(pathname)
  })
  return seen
}

test("a variable moves into a secret by the names of the secret's keys alone", async ({ page }) => {
  const reads = valueReads(page)
  const panel = await open(page, "web")
  await panel.getByRole("button", { name: "Actions for NODE_ENV" }).click()
  await page.getByRole("menuitem", { name: "Move to a secret" }).click()
  const form = page.getByRole("dialog", { name: "Move NODE_ENV to a secret" })
  await form.getByRole("combobox", { name: "Secret" }).click()
  await page.getByRole("option", { name: "db-credentials" }).click()
  await form.getByRole("textbox", { name: "Key" }).fill("password")
  await form.getByRole("button", { name: "Move", exact: true }).click()
  await expect(form.getByRole("textbox", { name: "Key" })).toHaveAttribute("aria-invalid", "true")
  await form.getByRole("textbox", { name: "Key" }).fill("NODE_ENV")
  await form.getByRole("button", { name: "Move", exact: true }).click()
  await expect(form).toBeHidden()
  await expect(panel.getByRole("listitem").filter({ hasText: "NODE_ENV" })).toContainText(
    "db-credentials",
  )
  expect(reads).toEqual([])
})

test("one key of a secret is picked by its name alone", async ({ page }) => {
  const reads = valueReads(page)
  const panel = await open(page, "web")
  await panel.getByRole("button", { name: "More options" }).click()
  await page.getByRole("menuitem", { name: "Read a config file or secret" }).click()
  const form = page.getByRole("dialog", { name: "Read a config file or secret in web" })
  await form.getByRole("combobox", { name: "Config file or secret" }).click()
  await page.getByRole("option", { name: /^db-credentials/ }).click()
  await form.getByRole("radio", { name: /^One key/ }).click()
  await form.getByRole("combobox", { name: "Key", exact: true }).click()
  await page.getByRole("option", { name: "username" }).click()
  await expect(form.getByRole("textbox", { name: "Variable name" })).toHaveValue("username")
  const planned = page.waitForRequest("**/api/v1/projects/shop/plan")
  await form.getByRole("button", { name: "Save", exact: true }).click()
  expect((await planned).postData()).toContain('"username"')
  await expect(form).toBeHidden()
  expect(reads).toEqual([])
})

test("Disconnect keeps a password the draft reads", async ({ page }) => {
  await change(page, "getProject", ["shop"], (project) => {
    const container = project.services.find((s) => s.name === "api")?.containers[0]
    if (!container) return project
    const { origin } = container
    container.env.push(
      {
        origin,
        name: "PGPASSWORD",
        source: { kind: "Secret", name: "orders-app", key: "password" },
      },
      {
        origin,
        name: "PG_URL",
        source: { kind: "Literal" },
        value: "postgres://app:$(PGPASSWORD)@orders-rw",
      },
    )
    return project
  })
  const panel = await open(page, "api")
  await panel.getByRole("button", { name: "Add variable" }).click()
  await panel.getByRole("textbox", { name: "Name", exact: true }).fill("COPY")
  const value = panel.getByRole("textbox", { name: "Value of COPY" })
  await value.fill("$(PGPASSWORD)")
  await value.press("Enter")
  await panel.getByRole("button", { name: "Actions for PG_URL" }).click()
  const plan = page.waitForRequest("**/projects/shop/plan")
  await page.getByRole("menuitem", { name: "Disconnect" }).click()
  expect((await plan).postDataJSON().changes[0].changes).toEqual([{ op: "remove", name: "PG_URL" }])
})

test("an unrevealed import distinguishes unknown keys from an empty secret", async ({ page }) => {
  await page.route("**/api/v1/projects/shop", async (route) => {
    const response = await route.fetch()
    const project = await response.json()
    const api = project.services.find((s: { name: string }) => s.name === "api")
    api.containers[0].importedEnv = ["unread-values", "empty-values"].map((name, i) => ({
      source: { kind: "Secret", name },
      origin: { kind: "Deployment", name: "api", fieldPath: `envFrom[${i}]` },
      readOnly: false,
      keyCount: i === 0 ? undefined : 0,
    }))
    await route.fulfill({ response, json: project })
  })
  const panel = await open(page, "api")
  await expect(panel.locator("#vars-secret-unread-values")).toContainText(
    "Couldn't read the number of keys",
  )
  await expect(panel.locator("#vars-secret-empty-values")).toContainText("0 keys")
})
