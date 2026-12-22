import { expect, test } from "../fixtures"

test("update a version and save a registry login from the service overview", async ({ page }) => {
  await page.goto("/projects/shop/services/Deployment/api")
  await page.getByRole("button", { name: "Update version", exact: true }).click()
  await expect(page).toHaveURL(/#images$/)
  const section = page.locator("#images")
  const tag = section.getByRole("textbox", { name: "Version tag" })
  const review = section.getByRole("button", { name: "Review image changes" })
  await expect(tag).toHaveValue("2.11.0")
  await tag.fill("2.12.0")
  const inspect = section.getByRole("button", { name: "Test access" })
  await inspect.click()
  await expect(section.getByText("The registry returned this image’s configuration.")).toBeVisible()
  const select = section.getByRole("combobox").first()
  await select.click()
  await page.getByRole("option", { name: "Add a registry login" }).click()
  await section.getByLabel("Username").fill("tester")
  await section.getByLabel("Password or token").fill("demo-password")
  await inspect.click()
  await expect(section.getByText("The registry returned this image’s configuration.")).toBeVisible()
  const response = page.waitForResponse("**/projects/shop/plan")
  await review.click()
  const plan = await response
  expect(plan.status()).toBe(200)
  const body = await plan.text()
  expect(body).toContain("ghcr.io/example/shop-api:2.12.0")
  expect(body).toContain("imagePullSecrets")
  const dialog = page.getByRole("dialog")
  await expect(dialog).toBeVisible()
  await expect(dialog).toContainText("Save a new login for ghcr.io")
  await expect(dialog).not.toContainText("demo-password")
  const apply = async () => {
    await dialog.getByRole("button", { name: /^Deploy / }).click({ timeout: 5000 })
    await expect(dialog).toBeHidden()
    await page.reload()
  }
  await apply()
  await expect(tag).toHaveValue("2.12.0")
  await section.getByRole("button", { name: "Change image", exact: true }).click()
  const reference = section.getByRole("textbox", { name: "Image", exact: true })
  await reference.fill("registry.example.com/team/api:3")
  // The saved GHCR login has no entry for this public registry.
  await inspect.click()
  await expect(section.getByText("The registry returned this image’s configuration.")).toBeVisible()
  await section.getByText("Advanced", { exact: true }).click()
  await section.getByRole("button", { name: /Remove api-registry-/ }).click()
  await reference.fill("ghcr.io/example/shop-api:2.11.0")
  const restore = page.waitForRequest("**/projects/shop/plan")
  await review.click()
  expect((await restore).postDataJSON().changes).toContainEqual(
    expect.objectContaining({
      op: "edit",
      yaml: expect.stringContaining('"imagePullSecrets":null'),
    }),
  )
  await apply()
  await expect(tag).toHaveValue("2.11.0")
  await select.click()
  await page
    .getByRole("option", { name: /api-registry-/ })
    .first()
    .click()
  await inspect.click()
  await expect(section.getByText("The registry returned this image’s configuration.")).toBeVisible()
})

test("a tag change keeps access untouched and switching hosts discards typed credentials", async ({
  page,
}) => {
  await page.goto("/projects/shop/services/Deployment/api?tab=settings#images")
  const section = page.locator("#images")
  await section.getByRole("textbox", { name: "Version tag" }).fill("2.12.1")
  const request = page.waitForRequest("**/projects/shop/plan")
  await section.getByRole("button", { name: "Review image changes" }).click()
  expect((await request).postDataJSON().changes).toEqual([
    {
      op: "image",
      image: "ghcr.io/example/shop-api:2.12.1",
      container: "api",
      workload: { kind: "Deployment", name: "api" },
    },
  ])
  await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click()
  await section.getByRole("button", { name: "Change image", exact: true }).click()
  await section.getByRole("combobox").first().click()
  await page.getByRole("option", { name: "Add a registry login" }).click()
  await section.getByLabel("Username").fill("tester")
  await section.getByLabel("Password or token").fill("demo-password")
  await section
    .getByRole("textbox", { name: "Image", exact: true })
    .fill("registry.example.com/team/api:3")
  await expect(section.getByText("Registry login for registry.example.com")).toBeVisible()
  await expect(section.getByLabel("Password or token")).toHaveCount(0)
  await section.getByRole("combobox").first().click()
  await page.getByRole("option", { name: "Add a registry login" }).click()
  await expect(section.getByLabel("Password or token")).toHaveValue("")
})
