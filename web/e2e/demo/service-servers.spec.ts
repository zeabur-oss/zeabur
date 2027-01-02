import type { Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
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
  await expect(drawer.getByText(/cores? and .* of memory free/).first()).toBeVisible()
  await drawer.getByRole("checkbox", { name: "All servers" }).click()
  await expect(drawer.getByText("Choose at least one server")).toBeVisible()
  await drawer.getByRole("checkbox", { name: "vps-3" }).click()
  await expect(drawer.getByText("Runs only on vps-3")).toBeVisible()
  await drawer.getByRole("button", { name: "View YAML" }).click()
  await expect(drawer.getByText("kubernetes.io/hostname")).toBeVisible()
  await drawer.getByRole("button", { name: "Add to changes" }).click()
  await expect(page.getByText("Runs only on vps-3")).toBeVisible()
  await page
    .locator("[data-slot=draft-bar]")
    .getByRole("button", { name: "Details", exact: true })
    .click()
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

test("a service whose data is on a server that is gone matches no server", async ({ page }) => {
  await page.route("**/servers/statefulsets.apps/db", async (route) => {
    const response = await route.fetch()
    const now = (await response.json()) as Schemas.ServiceServers
    const servers = now.servers.filter(({ name }) => name !== now.dataOn)
    await route.fulfill({ response, json: { ...now, servers } })
  })
  const drawer = await openDrawer(page, "/projects/shop/services/StatefulSet/db?tab=settings")
  await expect(drawer.getByText("No server matches now")).toBeVisible()
  await expect(drawer.getByText("Its data is only on vps-3's disk")).toBeVisible()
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

const orders = "/projects/shop/databases/postgresql/orders?tab=settings"

test("a database whose data is on one server stays there", async ({ page }) => {
  const drawer = await openDrawer(page, orders)
  await expect(drawer.getByText("Can run only on vps-1")).toBeVisible()
  await expect(drawer.getByRole("checkbox", { name: "vps-3" })).toBeDisabled()
  await expect(drawer.getByRole("button", { name: "Add to changes" })).toHaveCount(0)
})

test("a database's servers are reviewed with its other settings", async ({ page }) => {
  // On storage that every server reaches, no server has the data alone.
  await page.route("**/servers/clusters.postgresql.cnpg.io/orders", async (route) => {
    const response = await route.fetch()
    const { dataOn: _, ...anywhere } = (await response.json()) as Schemas.ServiceServers
    await route.fulfill({ response, json: anywhere })
  })
  const drawer = await openDrawer(page, orders)
  await drawer.getByRole("checkbox", { name: "All servers" }).click()
  await drawer.getByRole("checkbox", { name: "vps-3" }).click()
  await drawer.getByRole("button", { name: "Add to changes" }).click()
  await expect(page.getByText("Runs only on vps-3")).toBeVisible()
  await page.getByRole("textbox", { name: "Display name" }).fill("Order book")
  await page.getByRole("button", { name: "Details", exact: true }).click()
  const review = page.getByRole("dialog")
  await expect(review.getByText("orders will run only on vps-3.")).toBeVisible()
  await expect(
    review.getByText("it is unavailable for a short time while it restarts"),
  ).toBeVisible()
  await expect(review.getByText("Order book").first()).toBeVisible()
})
