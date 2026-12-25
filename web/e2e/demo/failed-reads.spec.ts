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
  { page: "/cluster/disks", path: "cluster/claims", kept: "old-uploads", none: /no disks/i },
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

    // While the read still fails: the page also reads again by itself, and the notice would go.
    await notice(page).getByRole("button", { name: "Refresh" }).click()
    await page.unrouteAll()
    await expect(notice(page)).toHaveCount(0)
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
  await expect(page.getByRole("button", { name: "Review changes", exact: true })).toBeVisible()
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
  await page.route("**/api/v1/projects/shop/volumes/old-uploads/restores", (route) =>
    route.fulfill({ json: refused }),
  )
  await page.goto("/projects/shop/data?tab=backups")
  await page.getByRole("button", { name: "Restore old-uploads" }).click()
  const drawer = page.getByRole("dialog")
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

test("the objects page says that its scan for other kinds failed, not that there are none", async ({
  page,
}) => {
  await page.clock.install()
  await page.route(
    (url) => url.pathname === "/api/v1/projects/shop/objects" && url.searchParams.has("all"),
    (route) => route.fulfill({ status: 500, json: {} }),
  )
  await page.goto("/projects/shop/objects?q=no-such-object")
  const main = page.getByRole("main")
  await untilCounted(page, () => expect(main).toContainText("HTTP 500", { timeout: 500 }))
  await expect(main).not.toContainText("No objects match")
})

test("the quick look says that events can't be read, not that there are none", async ({ page }) => {
  await page.clock.install()
  await fail(page, "projects/shop/events")
  await page.goto("/projects/shop?view=map&service=Deployment/web")
  const events = page
    .getByRole("complementary", { name: "Quick look: web" })
    .getByRole("region", { name: "Events" })
  await untilCounted(page, () => expect(events).toContainText("HTTP 500", { timeout: 500 }))
  await expect(events).not.toContainText(/no .*events/i)
})
