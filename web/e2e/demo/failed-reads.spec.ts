import type { Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import type { ServerFrame } from "../../src/api/zeabur"
import { comeBack, expect, openTerminalFromLogs, test } from "../fixtures"

/** Fails every read of `path` with an answer that is retried, as a cluster under load gives. */
const fail = (page: Page, path: string) =>
  page.route(
    (url) => url.pathname === `/api/v1/${path}`,
    (route) => route.fulfill({ status: 500, json: {} }),
  )

const notice = (page: Page) => page.getByRole("status").filter({ hasText: /^Couldn't refresh/ })

/** A failed read is retried a few times before it counts. */
const untilCounted = (page: Page, seen: () => Promise<void>) =>
  expect(async () => {
    await page.clock.runFor(10_000)
    await seen()
  }).toPass()

/** Each read with the page it feeds, what the page shows of it, and how a page says "none". */
const reads: { page: string; path: string; kept: string; none?: RegExp }[] = [
  { page: "/projects", path: "projects", kept: "crashloop", none: /no projects/i },
  { page: "/cluster", path: "cluster/nodes", kept: "vps-2" },
  {
    page: "/cluster/events",
    path: "cluster/events",
    kept: "keeps restarting",
    none: /no recent events|none of the events/i,
  },
  { page: "/cluster/backups", path: "cluster/backups", kept: "blog is restored" },
  { page: "/cluster/disks", path: "cluster/disks", kept: "old-uploads", none: /no disks/i },
  { page: "/members", path: "members", kept: "Alice Wang", none: /no one can sign in/i },
  { page: "/members/tokens", path: "members", kept: "grafana", none: /no API tokens/i },
  { page: "/account", path: "account", kept: "MacBook Pro" },
  { page: "/projects/shop", path: "projects/shop", kept: "nightly-report" },
  {
    page: "/projects/shop/data",
    path: "projects/shop/storage",
    kept: "old-uploads",
    none: /no disks/i,
  },
  {
    page: "/projects/shop/changes",
    path: "projects/shop/timeline",
    kept: "Image updated",
    none: /no changes/i,
  },
  { page: "/projects/shop/settings", path: "projects/shop/namespace", kept: "Who can use it" },
  {
    page: "/projects/shop/databases/postgresql/orders",
    path: "projects/shop/databases",
    kept: "orders-rw.shop.svc",
    none: /isn't in the project/i,
  },
  {
    page: "/projects/shop/services/Deployment/web",
    path: "projects/shop",
    kept: "shop.example.com",
    none: /doesn't exist/i,
  },
  {
    page: "/projects/shop/services/Deployment/web?tab=deployments",
    path: "projects/shop/services/deployment/web/releases",
    kept: "First deployment",
    none: /new deployment shows up/i,
  },
]

for (const { page: at, path, kept, none } of reads) {
  test(`${at} says that ${path} can't be read, and keeps it when a later read fails`, async ({
    page,
  }) => {
    await page.clock.install()
    const main = page.getByRole("main")
    await fail(page, path)
    await page.goto(at)
    await untilCounted(page, () =>
      expect(main).toContainText(/HTTP 500|couldn't|can't/i, { timeout: 500 }),
    )
    if (none) await expect(main).not.toContainText(none)
    await expect(notice(page)).toHaveCount(0)

    await page.unrouteAll()
    await page.reload()
    await expect(main).toContainText(kept)
    await fail(page, path)
    await page.clock.fastForward("03:00")
    // The page reads again when the person comes back to it.
    await page.evaluate(() => history.pushState({}, "", "/nowhere"))
    await expect(main).not.toContainText(kept)
    await page.goBack()
    await untilCounted(page, () => expect(notice(page)).toBeVisible({ timeout: 500 }))
    await expect(main).toContainText(kept)

    // While reads still fail, the notice can't go away by itself before the click.
    await notice(page).getByRole("button", { name: "Refresh" }).click()
    await page.unrouteAll()
    await untilCounted(page, () => expect(notice(page)).toHaveCount(0, { timeout: 500 }))
  })
}

/** Fails every read of the project `name` and its databases, and waits until the page counts it. */
async function failProject(page: Page, name: string) {
  await fail(page, `projects/${name}`)
  await fail(page, `projects/${name}/databases`)
  await page.clock.fastForward("03:00")
  await comeBack(page)
  await untilCounted(page, () => expect(notice(page)).toBeVisible({ timeout: 500 }))
}

test("a staged edit stays when the project can't be read again", async ({ page }) => {
  await page.clock.install()
  await page.goto("/projects/shop/services/Deployment/web?tab=variables")
  const panel = page.getByRole("tabpanel", { name: "Variables" })
  await panel.getByRole("button", { name: "Edit NODE_ENV" }).click()
  await panel.getByRole("textbox", { name: "Value of NODE_ENV" }).fill("staging")
  await panel.getByRole("textbox", { name: "Value of NODE_ENV" }).press("Enter")
  await failProject(page, "shop")
  await expect(panel.getByRole("listitem").filter({ hasText: "NODE_ENV" })).toContainText("staging")
  await expect(
    page.locator("[data-slot=draft-bar]").getByRole("button", { name: "Details", exact: true }),
  ).toBeVisible()
})

test("an open terminal stays connected when the project can't be read again", async ({ page }) => {
  await page.clock.install()
  let opened = 0
  await page.routeWebSocket(/\/exec/, (socket) => {
    opened += 1
    socket.send(JSON.stringify({ type: "ready", container: "talker" } satisfies ServerFrame))
  })
  await page.goto("/projects/lab/services/Deployment/talker?tab=logs")
  await openTerminalFromLogs(page)
  const connected = page.getByRole("region", { name: "Terminal" }).getByText("Connected")
  await expect(connected).toBeVisible()
  await failProject(page, "lab")
  await expect(connected).toBeVisible()
  expect(opened).toBe(1)
})

test("a disk whose backups may not be read does not say that it has none", async ({ page }) => {
  await page.route("**/api/v1/projects/shop/backups", async (route) => {
    const response = await route.fetch()
    const read = (await response.json()) as Schemas.ProjectBackups
    const coverage = read.coverage.map((c) =>
      c.target.name === "old-uploads" ? { ...c, restorableTo: "2026-10-26T02:00:00Z" } : c,
    )
    await route.fulfill({ response, json: { ...read, coverage } })
  })
  const refused: Schemas.VolumeRestores = {
    snapshots: [],
    restores: [],
    errors: [],
    error: {
      code: 403,
      reason: "Forbidden",
      message: "snapshots.k8up.io is forbidden",
      details: { kind: "snapshots", group: "k8up.io" },
    },
  }
  await page.route("**/api/v1/projects/shop/volume-restores?*", async (route) => {
    const response = await route.fetch()
    const { items } = (await response.json()) as Schemas.ProjectVolumeRestores
    const json = {
      items: items.map((i) => (i.claim === "old-uploads" ? { ...i, read: refused } : i)),
    }
    await route.fulfill({ response, json })
  })
  await page.goto("/projects/shop/data?tab=backups")
  await page.getByRole("button", { name: "Restore old-uploads" }).click()
  const drawer = page.getByRole("dialog")
  await expect(drawer).toContainText("Viewing backups needs more permissions.")
  await drawer.getByRole("button", { name: "Details" }).click()
  await expect(drawer).toContainText("snapshots.k8up.io")
  await expect(drawer).not.toContainText("No stored backup")
})

test("a page for administrators does not send one away when the check of the rights fails", async ({
  page,
}) => {
  await page.clock.install()
  await fail(page, "members")
  await page.goto("/members")
  const main = page.getByRole("main")
  await untilCounted(page, () => expect(main).toContainText("HTTP 500", { timeout: 500 }))
  await expect(main).not.toContainText("administrators")
})

const denial = {
  status: 403,
  contentType: "application/problem+json",
  json: {
    type: "/problems/forbidden",
    status: 403,
    title: "Forbidden",
    kind: "forbidden",
    detail: "Read denied",
    fix: "Ask a cluster administrator.",
    summary: { key: "problem.summary.forbidden" },
  },
}

test("when the cluster stops answering its banner dates the last read", async ({ page }) => {
  await page.clock.install()
  await page.goto("/cluster/events")
  const overview = page.getByRole("tab", { name: "Overview" })
  await expect(overview).toBeVisible()
  await page.route("**/api/v1/cluster", (route) => route.fulfill({ status: 502, json: {} }))
  await page.clock.fastForward(61000)
  await overview.click()
  await expect(page.getByRole("list", { name: "Servers" })).toBeVisible()
  const banner = page.getByRole("alert").filter({ hasText: /As of \d\d:\d\d/ })
  await untilCounted(page, () => expect(banner).toBeVisible({ timeout: 500 }))
  await expect(notice(page)).toBeHidden()
  await expect(page.getByText("Nothing needs attention.", { exact: true })).toBeHidden()
})

test("Cluster waits for readiness and never says all clear alongside a failed check", async ({
  page,
}) => {
  for (const path of ["problems", "nodes", "upgrades", "capabilities"]) {
    await page.route("**/api/v1/cluster/" + path, async (route) => {
      if (route.request().method() !== "GET") return route.fallback()
      const response = await route.fetch()
      const json = await response.json()
      Object.assign(json, {
        attention: [],
        errors: [],
        skew: [],
        usageError: null,
        diskError: null,
      })
      if (path === "problems" || path === "capabilities") json.items = []
      await route.fulfill({ response, json })
    })
  }
  let release = () => {}
  const pending = new Promise<void>((resolve) => {
    release = resolve
  })
  const healthy = { checks: 3, failing: [], leaders: [] }
  let health: object | undefined = healthy
  await page.route("**/api/v1/cluster/health", async (route) => {
    await pending
    if (!health) return route.fulfill(denial)
    await route.fulfill({ json: health })
  })
  await page.clock.install()
  await page.goto("/cluster")
  const clear = page.getByText("Nothing needs attention.", { exact: true })
  await expect(page.getByRole("list", { name: "Servers" })).toBeVisible()
  await expect(clear).toBeHidden()
  release()
  await expect(clear).toBeVisible()
  const usage = "**/api/v1/cluster/usage"
  await page.route(usage, (route) => route.fulfill({ status: 500, json: {} }))
  await page.clock.fastForward(31000)
  await untilCounted(page, () => expect(notice(page)).toBeVisible({ timeout: 500 }))
  await expect(clear).toBeHidden()
  await page.unroute(usage)
  await notice(page).getByRole("button", { name: "Refresh" }).click()
  await expect(clear).toBeVisible()
  health = { ...healthy, failing: [{ name: "etcd", reason: "check timed out" }] }
  await page.clock.fastForward(31000)
  await expect(page.getByText("check timed out")).toBeVisible()
  await expect(clear).toBeHidden()
  health = {
    ...healthy,
    leaders: [{ component: "kube-scheduler", current: false, renewedAt: "2026-10-26T01:00:00Z" }],
  }
  await page.clock.fastForward(31000)
  await expect(page.getByText(/May have stopped, lease last renewed/)).toBeVisible()
  await expect(clear).toBeHidden()
  health = undefined
  await page.clock.fastForward(31000)
  await expect(page.getByRole("main")).toContainText(
    "Checking the API server's readiness needs more permissions.",
  )
  await expect(clear).toBeHidden()
})

for (const [at, path, kept, refused] of [
  [
    "/cluster",
    "cluster/health",
    /Details.*Kubernetes API/,
    "Checking the API server's readiness needs more permissions.",
  ],
  [
    "/cluster/settings",
    "cluster/notifications",
    "Add channel",
    "Viewing the notification channels needs more permissions.",
  ],
] as const) {
  test(
    path + " keeps a stale result through a failed refresh and drops it on a denial",
    async ({ page }) => {
      await page.addInitScript(() => localStorage.setItem("zeabur.timeZone", JSON.stringify("utc")))
      await page.clock.install({ time: new Date("2026-10-26T16:25:35Z") })
      let failure = 0
      await page.route("**/api/v1/" + path, async (route) => {
        if (route.request().method() !== "GET") return route.fallback()
        if (!failure)
          return path === "cluster/health"
            ? route.fulfill({ json: { checks: 2, failing: [], leaders: [] } })
            : route.fallback()
        if (failure === 500) return route.fulfill({ status: 500, json: {} })
        await route.fulfill(denial)
      })
      await page.goto(at)
      const main = page.getByRole("main")
      const action = main.getByRole("button", { name: kept })
      await expect(action).toBeVisible()
      if (at === "/cluster/settings")
        await expect(main.getByText("admins", { exact: true })).toBeVisible()
      failure = 500
      await page.clock.fastForward(31000)
      await untilCounted(page, () => expect(notice(page)).toBeVisible({ timeout: 500 }))
      await expect(action).toBeVisible()
      if (at === "/cluster") {
        await expect(notice(page)).toContainText("As of 16:25")
        await expect(main).not.toContainText("Nothing needs attention.")
      }
      failure = 403
      await notice(page).getByRole("button", { name: "Refresh" }).click()
      await expect(main).toContainText(refused)
      await expect(action).toBeHidden()
      if (at === "/cluster/settings")
        await expect(main.getByText("admins", { exact: true })).toBeHidden()
      else await expect(main).not.toContainText("Nothing needs attention.")
    },
  )
}

for (const path of ["/cluster/backups", "/projects/lab/databases/postgresql/pg?tab=backups"]) {
  test(path + " keeps the chosen location if the saved list can't refresh", async ({ page }) => {
    await page.clock.install()
    const locations = "**/api/v1/cluster/s3-destinations"
    const loaded = page.waitForResponse(locations)
    await page.goto(path)
    await loaded
    await page.clock.fastForward(11000)
    let release = () => {}
    const pending = new Promise<void>((resolve) => {
      release = resolve
    })
    await page.route(locations, async (route) => {
      await pending
      await route.fulfill({ status: 500, json: {} })
    })
    if (path === "/cluster/backups")
      await page
        .getByRole("region", { name: "Settings", exact: true })
        .getByRole("listitem")
        .filter({ hasText: "Where backups go" })
        .getByRole("button", { name: "Edit" })
        .click()
    else await page.getByRole("button", { name: "Backup settings", exact: true }).click()
    const picker = page.getByRole("dialog").getByRole("combobox", { name: "Storage location" })
    await picker.click()
    await page.getByRole("option", { name: "r2-backups", exact: true }).click()
    release()
    await untilCounted(page, () =>
      expect(
        page.getByRole("status", { includeHidden: true }).filter({ hasText: /^Couldn't refresh/ }),
      ).toBeAttached({ timeout: 500 }),
    )
    await expect(picker).toContainText("r2-backups")
  })
}

test("a failed project read keeps the project name, Data tabs and the reason Pause has to wait", async ({
  page,
}) => {
  await page.clock.install()
  await fail(page, "projects/shop")
  const main = page.getByRole("main")
  await page.goto("/projects/shop")
  await untilCounted(page, () => expect(main).toContainText("HTTP 500"))
  await expect(main.getByRole("heading", { name: /shop/i })).toBeVisible()
  const sidebar = page.getByRole("navigation", { name: "Project sections" })
  await sidebar.getByRole("link", { name: "Data", exact: true }).click()
  await untilCounted(page, () =>
    expect(main.getByRole("heading", { name: "Data", exact: true })).toBeVisible(),
  )
  await expect(main.getByRole("tabpanel", { name: "Disks" })).toContainText("HTTP 500")
  await main.getByRole("tab", { name: "Backups" }).click()
  await expect(main.getByRole("tabpanel", { name: "Backups" })).toContainText("HTTP 500")
  await sidebar.getByRole("link", { name: "Settings", exact: true }).click()
  await untilCounted(page, () =>
    expect(main).toContainText("Couldn't read services, so the services can't be paused now."),
  )
  await expect(main.getByRole("button", { name: "Pause", exact: true })).toBeDisabled()
})

test("the GitHub organization draft survives exhausted refresh retries", async ({ page }) => {
  await page.clock.install()
  await page.goto("/cluster/settings?project=shop")
  const drawer = page.getByRole("dialog", { name: "Connect GitHub" })
  await drawer.getByRole("radio", { name: /^An organization/ }).click()
  const draft = drawer.getByRole("textbox", { name: "Organization name on GitHub" })
  await draft.fill("team-oss")
  await fail(page, "cluster/github-app")
  await page.clock.fastForward(15_000)
  await comeBack(page)
  await untilCounted(page, () =>
    expect(page.getByText("Couldn't refresh", { exact: true })).toBeVisible({ timeout: 500 }),
  )
  await expect(draft).toHaveValue("team-oss")
})
