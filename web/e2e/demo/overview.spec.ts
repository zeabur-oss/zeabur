import type { Page, Route } from "@playwright/test"

import { expect, test } from "../fixtures"

const service = (name: string, kind = "Deployment") => `/projects/shop/services/${kind}/${name}`
const status = (page: Page) => page.getByRole("region", { name: "Status" })
const recent = (page: Page) => page.getByRole("region", { name: "Recent history" })

/** Answers a read with what the demo says, changed. */
const change =
  <T>(edit: (body: T) => void) =>
  async (route: Route) => {
    if (route.request().method() !== "GET") return route.fallback()
    const response = await route.fetch()
    const body = (await response.json()) as T
    edit(body)
    await route.fulfill({ response, json: body })
  }

test("a healthy service says so and since when", async ({ page }) => {
  await page.goto(service("web"))
  await expect(status(page).getByRole("heading", { name: "Ready" })).toBeVisible()
  await expect(status(page)).toContainText(/Started .+ ago/)
})

test("a domain's problem is written once, with the domain", async ({ page }) => {
  await page.goto(service("api"))
  const panel = page.getByRole("tabpanel", { name: "Overview" })
  await expect(panel.getByText("api.shop.example.com has no DNS record.")).toHaveCount(1)
  await expect(status(page)).not.toContainText("DNS")
})

test("the last deployment is named by its change and leads to Deployments", async ({ page }) => {
  await page.goto(service("web"))
  const panel = page.getByRole("tabpanel", { name: "Overview" })
  const fact = panel.locator("dt", { hasText: "Last deployment" }).locator("..")
  await expect(fact).toContainText("Image updated")
  await expect(fact).toContainText("example/shop-web:1.4.2")
  await fact.getByRole("button", { name: /^Image updated/ }).click()
  await expect(page).toHaveURL(/tab=deployments/)
})

test("deployments, restarts, memory and CPU share one time axis", async ({ page }) => {
  await page.goto(service("web"))
  const history = recent(page)
  await expect(history.getByRole("button", { name: "7d" })).toHaveAttribute("aria-pressed", "true")
  await expect(history.getByRole("button", { name: /^Image updated/ })).toBeVisible()
  await expect(history.getByRole("img", { name: /^Memory over the last 7 days/ })).toBeVisible()
  await expect(history.getByRole("img", { name: /^CPU over the last 7 days/ })).toBeVisible()
  await history.getByRole("button", { name: "1h" }).click()
  await expect(history).toContainText("No deployments in the last hour")
})

test("a failing service gives the cause, the next step and its last log lines", async ({
  page,
}) => {
  await page.goto(service("worker"))
  await expect(status(page).getByRole("heading", { name: "Keeps crashing" })).toBeVisible()
  await expect(status(page)).toContainText("worker keeps crashing and restarting.")
  await expect(status(page).getByRole("link", { name: "Open logs" })).toBeVisible()
  const lines = page.getByRole("region", { name: "Last log lines" })
  await expect(lines).toContainText("panic: queue unavailable")
})

test("a history that could not be read does not look like nothing happened", async ({ page }) => {
  await page.route(/services\/deployment\/web\/metrics/i, (route) =>
    route.fulfill({ status: 500, json: { title: "Internal", status: 500 } }),
  )
  await page.route(/services\/deployment\/web\/releases/i, (route) =>
    route.fulfill({ status: 500, json: { title: "Internal", status: 500 } }),
  )
  await page.goto(service("web"))
  await expect(recent(page)).toContainText(
    "The history of restarts, memory and CPU could not be read.",
    { timeout: 30_000 },
  )
  await expect(recent(page)).toContainText("The deployments could not be read.")
  await expect(recent(page)).not.toContainText("No deployments or restarts yet")
})

test("a history that starts late says from when it is known", async ({ page }) => {
  await page.route(
    /services\/deployment\/web\/releases/i,
    change<{ knownSince?: string }>((list) => {
      list.knownSince = "2026-10-22T09:00:00Z"
    }),
  )
  await page.goto(service("web"))
  await expect(recent(page)).toContainText(/The cluster keeps deployments only from .*22.* on\./)
})

test("without a metrics store, memory and CPU are facts and the history is a list", async ({
  page,
}) => {
  await page.route(
    /services\/deployment\/worker\/metrics/i,
    change<{ samples: unknown }>((metrics) => {
      metrics.samples = { error: { code: 404, reason: "NotInstalled", message: "none" } }
    }),
  )
  await page.goto(service("worker"))
  const panel = page.getByRole("tabpanel", { name: "Overview" })
  await expect(panel.locator("dt", { hasText: "Memory" })).toBeVisible()
  await expect(recent(page).getByRole("listitem").first()).toContainText("restarted")
  await expect(recent(page).getByRole("button", { name: "7d" })).toHaveCount(0)
})

test("a scheduled job says when it ran and runs next, and can be paused or run", async ({
  page,
}) => {
  await page.goto(service("nightly-report", "CronJob"))
  await expect(status(page).getByRole("heading", { name: "Scheduled" })).toBeVisible()
  await expect(status(page).getByRole("button", { name: "Pause" })).toBeVisible()
  await expect(status(page).getByRole("button", { name: "Run now" })).toBeVisible()
  const panel = page.getByRole("tabpanel", { name: "Overview" })
  await expect(panel.locator("dt", { hasText: "Next run" }).locator("..")).toContainText("Oct 27")
  await expect(panel.locator("dt", { hasText: "Last run" }).locator("..")).toContainText(
    "Succeeded",
  )
  const runs = page.getByRole("region", { name: "Runs" })
  await expect(runs.getByRole("img", { name: /Failed/ })).toBeVisible()
})

test("a database shows its address, password, last backup and history", async ({ page }) => {
  await page.goto("/projects/shop/databases/postgresql/orders")
  const panel = page.getByRole("tabpanel", { name: "Overview" })
  const fact = (name: string) => panel.locator("dt", { hasText: name }).locator("..")
  await expect(fact("Private address")).toContainText("orders-rw.shop.svc")
  await expect(fact("Password").getByRole("button", { name: "Reveal" })).toBeVisible()
  await fact("Last backup").getByRole("button", { name: "Backups" }).click()
  await expect(page).toHaveURL(/tab=backups/)
  await page.goto("/projects/shop/databases/postgresql/orders")
  await expect(recent(page).getByRole("img", { name: /^Memory over/ })).toBeVisible()
})

interface Listed {
  services: {
    kind: string
    name: string
    status: { health: string; word: string }
    replicas?: { ready: number; desired: number }
    pods: unknown[]
  }[]
}

/** The project's answer, which its own page and the service's page both read. */
const asWeb = (page: Page, edit: (web: Listed["services"][number]) => void) =>
  page.route(
    /\/projects\/shop(\?.*)?$/,
    change<Listed>((body) => {
      const web = body.services?.find((s) => s.kind === "Deployment" && s.name === "web")
      if (web) edit(web)
    }),
  )

test("a service scaled to zero leads to its replica settings", async ({ page }) => {
  await asWeb(page, (web) => {
    web.status = { health: "idle", word: "scaledToZero" }
    web.replicas = { ready: 0, desired: 0 }
    web.pods = []
  })
  await page.goto(service("web"))
  await expect(status(page).getByRole("heading", { name: "Scaled to 0" })).toBeVisible()
  await status(page).getByRole("button", { name: "Replica settings" }).click()
  await expect(page).toHaveURL(/tab=settings.*#compute/)
})

test("an update on its way shows how far it is, under one headline", async ({ page }) => {
  await asWeb(page, (web) => {
    web.status = { health: "progress", word: "rollingOut" }
    web.replicas = { ready: 1, desired: 2 }
  })
  await page.route(
    /services\/deployment\/web\/rollout/i,
    change<Record<string, unknown>>((rollout) => {
      Object.assign(rollout, {
        status: "progressing",
        message: {
          key: "rollout.progressing",
          params: { name: "web", desired: "2", updated: "1" },
        },
        updated: 2,
        updatedReady: 1,
        old: 1,
      })
    }),
  )
  await page.goto(service("web"))
  const badge = page.locator("main header").first()
  const word = await status(page).getByRole("heading").textContent()
  await expect(badge).toContainText(word ?? "")
  await expect(status(page)).toContainText("1 of 2 new replicas ready")
  await expect(status(page).getByRole("img", { name: "1 of 2 new replicas ready" })).toBeVisible()
})
