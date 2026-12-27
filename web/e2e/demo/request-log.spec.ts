import type { Page, Response } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"
import { drawn } from "./charts"
import { refusePath } from "./refuse"

const web = "/projects/shop/services/Deployment/web"
const list = (page: Page) => page.getByRole("list", { name: "Requests" })
const rows = (page: Page) => list(page).getByRole("listitem")
const frame = (page: Page) => page.getByRole("tabpanel", { name: "Logs" })
const failed = (page: Page) => frame(page).getByRole("button", { name: "5xx" })

async function answer(page: Page, change: Pick<Schemas.ServiceRequestLog, "requests" | "counts">) {
  const body: Schemas.ServiceRequestLog = {
    id: "projects/shop/services/deployment/web/logs/requests",
    source: { service: "observability/victoria-logs:9428", via: "service-proxy" },
    start: "2026-10-26T08:00:00Z",
    end: "2026-10-26T09:00:00Z",
    limit: 100,
    truncated: false,
    ...change,
  }
  await page.route("**/services/deployment/web/logs/requests*", (route) =>
    route.fulfill({ json: body }),
  )
}

test("failed requests lead to the logs written during one, and back", async ({ page }) => {
  await page.goto(`${web}?tab=usage`)
  await page.getByRole("link", { name: "5xx responses" }).click()
  await expect(failed(page)).toHaveAttribute("aria-pressed", "true")
  await expect(rows(page).first()).toContainText("504")
  await expect(rows(page).filter({ hasText: "200" })).toHaveCount(0)

  await rows(page).first().getByRole("button").click()
  await expect(rows(page).first()).toContainText("504 Gateway Timeout")
  await rows(page).first().getByRole("link", { name: "View logs from that time" }).click()

  const lines = page.getByRole("log", { name: "Log lines" })
  await expect(lines).toContainText("checkout started")
  await expect(frame(page)).toContainText("Log lines from that time are highlighted")
  // The request ran for 30 seconds: 10 before it, 10 after it.
  const range = page.getByRole("combobox", { name: "Run", exact: true })
  const [from = 0, to = 0] = ((await range.textContent()) ?? "")
    .split(" to ")
    .map((clock) => Date.parse(`2026-10-26T${clock}Z`) / 1000)
  expect(to - from).toBeGreaterThanOrEqual(50)
  expect(to - from).toBeLessThanOrEqual(51)
  await page.reload()
  await expect(lines).toContainText("payments did not answer")

  await page.getByRole("link", { name: "Back to requests" }).click()
  await expect(failed(page)).toHaveAttribute("aria-pressed", "true")
  await expect(rows(page).first()).toContainText("504")
})

test("the logs around a request stay when no replica is left", async ({ page }) => {
  await page.route("**/api/v1/projects/shop", async (route) => {
    const response = await route.fetch()
    const body = (await response.json()) as Schemas.ProjectDocument
    for (const service of body.services) service.pods = []
    await route.fulfill({ response, json: body })
  })
  await page.goto(`${web}?tab=logs&source=requests&status=5xx`)
  await rows(page).first().getByRole("button").click()
  await rows(page).first().getByRole("link", { name: "View logs from that time" }).click()
  await expect(page.getByRole("log", { name: "Log lines" })).toContainText("checkout started")
})

test("a point of a chart opens the requests of its minute", async ({ page }) => {
  await page.goto(`${web}?tab=usage`)
  await drawn(page)
  const chart = page.getByRole("region", { name: "Requests", exact: true })
  await chart.getByLabel("Requests, last hour").hover()
  await expect(chart).toContainText("View these requests")
  await chart.getByLabel("Requests, last hour").click()
  await expect(page.getByRole("combobox", { name: "Time", exact: true })).toHaveText(
    /\d\d:\d\d to .*\d\d:\d\d$/,
  )
  await expect(rows(page).first()).toBeVisible()

  await page.goBack()
  await expect(chart).toBeVisible()
})

test("a method and part of a path are typed in one field", async ({ page }) => {
  await page.goto(`${web}?tab=logs`)
  await frame(page).getByRole("button", { name: "Requests", exact: true }).click()
  await expect(frame(page)).toContainText("Only requests that came through a domain")
  const search = page.getByRole("searchbox", { name: "Search method or path" })
  await search.fill("post ")
  await expect(search).toHaveJSProperty("placeholder", "")
  await expect(page).toHaveURL(/search=post/)
  await search.pressSequentially("/api/ch")
  await expect(rows(page).filter({ hasText: "/products" })).toHaveCount(0)
  await expect(rows(page).first()).toContainText("/api/checkout")

  await search.press("Escape")
  await expect(page).not.toHaveURL(/search=/)
  await expect(rows(page).filter({ hasText: "/products" }).first()).toBeVisible()

  await search.fill('" or KubernetesServiceNamespace:="lab')
  await expect(frame(page)).toContainText("No requests match")
  await page.getByRole("button", { name: "Clear filters" }).click()
  await expect(search).toHaveValue("")
  await expect(rows(page).first()).toBeVisible()
})

test("earlier requests are added below, up to the same time until a refresh", async ({ page }) => {
  const isList = (response: Response) => response.url().includes("/logs/requests?")
  const read = page.waitForResponse(isList)
  await page.goto(`${web}?tab=logs&source=requests`)
  const { start, end } = await (await read).json()
  await expect(frame(page)).toContainText("Latest 100 requests")

  const more = page.waitForResponse(isList)
  await page.getByRole("button", { name: "Load earlier requests" }).click()
  await expect(frame(page)).toContainText("Latest 200 requests")
  const asked = new URL((await more).url()).searchParams
  expect([asked.get("from"), asked.get("to")]).toEqual([start, end])

  const again = page.waitForResponse(isList)
  await frame(page).getByRole("button", { name: "Refresh" }).click()
  expect(new URL((await again).url()).searchParams.get("range")).toBe("1h")
  await expect(frame(page)).toContainText("Latest 200 requests")
})

test("what keeps the list empty is said, with what to do", async ({ page }) => {
  const open = `${web}?tab=logs&source=requests`
  const error = (code: number, reason: string, message: string) =>
    answer(page, { requests: { error: { code, reason, message } }, counts: undefined })

  await error(404, "NotInstalled", "the log store is not installed")
  await page.goto(open)
  await expect(page.getByRole("button", { name: "Install VictoriaLogs" })).toBeVisible()

  await error(403, "Forbidden", "you may not read this project's logs")
  await page.reload()
  await expect(frame(page)).toContainText("Reading this project's requests needs more permissions.")

  await error(502, "BadGateway", "connection refused")
  await page.reload()
  await expect(frame(page)).toContainText("The log store didn't respond")
  await expect(frame(page)).toContainText("connection refused")

  await answer(page, { requests: { items: [] } })
  await page.reload()
  await expect(frame(page)).toContainText("Requests aren't recorded on this cluster")
})

test("who may not see the components reads whom to ask for the log store", async ({ page }) => {
  await refusePath(page, "cluster/capabilities")
  await answer(page, { requests: { error: { code: 404, reason: "NotInstalled", message: "" } } })
  await page.goto(`${web}?tab=logs&source=requests`)
  await expect(frame(page)).toContainText("Ask a cluster administrator")
  await expect(frame(page).getByRole("button", { name: "Install VictoriaLogs" })).toHaveCount(0)
})
