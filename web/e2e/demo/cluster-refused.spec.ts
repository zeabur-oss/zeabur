import type { Page } from "@playwright/test"

import { expect, test } from "../fixtures"

/** Answers 403 to `path`, to the check of whether the page opens as well as to its read. */
const refuse = (page: Page, path: string) =>
  page.route(`**/api/v1/${path}`, (route) =>
    route.fulfill({
      status: 403,
      contentType: "application/problem+json",
      json: { title: "Forbidden", status: 403 },
    }),
  )

test("without the right to read the backups, the tab names it and the other tabs stay", async ({
  page,
}) => {
  await refuse(page, "cluster/backups")
  await page.goto("/cluster")
  await page.getByRole("tab", { name: "Backups" }).click()
  await page.getByRole("button", { name: "Details" }).click()
  await expect(page.getByRole("main")).toContainText("list deployments.apps")
  await expect(page.getByRole("button", { name: "Copy ClusterRole" })).toBeEnabled()
  await expect(page.getByRole("tab", { name: "Overview" })).toBeVisible()
})

test("without the right to read the components, the tab names it and the other tabs stay", async ({
  page,
}) => {
  await refuse(page, "cluster/capabilities")
  await page.goto("/cluster")
  await page.getByRole("tab", { name: "Components" }).click()
  await page.getByRole("button", { name: "Details" }).click()
  await expect(page.getByRole("main")).toContainText(
    "get/list customresourcedefinitions.apiextensions.k8s.io",
  )
  await expect(page.getByRole("button", { name: "Copy ClusterRole" })).toBeEnabled()
  await expect(page.getByRole("tab", { name: "Overview" })).toBeVisible()
})

/** Marks `resource` as refused in the answer to `path`, as the server does for one read of many. */
const refuseOne = (page: Page, path: string, resource: { kind: string; group?: string }) =>
  page.route(`**/api/v1/${path}`, async (route) => {
    if (route.request().method() !== "GET") return route.fallback()
    const response = await route.fetch()
    const answer = await response.json()
    const refusal = {
      status: "Failure",
      code: 403,
      reason: "Forbidden",
      message: `${resource.kind} is forbidden`,
      details: resource,
    }
    await route.fulfill({ response, json: { ...answer, errors: [refusal] } })
  })

test("Backups name the one read that is refused", async ({ page }) => {
  await refuseOne(page, "cluster/backups", { kind: "restores", group: "velero.io" })
  await page.goto("/cluster/backups")
  await expect(page.getByRole("main")).toContainText("Seeing restores.velero.io needs more rights.")
})

test("S3 destinations that may not be listed are not shown as none", async ({ page }) => {
  await refuseOne(page, "cluster/s3-destinations", { kind: "configmaps" })
  await page.goto("/cluster/backups")
  const destinations = page.getByRole("region", { name: "S3 destinations" })
  await expect(destinations).toContainText("Seeing ConfigMaps needs more rights.")
})
