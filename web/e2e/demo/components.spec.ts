import type { Page } from "@playwright/test"

import { expect, test } from "../fixtures"

const installed = (page: Page) =>
  page.getByRole("list", { name: "Installed" }).getByRole("listitem")

test("the installed components say what they do and how they are", async ({ page }) => {
  await page.goto("/cluster/components")
  await expect(installed(page).filter({ hasText: "Domain traffic" })).toContainText("Running")
  const certificates = installed(page).filter({ hasText: "Automatic HTTPS certificates" })
  await expect(certificates.getByRole("button", { name: "Update" })).toBeEnabled()
})

test("a component that is down comes first, with what stops working and its logs", async ({
  page,
}) => {
  await page.route("**/api/v1/cluster/components/health", (route) =>
    route.fulfill({
      json: {
        items: [
          {
            component: "traefik",
            down: {
              apiVersion: "apps/v1",
              kind: "Deployment",
              name: "traefik",
              namespace: "kube-system",
            },
          },
        ],
      },
    }),
  )
  await page.goto("/cluster/components")
  const first = installed(page).first()
  await expect(first).toContainText("Stopped working")
  await expect(first).toContainText("Sites can't be opened at their domains.")
  await first.getByRole("link", { name: "View logs" }).click()
  await expect(page).toHaveURL(/kube-system.*traefik.*logs/)
})

test("a search finds a component by what it does, and its details open from the row", async ({
  page,
}) => {
  await page.goto("/cluster/components")
  const search = page.getByRole("searchbox", { name: "Search by function or component name" })
  await search.fill("nothing like this")
  await expect(page.getByText("No component matches")).toBeVisible()
  await page.getByRole("button", { name: "Clear search" }).click()

  await search.fill("postgres")
  await page.getByRole("button", { name: "PostgreSQL databases" }).click()
  const details = page.getByRole("dialog", { name: "PostgreSQL databases" })
  await expect(details).toContainText("CloudNativePG")
  await details.getByRole("button", { name: "Install", exact: true }).click()
  await expect(page.getByRole("dialog", { name: /^Install .*CloudNativePG$/ })).toBeVisible()
})

test("without the catalog, the page says what still works", async ({ page }) => {
  await page.route("**/api/v1/cluster/capabilities", async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), items: [] } })
  })
  await page.route("**/api/v1/cluster/catalog", async (route) => {
    const response = await route.fetch()
    const { version: _, ...rest } = await response.json()
    await route.fulfill({ response, json: { ...rest, error: "connection refused" } })
  })
  await page.goto("/cluster/components")
  await expect(page.getByText("Couldn't download the component catalog")).toBeVisible()
  await expect(page.getByRole("button", { name: "Try again" })).toBeEnabled()
})
