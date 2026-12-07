import { expect, test } from "../fixtures"

// The scene `crashloop` (fixtures/scenes/crashloop): `web` rolled back to its first image, and
// `worker` exits at start.

test("a worker that exits at start needs attention", async ({ page }) => {
  await page.goto("/projects/crashloop")
  const attention = page.getByRole("region", { name: "Needs attention" })
  const worker = attention.getByRole("listitem").filter({
    has: page.getByRole("link", { name: "worker", exact: true }),
  })
  await expect(worker).toContainText("Keeps crashing")
  await expect(worker).toContainText("CrashLoopBackOff")
  await expect(attention.getByRole("link", { name: "web", exact: true })).toHaveCount(0)
})

test("a rolled-back service runs its first image again", async ({ page }) => {
  await page.goto("/projects/crashloop/services/Deployment/web?tab=deployments")
  const history = page.getByRole("region", { name: "Deployment history" })
  const current = history.getByRole("listitem").first()
  await expect(current).toContainText("Running")
  await expect(current).toContainText("nginx:1.27-alpine")
})
