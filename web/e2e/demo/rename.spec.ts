import type { Page } from "@playwright/test"

import { expect, test } from "../fixtures"

async function rename(page: Page, from: string, to: string) {
  const main = page.getByRole("main")
  await main.getByRole("button", { name: `Rename ${from}`, exact: true }).click()
  const field = main.getByRole("textbox", { name: "Display name" })
  await expect(field).toHaveValue(from)
  await field.fill(to)
  await field.press("Enter")
  await page.getByRole("dialog").getByRole("button", { name: "Save", exact: true }).click()
  await expect(field).toBeHidden()
}

for (const { what, path, name, title } of [
  { what: "a service", path: "services/Deployment/worker", name: "worker", title: "Night shift" },
  { what: "a database", path: "databases/postgresql/orders", name: "orders", title: "Order book" },
])
  test(`${what} is renamed from its header, and a cleared name returns to the default`, async ({
    page,
  }) => {
    await page.goto(`/projects/shop/${path}`)
    await rename(page, name, title)
    const heading = page.getByRole("heading", { level: 1 })
    await expect(heading).toHaveText(title)
    await expect(page.getByRole("link", { name: title })).toBeVisible()

    await page.keyboard.press("ControlOrMeta+k")
    await page.getByRole("combobox", { name: /^Jump to/ }).fill(title.toLowerCase())
    await expect(page.getByRole("option", { name: title }).first()).toBeVisible()
    await page.keyboard.press("Escape")

    await rename(page, title, "")
    await expect(heading).toHaveText(name)
  })

test("what Argo CD manages has no pencil, and its settings say where to change it", async ({
  page,
}) => {
  await page.route("**/api/v1/projects/shop/databases", async (route) => {
    const response = await route.fetch()
    const body = await response.json()
    const items = body.items.map((d: object) => ({ ...d, provenance: { tool: "Argo CD" } }))
    await route.fulfill({ response, json: { ...body, items } })
  })
  await page.goto("/projects/shop/databases/postgresql/orders?tab=settings")
  await expect(page.getByText("Managed by Argo CD: change it at its source")).toBeVisible()
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("orders")
  await expect(page.getByRole("button", { name: /^Rename/ })).toHaveCount(0)
  await expect(page.getByRole("region", { name: "Name" })).toContainText("orders")
  await expect(page.getByRole("textbox", { name: "Display name" })).toHaveCount(0)
})
