import { expect, test } from "../fixtures"

// The scene `crashloop` (fixtures/scenes/crashloop): `web` rolled back to its first image, and
// `worker` exits at start.

test("a worker that exits at start needs attention", async ({ page }) => {
  await page.goto("/projects/crashloop")
  const attention = page.getByRole("region", { name: "Needs attention" })
  const worker = attention.getByRole("listitem").filter({ hasText: "worker" })
  await expect(worker).toContainText("keeps crashing")
  await expect(worker.getByRole("link", { name: "View logs" })).toBeVisible()
  await expect(attention.getByRole("link", { name: "web", exact: true })).toHaveCount(0)
})

test("a rolled-back service runs its first image again", async ({ page }) => {
  await page.goto("/projects/crashloop/services/Deployment/web?tab=deployments")
  const history = page.getByRole("region", { name: "Deployments" })
  const current = history.getByRole("listitem").first()
  await expect(current).toContainText("in use")
  await expect(current).toContainText("1.27-alpine")
})
