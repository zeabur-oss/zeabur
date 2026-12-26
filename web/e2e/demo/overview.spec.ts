import type { Page, Route } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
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
  await expect(status(page).getByRole("heading", { name: "Running" })).toBeVisible()
  await expect(status(page)).toContainText(/Started .+ ago/)
})

test("a domain's problem is written once, with the domain", async ({ page }) => {
  await page.goto(service("api"))
  const panel = page.getByRole("tabpanel", { name: "Overview" })
  await expect(panel.getByText("No DNS record found")).toHaveCount(1)
  await expect(status(page)).not.toContainText("DNS")
  await panel.getByRole("button", { name: /^No DNS record found/ }).click()
  await expect(page).toHaveURL(/tab=networking/)
  // Its maintenance page is on, but no visitor gets that far.
  await expect(status(page).getByRole("heading", { name: "No DNS record found" })).toBeVisible()
  await page.getByRole("button", { name: "Why and what to do api.shop.example.com" }).click()
  const why = page.getByRole("dialog", { name: "api.shop.example.com has no DNS record." })
  await why.getByRole("button", { name: /^Show connection checks/ }).click()
  await expect(why.getByRole("list", { name: "Connection checks" })).toBeVisible()
})

test("the last deployment is named by its change and leads to Deployments", async ({ page }) => {
  await page.goto(service("web"))
  const panel = page.getByRole("tabpanel", { name: "Overview" })
  const fact = panel.locator("dt", { hasText: "Last deployment" }).locator("..")
  await expect(fact).toContainText("Image updated")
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
  await expect(status(page)).toContainText("No cause found yet.")
  await expect(status(page).getByRole("button", { name: "View logs" })).toBeVisible()
  const lines = page.getByRole("region", { name: "Latest logs" })
  await expect(lines).toContainText("panic: queue unavailable")
})

test("the evidence of a cause opens beside the page", async ({ page }) => {
  await page.goto(service("worker"))
  await expect(status(page)).not.toContainText("Evidence")
  await status(page).getByRole("button", { name: "See the diagnosis" }).click()
  const drawer = page.getByRole("dialog", { name: "Diagnosis" })
  await expect(drawer).toContainText("worker keeps crashing and restarting.")
  await expect(drawer).toContainText("What to do")
  await expect(drawer.getByRole("button", { name: /Evidence/ })).toBeVisible()
  await expect(drawer.getByRole("button", { name: "Raw error" })).toBeVisible()
  await expect(drawer.getByRole("button", { name: "Copy diagnosis" })).toBeVisible()
  await expect(drawer.getByRole("button", { name: "Terminal" })).toBeVisible()
})

test("wherever the diagnosis is copied, the page then says that logs came with it", async ({
  page,
}) => {
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"])
  await page.route(
    "**/api/v1/projects/shop",
    change<Schemas.ProjectDocument>((body) => {
      for (const s of body.services)
        for (const d of s.diagnoses ?? []) {
          d.causeUnknown = false
          d.fault.fixer = "clusterAdmin"
        }
    }),
  )
  const copied = page.getByText(/^Diagnosis copied\. Logs are copied as they are/)
  const drawer = page.getByRole("dialog", { name: "worker keeps crashing and restarting." })
  const more = page.locator("main header").first().getByRole("button", { name: "More" })

  await page.goto(service("worker"))
  await status(page).getByRole("button", { name: "Copy diagnosis" }).click()
  await expect(copied).toBeVisible()
  expect(await page.evaluate(() => navigator.clipboard.readText())).toContain(
    "## Previous run logs",
  )

  await page.goto(service("worker"))
  await status(page).getByRole("button", { name: "Why and what to do" }).click()
  await drawer.getByRole("button", { name: "Copy diagnosis" }).click()
  await expect(copied).toBeVisible()

  await page.goto(service("worker"))
  await more.click()
  await page.getByRole("menuitem", { name: "Copy diagnosis" }).click()
  await expect(copied).toBeVisible()
})

test("a failure without a known cause shows the change before it and offers to undo it", async ({
  page,
}) => {
  await page.goto("/projects/lab/services/Deployment/crasher")
  await expect(status(page)).toContainText("No cause found yet.")
  await expect(status(page).getByRole("button", { name: "Roll back" })).toBeVisible()
  await status(page)
    .getByRole("button", { name: /^Image updated \d+ minutes before this started$/ })
    .click()
  const drawer = page.getByRole("dialog", { name: "Diagnosis" })
  const changes = drawer.getByRole("region", { name: "Changes before this started" })
  await expect(changes).toContainText("3.1.4 → 3.2.0")
  await expect(changes).toContainText("Config file crasher-config changed")
  const checks = drawer.getByRole("region", { name: "What was checked" })
  await expect(checks).toContainText("Nothing was logged before it stopped (exit code 2).")
  await expect(checks).toContainText("vps-1 is ready")
  await expect(drawer.getByRole("button", { name: "Copy diagnosis" })).toBeVisible()
})

test("Overview says the state on its card only, and other tabs in the header", async ({ page }) => {
  const header = page.locator("main header").first()
  for (const path of [service("web"), "/projects/shop/databases/postgresql/orders"]) {
    await page.goto(path)
    const word = (await status(page).getByRole("heading").textContent()) ?? ""
    expect(word).not.toBe("")
    await expect(header).not.toContainText(word)
    await page.getByRole("tab", { name: "Logs" }).click()
    await expect(header).toContainText(word)
  }
})

test("the menu says how old the page is and reads it again", async ({ page }) => {
  await page.goto(service("web"))
  await page.locator("main header").first().getByRole("button", { name: "More" }).click()
  const refresh = page.getByRole("menuitem", { name: /^Refresh/ })
  await expect(refresh).toContainText("Updated just now")
  const asked = page.waitForResponse(/\/projects\/shop$/)
  await refresh.click()
  await asked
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
    "Couldn't read the history of restarts, memory, and CPU.",
    { timeout: 30_000 },
  )
  await expect(recent(page)).toContainText("Couldn't read the deployment history.")
  await expect(recent(page)).not.toContainText("No deployments or restarts yet")
})

test("deployments still being read do not look like none", async ({ page }) => {
  await page.route(/services\/deployment\/web\/releases/i, () => {})
  await page.goto(service("web"))
  await expect(recent(page).getByRole("img", { name: /^Memory over/ })).toBeVisible()
  await expect(recent(page)).toContainText("Loading…")
  await expect(recent(page)).not.toContainText("No deployments")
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
  await expect(status(page).getByRole("button", { name: "Pause schedule" })).toBeVisible()
  await expect(status(page).getByRole("button", { name: "Run now" })).toBeVisible()
  const panel = page.getByRole("tabpanel", { name: "Overview" })
  await expect(panel.locator("dt", { hasText: "Next run" }).locator("..")).toContainText(
    /Tomorrow|Oct|\d+\/\d+/,
  )
  await expect(panel.locator("dt", { hasText: "Last run" }).locator("..")).toContainText(
    "succeeded",
  )
  const last = page.getByRole("region", { name: /^Last \d+ runs$/ })
  await expect(last.getByLabel(/, failed/)).toBeVisible()
  await expect(last.getByRole("link", { name: "Logs of" })).toHaveCount(0)
  await last.getByRole("button", { name: "See all" }).click()
  await expect(page).toHaveURL(/tab=deployments/)
  await expect(page.getByRole("region", { name: "Runs" }).getByText("Failed")).toBeVisible()
})

test("a database shows its address, password, last backup and history", async ({ page }) => {
  await page.goto("/projects/shop/databases/postgresql/orders")
  const panel = page.getByRole("tabpanel", { name: "Overview" })
  const fact = (name: string) => panel.locator("dt", { hasText: name }).locator("..")
  await expect(fact("Private address")).toContainText("orders-rw.shop.svc")
  await expect(fact("Password").getByRole("button", { name: "Reveal" })).toBeVisible()
  await fact("Backups").getByRole("button").click()
  await expect(page).toHaveURL(/tab=backups/)
  await page.goto("/projects/shop/databases/postgresql/orders")
  await expect(recent(page).getByRole("img", { name: /^Memory over/ })).toBeVisible()
})

test("a database whose disk is nearly full says so, and what to do", async ({ page }) => {
  await page.route(
    "**/projects/shop/volumes",
    change<Schemas.VolumeUsageList>((list) => {
      const items = "items" in list.volumes ? list.volumes.items : []
      for (const volume of items ?? []) {
        volume.availableBytes = volume.capacityBytes / 25
        volume.health = "fail"
      }
    }),
  )
  await page.goto("/projects/shop/databases/postgresql/orders")
  const disk = page.getByRole("tabpanel").locator("dt", { hasText: "Space" }).locator("..")
  // The size it asks for is no limit there, so the disk of the server is what fills.
  await expect(disk).toContainText("The disk of vps-1 is")
  await disk.getByRole("button", { name: /used/ }).click()
  await expect(page).toHaveURL(/tab=settings/)
})

test("Connection has the services that use a database and what a client needs", async ({
  page,
}) => {
  await page.goto("/projects/lab/databases/postgresql/pg")
  await status(page).getByRole("button", { name: "See connection details" }).click()
  await expect(page).toHaveURL(/tab=connection/)
  const used = page.getByRole("region", { name: "Services that use it" })
  await expect(used.getByRole("button", { name: "Connect to a service" })).toBeVisible()
  const details = page.getByRole("region", { name: "Connection details" })
  for (const name of ["Connection string", "Host", "Port", "Database", "Username", "Password"])
    await expect(details.locator("dt", { hasText: name }).first()).toBeVisible()

  // One reveal shows the password in both places it is in.
  const row = (name: string) => details.locator("dt", { hasText: name }).locator("..")
  await expect(row("Connection string")).toContainText("••••")
  await details.getByRole("button", { name: "Reveal Password" }).click()
  await expect(row("Password")).toContainText("k7mQ/2vX")
  await expect(row("Connection string")).toContainText("k7mQ%2F2vX")

  await details.getByRole("button", { name: "Your computer" }).click()
  await expect(details).toContainText("kubectl -n lab port-forward svc/pg-rw")
  await expect(details).toContainText("127.0.0.1")
})

test("events are a view of a database's Logs", async ({ page }) => {
  await page.goto("/projects/shop/databases/postgresql/orders?tab=logs")
  const views = page.getByRole("group", { name: "Show", exact: true })
  await views.getByRole("button", { name: "Events" }).click()
  await expect(page).toHaveURL(/tab=logs&source=events/)
  await expect(page.getByRole("region", { name: "Events" })).toBeVisible()
  await views.getByRole("button", { name: "Logs" }).click()
  await expect(page).not.toHaveURL(/source=/)
})

test("several settings of a database are reviewed together", async ({ page }) => {
  await page.goto("/projects/shop/databases/postgresql/orders?tab=settings")
  const main = page.getByRole("main")
  await main.getByRole("textbox", { name: "Display name" }).fill("Order book")
  await main.getByRole("textbox", { name: "Maximum memory" }).fill("1")
  const review = main.getByRole("button", { name: "Review changes" })
  await expect(main).toContainText("2 changes pending")
  await expect(review).toBeDisabled()
  await main.getByRole("textbox", { name: "Maximum memory" }).fill("8Gi")
  await review.click()
  const plan = page.getByRole("dialog")
  await expect(plan).toContainText("Maximum memory 512 MiB → 8 GiB")
  await expect(plan).toContainText("Order book")
  await expect(plan).toContainText("it is unavailable for a short time while it restarts")
  await plan.getByRole("button", { name: "Cancel" }).click()
  await main.getByRole("button", { name: "Discard" }).click()
  await expect(review).toHaveCount(0)
  await expect(main.getByRole("textbox", { name: "Display name" })).toHaveValue("")
})

test("a database's settings lead to its objects, and ask before edits are lost", async ({
  page,
}) => {
  await page.goto("/projects/shop/databases/postgresql/orders?tab=settings")
  const main = page.getByRole("main")
  await expect(main).toContainText("kubectl")
  await main.getByRole("textbox", { name: "Display name" }).fill("Order book")
  await main.getByRole("link", { name: "Open YAML" }).click()
  const leaving = page.getByRole("dialog", { name: "Leave without saving?" })
  await leaving.getByRole("button", { name: "Stay" }).click()
  await expect(main.getByRole("textbox", { name: "Display name" })).toHaveValue("Order book")
  await main.getByRole("link", { name: "Open YAML" }).click()
  await leaving.getByRole("button", { name: "Discard and leave" }).click()
  await expect(page.getByRole("heading", { level: 1, name: "Kubernetes objects" })).toBeVisible()
  await expect(main.getByRole("textbox", { name: "YAML of Cluster/orders" })).toBeVisible()
})

test("a database's settings keep an edit behind another tab, and not on another database", async ({
  page,
}) => {
  await page.goto("/projects/shop/databases/postgresql/orders?tab=settings")
  const main = page.getByRole("main")
  const name = main.getByRole("textbox", { name: "Display name" })
  await name.fill("Order book")
  await main.getByRole("tab", { name: "Overview" }).click()
  await expect(name).toBeHidden()
  await main.getByRole("tab", { name: "Settings" }).click()
  await expect(name).toHaveValue("Order book")

  await main.getByRole("tab", { name: "Overview" }).click()
  await page.getByRole("link", { name: "sessions" }).first().click()
  await page.getByRole("dialog").getByRole("button", { name: "Discard and leave" }).click()
  await expect(page.getByRole("heading", { level: 1, name: "sessions" })).toBeVisible()
  await main.getByRole("tab", { name: "Settings" }).click()
  await expect(name).toHaveValue("")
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
  await expect(status(page)).toContainText("1 of 2 new replicas ready")
})
