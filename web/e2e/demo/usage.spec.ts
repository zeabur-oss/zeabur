import type { Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"
import { drawn } from "./charts"

const web = "/projects/shop/services/Deployment/web?tab=usage"
const card = (page: Page, name: string) => page.getByRole("region", { name, exact: true })

/** Makes the store answer with `samples`. */
async function history(page: Page, samples: Schemas.ServiceMetrics["samples"]) {
  await page.route("**/services/deployment/web/metrics*", async (route) => {
    const response = await route.fetch()
    const body = (await response.json()) as Schemas.ServiceMetrics
    await route.fulfill({ response, json: { ...body, samples } })
  })
}

test("a chart carries the current value, the maximum and the restarts, and the charts hover together", async ({
  page,
}) => {
  await page.goto(web)
  const memory = card(page, "Memory")
  await expect(memory).toContainText("MiB")
  await expect(memory).toContainText("of max 512 MiB")
  await expect(memory).toContainText("max 256 MiB per replica")
  await expect(memory).toContainText("128 MiB reserved per replica")
  await expect(memory).toContainText("Restart")

  await page.getByRole("button", { name: "Total", exact: true }).click()
  await expect(page).toHaveURL(/split=total/)
  await expect(memory).toContainText("max 512 MiB")
  await expect(memory).not.toContainText("per replica")

  await drawn(page)
  const chart = card(page, "CPU").getByLabel("CPU, last hour")
  await chart.hover()
  await expect(card(page, "CPU").getByText("Total", { exact: true })).toHaveCount(2)
  await expect(memory.getByText("Total", { exact: true })).toHaveCount(2)
})

test("no store, a store that does not answer and an empty range each say so", async ({ page }) => {
  const reason = card(page, "History")
  await history(page, { error: { code: 404, reason: "NotFound", message: "not found" } })
  await page.goto(web)
  await expect(reason.getByRole("button", { name: "Install VictoriaMetrics" })).toBeVisible()
  await expect(reason.getByRole("link", { name: "Choose another store" })).toBeVisible()
  await expect(card(page, "Memory").getByRole("img", { name: /256 MiB reserved/ })).toBeVisible()

  await history(page, { error: { code: 503, reason: "", message: "no endpoints" } })
  await page.reload()
  await expect(reason).toContainText("The metrics store did not respond.")

  await history(page, { items: [] })
  await page.reload()
  await expect(reason).toContainText("No samples for web in the last hour.")
  await page.getByRole("button", { name: "7d" }).click()
  await expect(reason).toContainText("No samples for web in the last 7 days.")
})

test("a replica close to its memory maximum is named, with the way to change it", async ({
  page,
}) => {
  await page.route("**/projects/shop/usage", async (route) => {
    const response = await route.fetch()
    const body = (await response.json()) as Schemas.ProjectUsage
    if ("error" in body.pods) throw new Error("the demo has no live usage")
    const items = body.pods.items.map((p) =>
      p.pod === "web-7c9d8-abcde" ? { ...p, memoryBytes: 243 * 2 ** 20 } : p,
    )
    await route.fulfill({ response, json: { ...body, pods: { items } } })
  })
  await page.goto(web)
  const main = page.getByRole("main")
  await expect(main).toContainText("web-7c9d8-abcde uses 95% of its memory maximum.")
  await main.getByRole("link", { name: "Change the maximum" }).click()
  await expect(page).toHaveURL(/tab=settings.*#compute$/)
})

test("a database shows how full its disk is, and says when that cannot be read", async ({
  page,
}) => {
  const orders = "/projects/shop/databases/postgresql/orders"
  await page.goto(orders)
  const main = page.getByRole("main")
  await expect(main).toContainText("3.1 GiB of 5 GiB used on vps-1")
  await page.route("**/projects/shop/volumes", async (route) => {
    const response = await route.fetch()
    const body = (await response.json()) as Schemas.VolumeUsageList
    const error = { code: 503, reason: "", message: "no endpoints" }
    await route.fulfill({ response, json: { ...body, volumes: { error } } })
  })
  await page.goto(orders)
  await expect(main).toContainText("the metrics store did not respond")
  await expect(main).not.toContainText("of 5 GiB used")
})

test("each reason for missing usage has its own words and one next step", async ({ page }) => {
  await history(page, { error: { code: 404, reason: "NotFound", message: "not found" } })
  const answers = async (code: number) => {
    await page.route("**/projects/shop/usage", async (route) => {
      const response = await route.fetch()
      const body = (await response.json()) as Schemas.ProjectUsage
      const error = { code, reason: "", message: "not read" }
      await route.fulfill({ response, json: { ...body, pods: { error } } })
    })
  }
  const main = page.getByRole("main")
  await answers(404)
  await page.goto("/projects/shop/services/Deployment/web")
  await main.getByRole("button", { name: "Metrics Server is not installed" }).click()
  await expect(page).toHaveURL(/tab=usage/)
  await expect(main.getByRole("button", { name: "Install Metrics Server" })).toBeVisible()
  await expect(main).toContainText("256 MiB")
  await expect(card(page, "History")).toHaveCount(0)

  await answers(503)
  await page.reload()
  await expect(main).toContainText("Your services keep running.")
  await expect(main.getByRole("button", { name: "View component" })).toBeVisible()

  await answers(403)
  await page.reload()
  await expect(main).toContainText("Ask a cluster administrator.")
  await expect(main).not.toContainText("Metrics Server")
})
