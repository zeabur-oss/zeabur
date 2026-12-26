import type { WorkloadReleaseList } from "../../src/api/zeabur.ts"
import { expect, test } from "../fixtures"

test("a deployment is named by its change, and Compare lists the settings that differ", async ({
  page,
}) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=deployments")
  const rows = page.getByRole("region", { name: "Deployments" }).getByRole("listitem")
  await expect(rows.nth(0)).toContainText("Image updated")
  await expect(rows.nth(1)).toContainText("2 variables changed, Health check changed")
  await expect(rows.nth(2)).toContainText("First deployment")
  await expect(rows.nth(0)).toContainText("in use")
  await expect(rows.nth(0).getByRole("button")).toHaveCount(0)

  await rows.nth(2).getByRole("button", { name: "Compare" }).click()
  await expect(rows.nth(2).getByRole("row", { name: /^Variable NODE_ENV/ })).toContainText(
    "Not setproduction",
  )
  await expect(rows.nth(2).getByRole("row", { name: /^Image/ })).toContainText("1.4.1")
  await rows.nth(2).getByRole("button", { name: "View YAML diff" }).click()
  await expect(rows.nth(2)).toContainText("containerPort: 3000")

  await rows.nth(1).getByRole("button", { name: "Roll back to this version" }).click()
  await expect(page.getByRole("dialog", { name: "Roll back web to #2" })).toBeVisible()
})

test("nothing is compared while no release is known to run", async ({ page }) => {
  await page.route("**/services/deployment/web/releases", async (route) => {
    const response = await route.fetch()
    const list = (await response.json()) as WorkloadReleaseList
    const items = list.items.map((release) => ({ ...release, current: false, differences: [] }))
    await route.fulfill({ response, json: { ...list, items } })
  })
  await page.goto("/projects/shop/services/Deployment/web?tab=deployments")
  const rows = page.getByRole("region", { name: "Deployments" }).getByRole("listitem")
  await expect(rows.first().getByRole("button", { name: /^Roll back/ })).toBeVisible()
  await expect(rows.getByRole("button", { name: "Compare" })).toHaveCount(0)
})

test("choose a source from Build again and switch it in Settings", async ({ page }) => {
  const url = "/projects/analytics/services/Deployment/geoip"
  const project = async () => (await page.request.get("/api/v1/projects/analytics")).json()
  const source = async () =>
    (await project()).services.find((s: { name: string }) => s.name === "geoip").buildSources.geoip
      .build
  const dialog = page.getByRole("dialog", { name: "Choose the source of geoip" })
  await page.goto(url + "?tab=deployments")
  await expect(page.getByText("2 sources build this image")).toBeVisible()
  await page.goto(url + "?tab=settings")
  await page.getByRole("button", { name: "Choose source", exact: true }).click()
  await expect(dialog.getByRole("button", { name: "Use this source" })).toBeDisabled()
  await page.keyboard.press("Escape")
  await page.getByRole("button", { name: "Delete service" }).click()
  const review = page.getByRole("dialog")
  await expect(review.getByRole("checkbox", { name: /geoip-country/ })).not.toBeChecked()
  await expect(review.getByText("Pushes to the same image repository").first()).toBeVisible()
  await page.keyboard.press("Escape")
  await page.goto(url)
  await page.getByRole("button", { name: "Build again" }).click()
  const use = dialog.getByRole("button", { name: "Build from this source" })
  await expect(use).toBeDisabled()
  await dialog
    .getByText(/geoip-country/)
    .first()
    .click()
  await use.click()
  await expect.poll(source).toBe("geoip-country")
  const builds = await (await page.request.get("/api/v1/projects/analytics/builds")).json()
  expect(
    builds.builds.find((b: { name: string }) => b.name === "geoip-country").rebuildRequested,
  ).toBeTruthy()
  expect(
    builds.builds.find((b: { name: string }) => b.name === "geoip-city").rebuildRequested,
  ).toBeFalsy()
  await page.goto(url + "?tab=settings")
  await page.getByRole("button", { name: "Choose another source" }).click()
  await dialog
    .getByText(/geoip-city/)
    .first()
    .click()
  await dialog.getByRole("button", { name: "Use this source" }).click()
  await expect.poll(source).toBe("geoip-city")
  await page.goto(url)
  await page.getByRole("button", { name: "Build again" }).click()
  await expect(page.getByRole("dialog")).toContainText("geoip-city")
})
