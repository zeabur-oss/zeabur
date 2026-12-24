import { expect, test } from "../fixtures"

test("a service says what is wrong in its image, and which version fixes it", async ({ page }) => {
  await page.goto("/projects/shop/services/Deployment/web")
  const main = page.getByRole("main")
  // The report of the previous release does not count.
  await expect(main).toContainText("1 critical, 2 high, and 1 medium")
  await main
    .locator("div:has(> dt)", { hasText: "Vulnerabilities" })
    .getByRole("button", { name: "View" })
    .click()
  const drawer = page.getByRole("dialog", { name: "Known vulnerabilities in web" })
  await expect(drawer.getByRole("region", { name: "Secrets in the image" })).toContainText(
    "/app/.env",
  )
  const first = drawer
    .getByRole("region", { name: "Known vulnerabilities" })
    .getByRole("listitem")
    .first()
  await expect(first).toContainText("libcurl")
  await expect(first).toContainText("Version 8.3.0-r2, fixed in 8.4.0-r0")
  await expect(first.getByRole("link", { name: /CVE-2023-38545/ })).toHaveAttribute(
    "href",
    "https://avd.aquasec.com/nvd/cve-2023-38545",
  )
})

test("a scanned image without findings says so, and one never scanned says nothing", async ({
  page,
}) => {
  await page.goto("/projects/shop/services/Deployment/api")
  await expect(page.getByRole("main")).toContainText("None found")
  await page.goto("/projects/shop/services/Deployment/worker")
  await expect(page.getByRole("main")).toContainText("Image")
  await expect(page.getByText("Vulnerabilities", { exact: true })).toHaveCount(0)
})

test("a secret shows while the report of vulnerabilities is missing", async ({ page }) => {
  await page.route("**/services/*/web/vulnerabilities", async (route) => {
    const answer = await (await route.fetch()).json()
    delete answer.scannedAt
    await route.fulfill({ json: { ...answer, vulnerabilities: [] } })
  })
  await page.goto("/projects/shop/services/Deployment/web")
  const row = page.getByRole("main").locator("div:has(> dt)", { hasText: "Vulnerabilities" })
  await row.getByRole("button", { name: "View" }).click()
  const drawer = page.getByRole("dialog", { name: "Known vulnerabilities in web" })
  await expect(drawer).toContainText("/app/.env")
  await expect(drawer).not.toContainText("Last scan")
})
