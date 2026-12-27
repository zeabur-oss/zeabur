import type { ProjectNamespace } from "../../src/api/zeabur.ts"
import { expect, test } from "../fixtures.ts"
import { invite, member, signInAdmin } from "./members.ts"

// The cluster page's resource usage: an admin sees the test project and its services; a Viewer
// of one project may not list every pod, so the section says it needs more permissions.
// scripts/e2e-browser.sh sets, besides ZEABUR_E2E_URL:
//
//   ZEABUR_E2E_USAGE_ADMIN_LINK   an invitation for `e2e-usage-admin`, an admin account
//                                (`invite --admin`)
//   ZEABUR_E2E_NAMESPACE          a project with a running Deployment
//   ZEABUR_E2E_SERVICE            that Deployment (default talker)
//
// It deletes the user e2e-usage-viewer before each run, so Zeabur makes it anew.
const env = (name: string, fallback = "") => process.env[name] ?? fallback
const adminLink = env("ZEABUR_E2E_USAGE_ADMIN_LINK")
const project = env("ZEABUR_E2E_NAMESPACE")
const service = env("ZEABUR_E2E_SERVICE", "talker")
const zeabur = env("ZEABUR_E2E_URL")

test.beforeAll(() => {
  if (!adminLink) throw new Error("ZEABUR_E2E_USAGE_ADMIN_LINK is not set")
  if (!project) throw new Error("ZEABUR_E2E_NAMESPACE is not set")
})

test("an admin sees what the test project uses; a Viewer is told it needs more permissions", async ({
  page,
  browser,
}) => {
  test.setTimeout(240_000)

  await test.step("the admin signs in", async () => {
    await signInAdmin(page, adminLink)
  })

  await test.step("the admin sees the project and opens its services", async () => {
    const usage = page.getByRole("region", { name: "Project usage" })
    const namespace = (await (
      await page.request.get(`/api/v1/projects/${encodeURIComponent(project)}/namespace`)
    ).json()) as ProjectNamespace
    const name = namespace.displayName ?? project
    const row = usage.getByRole("listitem").filter({
      has: page.getByRole("link", { name, exact: true }),
    })
    await expect(row).toBeVisible({ timeout: 30_000 })
    await row.getByRole("button", { name: `Services of ${name}` }).click()
    const services = row.getByRole("list", { name: "Services" })
    await expect(services.getByRole("link").first()).toBeVisible({ timeout: 30_000 })
    // The list starts with the five services that use the most.
    const more = row.getByRole("button", { name: /^\d+ more$/ })
    if (await more.isVisible()) await more.click()
    await expect(services.getByRole("link", { name: service })).toBeVisible()
  })

  await test.step("a Viewer of the project sees that usage needs more permissions", async () => {
    const link = await invite(page, "e2e-usage-viewer", [{ project, role: "viewer" }])
    const viewer = await member(browser, link, "e2e-usage-viewer", zeabur)
    await viewer.goto("/cluster")
    const usage = viewer.getByRole("region", { name: "Project usage" })
    const refused = usage.getByText("Viewing what each namespace uses needs more permissions.")
    await expect(refused).toBeVisible({ timeout: 30_000 })
  })
})
