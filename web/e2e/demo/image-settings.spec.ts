import type { Page } from "@playwright/test"

import { expect, test } from "../fixtures"

const api = "/projects/shop/services/Deployment/api"
const web = "/projects/shop/services/Deployment/web"
const readable = "Zeabur can read this image."

async function review(page: Page) {
  const response = page.waitForResponse("**/projects/shop/plan")
  await page.getByRole("button", { name: "Review changes" }).click()
  const plan = await response
  expect(plan.status()).toBe(200)
  return { sent: plan.request().postDataJSON().changes, body: await plan.text() }
}

async function apply(page: Page) {
  const dialog = page.getByRole("dialog")
  await dialog.getByRole("button", { name: /^Apply / }).click()
  await expect(dialog).toBeHidden()
}

test("type a new version over the tag and add a registry login, then turn it off", async ({
  page,
}) => {
  await page.goto(web)
  await page.getByRole("button", { name: "Update image", exact: true }).click()
  await expect(page).toHaveURL(/#images$/)
  await page.goto(`${api}?tab=settings#images`)
  const section = page.locator("#images")
  const image = section.getByRole("textbox", { name: "Image", exact: true })
  const registry = section.getByRole("switch", { name: "Private registry" })
  await expect(image).toHaveValue("ghcr.io/example/shop-api:2.11.0")
  await expect(registry).not.toBeChecked()

  await image.click()
  await expect
    .poll(() =>
      image.evaluate((input: HTMLInputElement) =>
        input.value.slice(input.selectionStart ?? 0, input.selectionEnd ?? 0),
      ),
    )
    .toBe("2.11.0")
  await page.keyboard.type("2.12.0")
  await expect(image).toHaveValue("ghcr.io/example/shop-api:2.12.0")
  await expect(section.getByText(readable)).toBeVisible()

  await registry.click()
  await expect(section.getByLabel("Registry", { exact: true })).toHaveValue("ghcr.io")
  await expect(page.getByRole("button", { name: "Review changes" })).toBeDisabled()
  await section.getByLabel("Username").fill("tester")
  await section.getByLabel("Password").fill("demo-password")
  await expect(section.getByText(readable)).toBeVisible()
  const { sent } = await review(page)
  expect(sent.map((c: { op: string }) => c.op)).toEqual(["edit", "create", "image"])
  const dialog = page.getByRole("dialog")
  await expect(dialog).toContainText("api pulls its images with api-registry.")
  await expect(dialog).not.toContainText("demo-password")
  await apply(page)

  await page.reload()
  await expect(image).toHaveValue("ghcr.io/example/shop-api:2.12.0")
  await expect(registry).toBeChecked()
  await expect(section.getByRole("combobox")).toContainText("api-registry")

  await registry.click()
  const off = await review(page)
  expect(off.sent).toHaveLength(1)
  expect(off.sent[0].yaml).toContain('"imagePullSecrets":null')
  await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click()
  await page.getByRole("button", { name: "Discard", exact: true }).click()
  await expect(registry).toBeChecked()

  // A new service offers the login saved above.
  await page.goto("/projects/shop")
  await page.getByRole("main").getByRole("link", { name: "Create service" }).click()
  await page.getByRole("button", { name: /^Docker image/ }).click()
  const drawer = page.getByRole("dialog")
  await drawer.getByRole("textbox", { name: "Image", exact: true }).fill("ghcr.io/example/jobs:1")
  await drawer.getByRole("button", { name: "More settings" }).click()
  await drawer.getByRole("switch", { name: "Private registry" }).click()
  await drawer.getByRole("combobox", { name: "Registry login" }).click()
  await page.getByRole("option", { name: "api-registry" }).click()
  const request = page.waitForRequest("**/projects/shop/plan")
  await drawer.getByRole("button", { name: "Review changes" }).click()
  const [created] = (await request).postDataJSON().changes
  expect(created).toMatchObject({ op: "createImageService", pullSecret: "api-registry" })
  expect(created.registry).toBeUndefined()
})
