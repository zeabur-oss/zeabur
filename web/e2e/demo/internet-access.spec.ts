import type { Page } from "@playwright/test"

import { expect, test } from "../fixtures"

const internet = (page: Page) => page.getByRole("region", { name: "From the internet" })

async function connection(page: Page, path: string) {
  await page.goto(path)
  await page.getByRole("button", { name: "See connection details" }).click()
  return internet(page)
}

test("a closed database opens to the addresses typed, after a review that names them", async ({
  page,
}) => {
  const group = await connection(page, "/projects/lab/databases/postgresql/pg")
  await expect(group).toContainText("Not open")
  await group.getByRole("button", { name: "Open to the internet" }).click()
  const form = page.getByRole("dialog", { name: "Connect to pg from the internet" })
  await expect(form.getByRole("note")).toContainText("Anyone can try to connect")
  await form.getByLabel("Allowed IP addresses").fill("not an address")
  await expect(form.getByRole("button", { name: "Open to the internet" })).toBeDisabled()
  await form.getByLabel("Allowed IP addresses").fill("198.51.100.7")
  await expect(form.getByRole("note")).toHaveCount(0)
  await form.getByRole("button", { name: "Open to the internet" }).click()
  await expect(form).toContainText("198.51.100.7")
  await expect(form).not.toContainText("Anyone on the internet")
})

test("a database opened to anyone is reviewed as open to anyone", async ({ page }) => {
  const group = await connection(page, "/projects/lab/databases/postgresql/pg")
  await group.getByRole("button", { name: "Open to the internet" }).click()
  const form = page.getByRole("dialog", { name: "Connect to pg from the internet" })
  await form.getByRole("button", { name: "Open to the internet" }).click()
  await expect(form.getByRole("list", { name: "Before you apply" })).toContainText(
    "its own password",
  )
  await expect(form).toContainText("Anyone on the internet")
})

test("an open database shows where to connect and who may", async ({ page }) => {
  const group = await connection(page, "/projects/lab/databases/mongodb/mongo")
  await expect(group).toContainText("198.51.100.5")
  await expect(group).toContainText("31017")
  await expect(group).toContainText("Any IP address")
  await expect(group).toContainText("A client already connected stays")
  await group.getByRole("button", { name: "Close", exact: true }).click()
  await expect(page.getByRole("dialog").last()).toContainText("27017")
})

test("open object storage has an endpoint for clients outside", async ({ page }) => {
  await page.goto("/projects/lab/object-storage/files")
  await expect(internet(page)).toContainText("http://203.0.113.10:8333")
  await expect(internet(page)).toContainText("198.51.100.7")
  await internet(page).getByRole("button", { name: "Edit" }).click()
  const form = page.getByRole("dialog", { name: "Connect to files from the internet" })
  await expect(form.getByLabel("Allowed IP addresses")).toHaveValue("198.51.100.7")
  await expect(form.getByRole("note")).toContainText("The connection isn't encrypted")
  await expect(form).toContainText("A client already connected stays")
})

test("open object storage that lost its access key can still be closed", async ({ page }) => {
  await page.route(/projects\/lab\/object-storage(\?.*)?$/, async (route) => {
    if (route.request().resourceType() === "document") return route.fallback()
    const response = await route.fetch()
    const body = await response.json()
    for (const store of body.items) {
      delete store.connection
      delete store.accessKey
      store.internet = { type: "refused", reason: "noPassword" }
    }
    await route.fulfill({ response, json: body })
  })
  await page.goto("/projects/lab/object-storage/files")
  await expect(internet(page)).toContainText("There's no access key")
  await expect(internet(page).getByRole("button", { name: "Edit" })).toHaveCount(0)
  await internet(page).getByRole("button", { name: "Close", exact: true }).click()
  await expect(page.getByRole("dialog").last()).toContainText("8333")
})
