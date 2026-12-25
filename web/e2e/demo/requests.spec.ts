import type { Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"
import { drawn } from "./charts"
import { refusePath } from "./refuse"

const web = "/projects/shop/services/Deployment/web?tab=usage"
const card = (page: Page, name: string) => page.getByRole("region", { name, exact: true })

async function requests(page: Page, change: (body: Schemas.ServiceRequests) => object) {
  await page.route("**/services/deployment/web/requests*", async (route) => {
    const response = await route.fetch()
    const body = (await response.json()) as Schemas.ServiceRequests
    await route.fulfill({ response, json: { ...body, ...change(body) } })
  })
}

test("requests, errors and response time follow the range and hover with CPU", async ({ page }) => {
  await page.goto(web)
  await expect(card(page, "Requests")).toContainText("per minute on average")
  await expect(card(page, "Error rate")).toContainText("5xx responses")
  await expect(card(page, "Error rate")).toContainText("Restart")
  await expect(card(page, "Response time")).toContainText(
    "95% of requests finished within this time",
  )

  await drawn(page)
  await card(page, "CPU").getByLabel("CPU, last hour").hover()
  await expect(card(page, "Requests").getByText("Requests per minute")).toHaveCount(2)
  await expect(card(page, "Requests")).toContainText(/Oct 26, \d\d:\d\d/)

  await page.getByRole("button", { name: "7d" }).click()
  await expect(card(page, "Requests").getByLabel("Requests, last 7 days")).toBeVisible()
})

test("a missing component, a failed read, no requests and stopped counting each say so", async ({
  page,
}) => {
  const none = { points: { items: [] } }
  const reason = card(page, "Requests")
  await requests(page, () => ({ ...none, lastCounted: undefined }))
  await page.goto(web)
  await expect(reason.getByRole("button", { name: "Install Request metrics" })).toBeVisible()

  const error = { code: 502, reason: "BadGateway", message: "unknown function" }
  await requests(page, () => ({ points: { error } }))
  await page.reload()
  await expect(reason).toContainText("Couldn't read request statistics.")
  await expect(reason).toContainText("unknown function")

  await requests(page, () => none)
  await page.reload()
  await expect(reason).toContainText("No requests in the last hour.")
  await page.getByRole("button", { name: "7d" }).click()
  await expect(reason).toContainText("No requests in the last 7 days.")
  await expect(reason).toContainText(/ends at .*\d\d:\d\d\. Choose a shorter range/)

  await requests(page, (body) => ({
    lastCounted: new Date(Date.parse(body.end) - 20 * 60_000).toISOString(),
  }))
  await page.reload()
  await expect(page.getByRole("main")).toContainText("Requests haven't been counted since")
  await expect(card(page, "Error rate")).toBeVisible()
})

test("who may not see the components reads whom to ask, without a button", async ({ page }) => {
  await refusePath(page, "cluster/capabilities")
  const main = page.getByRole("main")
  const button = main.getByRole("button", { name: /Install|View component/ })
  await requests(page, () => ({ points: { items: [] }, lastCounted: undefined }))
  await page.goto(web)
  await expect(card(page, "Requests")).toContainText("No requests have been counted yet.")
  await expect(card(page, "Requests")).toContainText("Ask a cluster administrator")
  await expect(button).toHaveCount(0)

  await requests(page, (body) => ({
    lastCounted: new Date(Date.parse(body.end) - 20 * 60_000).toISOString(),
  }))
  await page.reload()
  await expect(main).toContainText(
    "another source and aren't affected. Ask a cluster administrator.",
  )
  await expect(button).toHaveCount(0)

  await page.route("**/services/deployment/web/metrics*", async (route) => {
    const response = await route.fetch()
    const error = { code: 404, reason: "NotFound", message: "not found" }
    await route.fulfill({ response, json: { ...(await response.json()), samples: { error } } })
  })
  await page.reload()
  await expect(card(page, "History")).toContainText("Ask a cluster administrator.")
  await expect(button).toHaveCount(0)
})
