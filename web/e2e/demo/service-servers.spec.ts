import type { Page } from "@playwright/test"

import { expect, test } from "../fixtures"

const web = "/projects/shop/services/Deployment/web?tab=settings"

/** vps-3 is reserved for chosen services, and no server is in maintenance. */
async function reserveOne(page: Page) {
  await page.route("**/servers/deployments.apps/web", async (route) => {
    const now = await (await route.fetch()).json()
    const servers = now.servers.map((server: { name: string }) => ({
      ...server,
      cordoned: false,
      reserved: server.name === "vps-3",
    }))
    await route.fulfill({ json: { ...now, servers } })
  })
}

const openDrawer = async (page: Page, path: string) => {
  await page.goto(path)
  await page.getByRole("button", { name: "Edit Where it runs" }).click()
  return page.getByRole("dialog")
}

test("one tick keeps a service on a reserved server, and the draft says what follows", async ({
  page,
}) => {
  await reserveOne(page)
  const drawer = await openDrawer(page, web)
  await expect(drawer.getByRole("checkbox", { name: "vps-3" })).not.toBeChecked()
  await drawer.getByRole("checkbox", { name: "All servers" }).click()
  await expect(drawer.getByText("Choose at least one server")).toBeVisible()
  await drawer.getByRole("checkbox", { name: "vps-3" }).click()
  await expect(drawer.getByText("Runs only on vps-3")).toBeVisible()
  await drawer.getByRole("button", { name: "View YAML" }).click()
  await expect(drawer.getByText("kubernetes.io/hostname")).toBeVisible()
  await drawer.getByRole("button", { name: "Add to changes" }).click()
  await expect(page.getByText("Runs only on vps-3")).toBeVisible()
  await page.getByRole("button", { name: "Review changes" }).click()
  await expect(page.getByRole("dialog").getByText("web will run only on vps-3.")).toBeVisible()
})

test("by label, the list shows which servers match", async ({ page }) => {
  const drawer = await openDrawer(page, web)
  await drawer.getByRole("button", { name: "Choose by label" }).click()
  await drawer.getByRole("button", { name: "disk=ssd" }).click()
  await expect(drawer.getByRole("checkbox", { name: "vps-3" })).toBeChecked()
  await expect(drawer.getByRole("checkbox", { name: "vps-1" })).not.toBeChecked()
  await expect(drawer.getByText("Labels don't match").first()).toBeVisible()
})

test("a service whose data is on one server stays there", async ({ page }) => {
  const drawer = await openDrawer(page, "/projects/shop/services/StatefulSet/db?tab=settings")
  await expect(drawer.getByText("Can run only on vps-3")).toBeVisible()
  await expect(drawer.getByRole("checkbox", { name: "vps-3" })).toBeChecked()
  const other = drawer.getByRole("checkbox", { name: "vps-1" })
  await expect(other).not.toBeChecked()
  await expect(other).toBeDisabled()
  await expect(drawer.getByText("Does not have this service's data").first()).toBeVisible()
  await expect(drawer.getByRole("button", { name: "Add to changes" })).toHaveCount(0)
})

test("a person who cannot view servers reads why there is no choice", async ({ page }) => {
  await page.route("**/servers/deployments.apps/web", (route) =>
    route.fulfill({ status: 403, json: { type: "/problems/forbidden", status: 403 } }),
  )
  await page.goto(web)
  await expect(
    page.getByText("You don't have permission to view servers, so you can't change this."),
  ).toBeVisible()
  await expect(page.getByRole("button", { name: "Edit Where it runs" })).toHaveCount(0)
})

test("a database reviews its servers at once", async ({ page }) => {
  const drawer = await openDrawer(page, "/projects/shop/databases/postgresql/orders?tab=settings")
  await drawer.getByRole("checkbox", { name: "All servers" }).click()
  await drawer.getByRole("checkbox", { name: "vps-3" }).click()
  await drawer.getByRole("button", { name: "Review changes" }).click()
  await expect(page.getByText("orders will run only on vps-3.")).toBeVisible()
  await expect(page.getByText("it is unavailable while it restarts")).toBeVisible()
})
