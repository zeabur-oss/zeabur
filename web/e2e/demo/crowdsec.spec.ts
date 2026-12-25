import type { Page } from "@playwright/test"

import { expect, test } from "../fixtures"

async function open(page: Page) {
  await page.goto("/cluster/components")
  await page.getByRole("button", { name: "CrowdSec", exact: true }).click()
  return page.getByRole("dialog", { name: "CrowdSec" })
}

test("a blocked visitor is found with the reason and let through", async ({ page }) => {
  const asked: unknown[] = []
  await page.route("**/api/v1/cluster/components/crowdsec/allow", (route) => {
    asked.push(route.request().postDataJSON())
    return route.fulfill({ status: 204 })
  })
  const drawer = await open(page)
  await expect(drawer).toContainText("Attackers are blocked")
  await drawer.getByRole("searchbox", { name: "Search addresses or reasons" }).fill("198.51.100.7")
  await expect(drawer).toContainText("Tried many passwords (http-bf-wordpress_bf)")
  await drawer.getByRole("button", { name: "Unblock 198.51.100.7" }).click()
  const question = page.getByRole("dialog", { name: "Unblock 198.51.100.7" })
  await question.getByRole("textbox", { name: "Note" }).fill("Our office")
  await question.getByRole("button", { name: "Unblock", exact: true }).click()
  await expect(question).toBeHidden()
  await expect(drawer).toContainText("No blocked address matches.")
  expect(asked).toEqual([{ address: "198.51.100.7", comment: "Our office" }])
})

test("a person who may not run commands in CrowdSec sees that, not an empty list", async ({
  page,
}) => {
  await page.route("**/api/v1/cluster/components/crowdsec/state", (route) =>
    route.fulfill({
      status: 403,
      contentType: "application/problem+json",
      json: {
        type: "/problems/forbidden",
        title: "The cluster does not allow this",
        status: 403,
        kind: "forbidden",
        detail: "refused",
        fix: "",
        denied: { verb: "create", group: "", resource: "pods/exec", namespace: "crowdsec" },
      },
    }),
  )
  const drawer = await open(page)
  await expect(drawer.getByRole("region", { name: "Blocked now" })).toContainText(
    "You don't have permission to do this.",
  )
  await expect(drawer).not.toContainText("No address is blocked right now.")
})
