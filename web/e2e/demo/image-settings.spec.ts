import type { Page } from "@playwright/test"

import { expect, openMore, test } from "../fixtures"

const api = "/projects/shop/services/Deployment/api"
const web = "/projects/shop/services/Deployment/web"
const readable = "This image can be read."

async function review(page: Page) {
  const response = page.waitForResponse("**/projects/shop/plan")
  await page
    .locator("[data-slot=draft-bar]")
    .getByRole("button", { name: "Details", exact: true })
    .click()
  const plan = await response
  expect(plan.status()).toBe(200)
  return { sent: plan.request().postDataJSON().changes, body: await plan.text() }
}

async function apply(page: Page) {
  const dialog = page.getByRole("dialog")
  await dialog.getByRole("button", { name: /^(Apply|Create)\b/ }).click()
  await expect(dialog).toBeHidden()
}

test("changing the web version clears /tmp without another confirmation", async ({ page }) => {
  await page.goto(`${web}?tab=settings#images`)
  const version = page.locator("#images").getByRole("textbox", { name: "Version" })
  await version.fill("9.0.1")
  const bar = page.locator("[data-slot=draft-bar]")
  await expect(bar).toContainText("Files in /tmp aren't kept.")
  const applied = page.waitForResponse("**/api/v1/projects/shop/apply")
  await bar.getByRole("button", { name: "Apply", exact: true }).click()
  expect((await applied).ok()).toBe(true)
  await expect(page.getByRole("dialog")).toHaveCount(0)
  await page.reload()
  await expect(version).toHaveValue("9.0.1")
})

test("type a new version and add a registry login, then remove it", async ({ page }) => {
  await page.goto(web)
  await (await openMore(page)).getByRole("menuitem", { name: "Update image" }).click()
  await expect(page).toHaveURL(/#images$/)
  await page.goto(`${api}?tab=settings#images`)
  const section = page.locator("#images")
  const image = section.getByRole("textbox", { name: "Image", exact: true })
  const version = section.getByRole("textbox", { name: "Version" })
  await expect(image).toHaveValue("ghcr.io/example/shop-api")
  await expect(version).toHaveValue("2.11.0")
  await version.fill("2.12.0")
  await expect(section.getByText(readable)).toBeVisible()

  await section.getByRole("button", { name: "Add login" }).click()
  const login = page.getByRole("dialog")
  await expect(login.getByLabel("Image registry address", { exact: true })).toHaveValue("ghcr.io")
  await login.getByLabel("Username").fill("tester")
  await login.getByLabel("Password").fill("demo-password")
  await login.getByRole("button", { name: "Add to changes" }).click()
  await expect(section.getByText(readable)).toBeVisible()
  const { sent } = await review(page)
  expect(sent.map((c: { op: string }) => c.op)).toEqual(["edit", "create", "image"])
  const dialog = page.getByRole("dialog")
  await expect(dialog).toContainText("api pulls its images with api-registry.")
  await expect(dialog).not.toContainText("demo-password")
  await apply(page)

  await page.reload()
  await expect(version).toHaveValue("2.12.0")
  await expect(section).toContainText("api-registry")

  await section.getByRole("button", { name: "Remove login" }).click()
  const off = await review(page)
  expect(off.sent).toHaveLength(1)
  expect(off.sent[0].yaml).toContain('"imagePullSecrets":null')
  await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click()
  await page.getByRole("button", { name: "Discard", exact: true }).click()
  await expect(section).toContainText("api-registry")
})

test("a new service offers a registry login that the project has", async ({ page }) => {
  await page.goto("/projects/shop/create/yaml")
  const editor = page.locator(".cm-content")
  await expect(editor).toContainText("kind: Deployment")
  await editor.click()
  await page.keyboard.press("ControlOrMeta+a")
  await page.keyboard.insertText(`apiVersion: v1
kind: Secret
metadata: {name: api-registry}
type: kubernetes.io/dockerconfigjson
stringData: {.dockerconfigjson: '{"auths": {"ghcr.io": {}}}'}
`)
  const applied = page.waitForResponse("**/projects/shop/apply")
  await page.getByRole("button", { name: "Create", exact: true }).click()
  expect((await applied).ok()).toBe(true)

  await page.goto("/projects/shop/create")
  await page.getByRole("button", { name: /^Docker image/ }).click()
  const form = page.getByRole("main")
  await form.getByRole("textbox", { name: "Image", exact: true }).fill("ghcr.io/example/jobs:1")
  await form.getByRole("button", { name: "More settings" }).click()
  await form.getByRole("textbox", { name: "Port" }).fill("3000")
  await form.getByRole("switch", { name: "Private image registry" }).click()
  await form.getByRole("combobox", { name: "Registry login" }).click()
  await page.getByRole("option", { name: "api-registry" }).click()
  const request = page.waitForRequest("**/projects/shop/plan")
  await form.getByRole("button", { name: "Deploy", exact: true }).click()
  const [created] = (await request).postDataJSON().changes
  expect(created).toMatchObject({
    op: "createImageService",
    pull: { type: "secret", name: "api-registry" },
  })
})
