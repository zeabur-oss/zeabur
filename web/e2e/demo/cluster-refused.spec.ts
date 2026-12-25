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
  // The overview has a "Details" button too.
  await expect(page.getByRole("main")).toContainText("needs more rights")
  await page.getByRole("button", { name: "Details", exact: true }).click()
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
  // The overview has a "Details" button too.
  await expect(page.getByRole("main")).toContainText("needs more rights")
  await page.getByRole("button", { name: "Details", exact: true }).click()
  await expect(page.getByRole("main")).toContainText(
    "get/list customresourcedefinitions.apiextensions.k8s.io",
  )
  await expect(page.getByRole("button", { name: "Copy ClusterRole" })).toBeEnabled()
  await expect(page.getByRole("tab", { name: "Overview" })).toBeVisible()
})

/** Puts a refusal in the place of `list` in the answer to `path`, as the server does. */
const unread = (page: Page, path: string, list: string, resource: string, group = "") =>
  page.route(`**/api/v1/${path}`, async (route) => {
    if (route.request().method() !== "GET") return route.fallback()
    const response = await route.fetch()
    const answer = await response.json()
    const error = {
      code: 403,
      reason: "Forbidden",
      message: `${resource} is forbidden`,
      details: { kind: resource, group },
      denied: { verb: "list", group, resource },
    }
    await route.fulfill({ response, json: { ...answer, [list]: { error } } })
  })

const VELERO = "velero.io"
for (const { open, path = open.slice(1), group = "", lists } of [
  {
    open: "/cluster/backups",
    group: VELERO,
    lists: {
      "Settings ": ["locations", "backupstoragelocations"],
      Settings: ["schedules", "schedules"],
      History: ["backups", "backups"],
      "History ": ["restores", "restores"],
    },
  },
  {
    open: "/cluster/backups",
    path: "cluster/s3-destinations",
    lists: { " Settings": ["destinations", "configmaps"] },
  },
  {
    open: "/members",
    group: "identity.zeabur.com",
    lists: { "Setup links": ["invitations", "invitations"] },
  },
  {
    open: "/members/tokens",
    path: "members",
    lists: { "API tokens": ["apiTokens", "serviceaccounts"] },
  },
])
  for (const [region, [list = "", resource = ""]] of Object.entries(lists))
    test(`${region.trim()}: unread ${resource} are not shown as none`, async ({ page }) => {
      await unread(page, path, list, resource, group)
      await page.goto(open)
      const section = page.getByRole("region", { name: region.trim(), exact: true })
      await expect(section).toContainText("needs more rights")
      await expect(section).not.toContainText(/\bno\b.*\byet\b/i)
      await section.getByRole("button", { name: "Details", exact: true }).click()
      await expect(section).toContainText(`list ${resource}${group && `.${group}`}`)
    })

for (const [list, resource, setup] of [
  ["locations", "backupstoragelocations", "Set a location"],
  ["schedules", "schedules", "Set a schedule"],
] as const)
  test(`what may not be read is not offered for setup: ${resource}`, async ({ page }) => {
    await unread(page, "cluster/backups", list, resource, VELERO)
    await page.goto("/cluster/backups")
    const settings = page.getByRole("region", { name: "Settings", exact: true })
    await expect(settings).toContainText("needs more rights")
    await expect(settings.getByRole("button", { name: setup })).toHaveCount(0)
  })
