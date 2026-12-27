import type { Page } from "@playwright/test"

import { expect, openMore, test } from "../fixtures"

async function rename(page: Page, from: string, to: string) {
  const main = page.getByRole("main")
  await (await openMore(page)).getByRole("menuitem", { name: "Rename" }).click()
  const field = main.getByRole("textbox", { name: "Display name" })
  await expect(field).toBeFocused()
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
  test(`${what} is renamed from its menu, and a cleared name returns to the default`, async ({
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

test("a name being typed in the settings stays while the database gets another one", async ({
  page,
}) => {
  await page.goto("/projects/shop/databases/postgresql/orders?tab=settings")
  const field = page
    .getByRole("region", { name: "Name and deletion" })
    .getByRole("textbox", { name: "Display name" })
  await field.fill("Half typed")
  await (await openMore(page)).getByRole("menuitem", { name: "Rename" }).click()
  const title = page.getByRole("textbox", { name: "Display name" }).first()
  await title.fill("Order book")
  await title.press("Enter")
  const save = page.getByRole("dialog").getByRole("button", { name: "Save", exact: true })
  await save.click()
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Order book")
  await expect(field).toHaveValue("Half typed")

  // Its own save ends the edit, so the field follows the database again.
  const review = page.getByRole("button", { name: "Review changes" })
  const apply = page.getByRole("dialog").getByRole("button", { name: "Apply", exact: true })
  await review.click()
  await apply.click()
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Half typed")
  await field.fill("")
  await review.click()
  await apply.click()
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("orders")
  await expect(field).toHaveValue("")
})

test("what Argo CD manages has no Rename, and its settings say where to change it", async ({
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
  const menu = await openMore(page)
  await expect(menu.getByRole("menuitem", { name: /^Refresh/ })).toBeVisible()
  await expect(menu.getByRole("menuitem", { name: "Rename" })).toHaveCount(0)
  await page.keyboard.press("Escape")
  await expect(page.getByRole("region", { name: "Name" })).toContainText("orders")
  await expect(page.getByRole("textbox", { name: "Display name" })).toHaveCount(0)
})
