// The plate of Zeabur's README cover (sets.ts): the YAML of a new service, at the plate's size.
// Render the cover in design-system afterwards (covers/README.md).
import { expect, test } from "./fixtures.ts"

test.use({ viewport: { width: 544, height: 544 } })

test("shot", async ({ page, shot }) => {
  await page.goto("/projects/shop/create/image", { waitUntil: "networkidle" })
  const fields = page.locator("main form input")
  await fields.first().fill("docker.io/nginxinc/nginx-unprivileged:1.30.5-alpine-slim")
  await fields.nth(2).fill("blog")
  await expect(page.locator('main form input[value$="example.com"]')).toBeVisible()
  await page.locator('main form button[type="submit"] + div button').first().click()
  await expect(page.locator('[data-slot="dialog-content"] figure').first()).toBeVisible()
  await shot({ fit: false })
})
