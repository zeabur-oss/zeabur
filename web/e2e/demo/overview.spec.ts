import type { Page, Route } from "@playwright/test"

import { gate, hold } from "../api"
import { planAndApply } from "../full/members.ts"
import type { Schemas } from "../../src/api/client"
import { expect, openMore, pageBar, test } from "../fixtures"

const service = (name: string, kind = "Deployment") => `/projects/shop/services/${kind}/${name}`
const status = (page: Page) => page.getByRole("region", { name: "Status" })
const state = (page: Page) => pageBar(page).getByRole("status")
const details = (page: Page) => page.getByRole("region", { name: "Service details" })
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
  await expect(state(page)).toHaveText("Running")
  await expect(pageBar(page)).toContainText(/Started .+ ago/)
})

test("a domain's problem is written once, with the domain", async ({ page }) => {
  await page.goto(service("api"))
  const panel = page.getByRole("tabpanel", { name: "Overview" })
  await expect(panel.getByText("No DNS record found")).toHaveCount(1)
  await status(page).getByRole("button", { name: "Set up DNS api.shop.example.com" }).click()
  await expect(page).toHaveURL(/tab=networking/)
  // Its maintenance page is on, but no visitor gets that far.
  await expect(status(page).getByRole("heading", { name: "No DNS record found" })).toBeVisible()
  await page.getByRole("button", { name: "Why and what to do api.shop.example.com" }).click()
  const why = page.getByRole("dialog", { name: "api.shop.example.com has no DNS record." })
  await why.getByRole("button", { name: /^Show connection checks/ }).click()
  await expect(why.getByRole("list", { name: "Connection checks" })).toBeVisible()
})

test("the details say what the last deployment changed, and the activity leads to Deployments", async ({
  page,
}) => {
  await page.goto(service("web"))
  await expect(details(page)).toContainText("1.4.1 → 1.4.2")
  await expect(recent(page)).toContainText("Image updated")
  await recent(page).getByRole("button", { name: "See deployments" }).click()
  await expect(page).toHaveURL(/tab=deployments/)
})

test("a variable shows its old and new value, and a secret one only its name", async ({ page }) => {
  await page.route(
    /services\/deployment\/web\/releases/i,
    change<Schemas.WorkloadReleaseList>((list) => {
      const before = list.items[1]
      const variable = (name: string) => ({ key: "release.setting.variable", params: { name } })
      if (before)
        before.differences = [
          { setting: variable("LOG_LEVEL"), this: "info", current: "debug" },
          {
            setting: variable("API_TOKEN"),
            this: "Secret web/old-key",
            current: "Secret web/new-key",
          },
        ]
    }),
  )
  await page.goto(service("web"))
  await expect(details(page)).toContainText(/LOG_LEVEL\s*info → debug/)
  await expect(details(page)).toContainText("API_TOKEN")
  await expect(details(page)).not.toContainText(/old-key|new-key/)
})

test("a failing service says so, leads to the diagnosis and shows its last log lines", async ({
  page,
}) => {
  await page.goto(service("worker"))
  await expect(state(page)).toHaveText("Keeps crashing")
  await expect(status(page)).toContainText("The program stops after it starts. No cause found yet.")
  await expect(status(page).getByRole("button", { name: "See the diagnosis" })).toBeVisible()
  const lines = page.getByRole("region", { name: "Latest logs" })
  await expect(lines).toContainText("panic: queue unavailable")
})

test("log lines are read only while the service fails", async ({ page }) => {
  let read = false
  await page.route(/\/logs(\?|$)/, (route) => {
    read = true
    return route.fallback()
  })
  await page.goto(service("web"))
  await expect(recent(page)).toContainText("Image updated")
  await expect(page.getByRole("region", { name: "Latest logs" })).toHaveCount(0)
  expect(read).toBe(false)
  await page.goto(service("worker"))
  await expect(page.getByRole("region", { name: "Latest logs" })).toContainText("panic")
  expect(read).toBe(true)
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

  await page.goto(service("worker"))
  await status(page).getByRole("button", { name: "See the diagnosis" }).click()
  await drawer.getByRole("button", { name: "Copy diagnosis" }).click()
  await expect(copied).toBeVisible()
  expect(await page.evaluate(() => navigator.clipboard.readText())).toContain(
    "## Previous run logs",
  )

  await page.goto(service("worker"))
  await (await openMore(page)).getByRole("menuitem", { name: "Copy diagnosis" }).click()
  await expect(copied).toBeVisible()
})

test("a failure without a known cause names the change before it and offers to undo it", async ({
  page,
}) => {
  await page.goto("/projects/lab/services/Deployment/crasher")
  await expect(status(page)).toContainText("Image updated, and errors began after that.")
  await expect(pageBar(page).getByRole("button", { name: "Roll back" })).toBeVisible()
  await status(page).getByRole("button", { name: "See the diagnosis" }).click()
  const drawer = page.getByRole("dialog", { name: "Diagnosis" })
  const changes = drawer.getByRole("region", { name: "Changes before this started" })
  await expect(changes).toContainText("3.1.4 → 3.2.0")
  await expect(changes).toContainText("Config file crasher-config changed")
  const checks = drawer.getByRole("region", { name: "What was checked" })
  await expect(checks).toContainText("Nothing was logged before it stopped (exit code 2).")
  await expect(checks).toContainText("vps-1 is ready")
  await expect(drawer.getByRole("button", { name: "Copy diagnosis" })).toBeVisible()
})

test("the state is said in the bar on every tab, and not again on Overview", async ({ page }) => {
  for (const { path, word } of [
    { path: service("worker"), word: "Keeps crashing" },
    { path: "/projects/lab/databases/postgresql/pg", word: "Running" },
  ]) {
    await page.goto(path)
    await expect(state(page)).toHaveText(word)
    await expect(page.getByRole("tabpanel", { name: "Overview" })).toBeVisible()
    await expect(
      page.getByRole("tabpanel", { name: "Overview" }).getByText(word, { exact: true }),
    ).toHaveCount(0)
    await page.getByRole("tab", { name: "Logs" }).click()
    await expect(page).toHaveURL(/tab=logs/)
    await expect(state(page)).toHaveText(word)
  }
})

test("the menu says how old the page is and reads it again", async ({ page }) => {
  await page.goto(service("web"))
  const refresh = (await openMore(page)).getByRole("menuitem", { name: /^Refresh/ })
  await expect(refresh).toContainText("Updated just now")
  await expect(state(page)).toHaveText("Running")
  const stopped = await planAndApply(page, "shop", [
    { op: "scale", workload: { kind: "Deployment", name: "web" }, replicas: 0 },
  ])
  expect(stopped.status, JSON.stringify(stopped.body)).toBe(200)
  await expect(state(page)).toHaveText("Running")
  await refresh.click()
  await expect(state(page)).toHaveText("Scaled to 0")
})

test("deployments that could not be read do not look like none", async ({ page }) => {
  await page.route(/services\/deployment\/web\/releases/i, (route) =>
    route.fulfill({ status: 500, json: { title: "Internal", status: 500 } }),
  )
  await page.goto(service("web"))
  await expect(recent(page)).toContainText("Couldn't read the deployment history.", {
    timeout: 30_000,
  })
})

test("deployments still being read do not look like none", async ({ page }) => {
  const { until, release } = gate()
  await hold(page, "listServiceReleases", ["shop", "deployment", "web"], until)
  const asked = page.waitForRequest("**/services/deployment/web/releases")
  await page.goto(service("web"))
  await asked
  await expect(details(page)).toContainText("Memory")
  await expect(recent(page)).toBeVisible()
  await expect(recent(page)).not.toContainText("Image updated")
  release()
  await expect(recent(page)).toContainText("Image updated")
})

test("without deployments or restarts there is no card for them", async ({ page }) => {
  await page.goto("/projects/lab/services/Deployment/storefront")
  await expect(details(page)).toContainText("No public domain")
  await expect(recent(page)).toHaveCount(0)
})

test("the bar names no time of one replica while another is ready", async ({ page }) => {
  await page.goto("/projects/payments/services/Deployment/api")
  await expect(state(page)).toHaveText("Rolling out")
  await expect(pageBar(page)).not.toContainText(/Started|Waiting for/)
})

test("the changes of one deployment read as one phrase", async ({ page }) => {
  await page.goto(service("web"))
  await expect(recent(page)).toContainText("2 variables changed, health check changed")
  await expect(recent(page)).toContainText("Current version")
})

test("a backup that does not finish is said above the numbers", async ({ page }) => {
  await page.goto("/projects/shop/databases/postgresql/orders")
  await expect(status(page)).toContainText(/The backup started .+ ago hasn't finished/)
  const facts = page.getByRole("tabpanel", { name: "Overview" }).locator("dt")
  await expect(facts.filter({ hasText: "Password" })).toBeVisible()
  await expect(facts.filter({ hasText: "Backups" })).toHaveCount(0)
  await status(page).getByRole("button", { name: "See backups" }).click()
  await expect(page).toHaveURL(/tab=backups/)
})

test("a database shows its password and backups", async ({ page }) => {
  await page.goto("/projects/lab/databases/postgresql/pg")
  const panel = page.getByRole("tabpanel", { name: "Overview" })
  const fact = (name: string) => panel.locator("dt", { hasText: name }).locator("..")
  await expect(fact("Password")).toBeVisible()
  await expect(fact("Private address")).toHaveCount(0)
  await expect(fact("Password").getByRole("button", { name: "Reveal" })).toBeVisible()
  await expect(recent(page)).toContainText("Backup finished")
  await fact("Backups").getByRole("button").click()
  await expect(page).toHaveURL(/tab=backups/)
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
  // The size it asks for is no limit there, so the disk of the server is what fills.
  await expect(status(page)).toContainText("The disk of vps-1 is")
  await status(page).getByRole("button", { name: "View" }).click()
  await expect(page).toHaveURL(/tab=settings/)
})

test("Connection has the services that use a database and what a client needs", async ({
  page,
}) => {
  await page.goto("/projects/lab/databases/postgresql/pg")
  await page.getByRole("tab", { name: "Connection" }).click()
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
  const apply = main.getByRole("button", { name: "Apply", exact: true })
  await expect(main).toContainText("2 changes pending")
  await expect(apply).toBeDisabled()
  await main.getByRole("textbox", { name: "Maximum memory" }).fill("8Gi")
  await main.getByRole("button", { name: "Details", exact: true }).click()
  const plan = page.getByRole("dialog")
  await expect(plan).toContainText("Maximum memory 512 MiB → 8 GiB")
  await expect(plan).toContainText("Order book")
  await expect(plan).toContainText("it is unavailable for a short time while it restarts")
  await plan.getByRole("button", { name: "Cancel" }).click()
  await main.getByRole("button", { name: "Discard" }).click()
  await expect(apply).toHaveCount(0)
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
  await expect(state(page)).toHaveText("Scaled to 0")
  await pageBar(page)
    .getByRole("button", { name: /replicas ready$/ })
    .click()
  await page.getByRole("dialog").getByRole("button", { name: "Replica settings" }).click()
  await expect(page).toHaveURL(/tab=settings.*#compute/)
})

test("an update on its way shows how far it is, until the service runs again", async ({ page }) => {
  let recovered = false
  await asWeb(page, (web) => {
    if (recovered) return
    web.status = { health: "progress", word: "rollingOut" }
    web.replicas = { ready: 1, desired: 2 }
  })
  await page.route(
    /services\/deployment\/web\/rollout/i,
    change<Record<string, unknown>>((rollout) => {
      Object.assign(rollout, {
        status: "progressing",
        news: "underWay",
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
  const progress = status(page).getByText("1 of 2 new replicas ready")
  await expect(progress).toBeVisible()
  recovered = true
  await expect(state(page)).toHaveText("Running", { timeout: 30_000 })
  await expect(progress).toHaveCount(0)
})
