import type { Page } from "@playwright/test"

import { expect, test } from "../fixtures"

async function open(page: Page) {
  await page.goto("/cluster/security")
  return page.getByRole("region", { name: "Block attacks" })
}

test("a blocked visitor is found with the reason and let through", async ({ page }) => {
  const asked: unknown[] = []
  await page.route("**/api/v1/cluster/components/crowdsec/allow", (route) => {
    asked.push(route.request().postDataJSON())
    return route.fulfill({ status: 204 })
  })
  const attacks = await open(page)
  await attacks.getByRole("searchbox", { name: "Search addresses or reasons" }).fill("198.51.100.7")
  await expect(attacks).toContainText("Tried many passwords (http-bf-wordpress_bf)")
  await attacks.getByRole("button", { name: "Unblock 198.51.100.7" }).click()
  const question = page.getByRole("dialog", { name: "Unblock 198.51.100.7" })
  await question.getByRole("textbox", { name: "Note" }).fill("Our office")
  await question.getByRole("button", { name: "Unblock", exact: true }).click()
  await expect(question).toBeHidden()
  await expect(attacks).toContainText("No blocked addresses match")
  await attacks.getByRole("button", { name: "Clear search" }).click()
  await expect(attacks).toContainText("203.0.113.24")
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
  const attacks = await open(page)
  await expect(attacks).toContainText("You don't have permission to do this.")
  await expect(attacks).not.toContainText("No address is blocked right now.")
})

test("it says on how many servers CrowdSec did not answer", async ({ page }) => {
  await page.route("**/api/v1/cluster/components/crowdsec/state", async (route) => {
    const response = await route.fetch()
    const reading = { state: "unknown", lines: 0, nodes: 13, answered: 12 }
    await route.fulfill({ response, json: { ...(await response.json()), reading } })
  })
  await expect(await open(page)).toContainText("CrowdSec answered on only 12 of 13 servers.")
})

test("unparsed logs warn about missed attacks", async ({ page }) => {
  await page.route("**/api/v1/cluster/components/crowdsec/state", async (route) => {
    const response = await route.fetch()
    const state = await response.json()
    state.reading = { ...state.reading, state: "notUnderstood", lines: 1450 }
    state.decisions.attacks = []
    await route.fulfill({ response, json: state })
  })
  const attacks = await open(page)
  await expect(attacks).toContainText("CrowdSec can't understand Traefik's access log")
  await expect(attacks).toContainText("CrowdSec read 1,450 lines and understood none")
  await expect(attacks).toContainText("Set the format of Traefik's access log to JSON.")
  await expect(attacks).not.toContainText("visits checked")
  await expect(attacks.getByRole("button", { name: "View component" })).toBeHidden()
  await expect(attacks.getByRole("link", { name: "How to change the log format" })).toHaveAttribute(
    "href",
    /cluster\/components\/#make-the-access-log-readable-for-crowdsec$/,
  )
  await attacks.getByText("Latest attacks").click()
  await expect(attacks).toContainText("New attacks may go unnoticed")
  await expect(attacks).not.toContainText("No attack has been seen.")
})

test("an address stays in the list when it could not be unblocked", async ({ page }) => {
  await page.route("**/api/v1/cluster/components/crowdsec/allow", (route) =>
    route.fulfill({ status: 503, body: "" }),
  )
  const attacks = await open(page)
  await attacks.getByRole("button", { name: "Unblock 203.0.113.24" }).click()
  const question = page.getByRole("dialog", { name: "Unblock 203.0.113.24" })
  await question.getByRole("button", { name: "Unblock", exact: true }).click()
  await expect(question.getByRole("alert")).toBeVisible()
  await page.keyboard.press("Escape")
  await expect(attacks).toContainText("203.0.113.24")
})
