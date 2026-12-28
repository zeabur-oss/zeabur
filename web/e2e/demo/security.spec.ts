import type { Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"

const status = (code: number) => ({
  code,
  reason: code === 403 ? "Forbidden" : "NotFound",
  message: "refused",
  ...(code === 403 && {
    details: { group: "wgpolicyk8s.io", kind: "policyreports" },
    denied: { verb: "list", group: "wgpolicyk8s.io", resource: "policyreports" },
  }),
})

/** Falco answers with `code` instead of its alerts. */
const withoutAlerts = (page: Page, code: number) =>
  page.route("**/api/v1/projects/shop/alerts", (route) =>
    route.fulfill({ json: { items: [], full: false, errors: [], error: status(code) } }),
  )

test("the project, the service and the cluster name the same worst finding", async ({ page }) => {
  await page.goto("/projects/shop")
  const row = page
    .getByRole("region", { name: "Needs attention" })
    .getByRole("listitem")
    .filter({ hasText: "worker did something suspicious" })
  // The terminal is not serious enough for this list.
  await expect(row).toContainText("Read a system password file")
  await expect(row).not.toContainText("terminal")
  await row.getByRole("link", { name: "View" }).click()

  const main = page.getByRole("main")
  await expect(main).toContainText("Check whether you or a teammate did this.")
  await main.getByRole("button", { name: "Overview" }).click()
  const found = page.getByRole("region", { name: "Security" })
  await expect(found).toContainText("Read a system password file")
  await expect(found).toContainText("1 other suspicious action")

  await page.goto("/cluster/security")
  const services = page.getByRole("region", { name: "Services" })
  await expect(services.getByRole("listitem").first()).toContainText("web")
  await services.getByRole("link", { name: /worker.*2 suspicious actions/ }).click()
  await expect(page).toHaveURL(/Deployment\/worker\?mode=findings/)
})

test("what someone did shows the command, how often, and Falco's own message", async ({ page }) => {
  await page.goto("/projects/shop/services/Deployment/worker?mode=findings")
  const actions = page.getByRole("region", { name: "Suspicious actions" })
  const terminal = actions.getByRole("listitem").filter({ hasText: "Opened a terminal" })
  await expect(terminal).toContainText("sh -c curl")
  await expect(terminal).toContainText("3 times")
  await terminal.getByRole("button", { name: "View" }).click()
  const drawer = page.getByRole("dialog", { name: "Opened a terminal in the container" })
  await expect(drawer).toContainText("worker-84c2d-h7j6k")
  await expect(drawer).toContainText("Terminal shell in container (user=root")
})

test("what a pod without a service did opens from the project and from the cluster", async ({
  page,
}) => {
  const pod = "worker-84c2d-h7j6k"
  await page.route("**/api/v1/projects/shop/alerts", async (route) => {
    const response = await route.fetch()
    const alerts: Schemas.RuntimeAlerts = await response.json()
    for (const alert of alerts.items) delete alert.workload
    await route.fulfill({ response, json: alerts })
  })
  await page.route("**/api/v1/cluster/security", async (route) => {
    const response = await route.fetch()
    const security: Schemas.ClusterSecurity = await response.json()
    for (const item of security.items)
      if (item.workload?.name === "worker") {
        delete item.workload
        item.pod = pod
      }
    await route.fulfill({ response, json: security })
  })
  // The page builds its list again when these are read, with the drawer already open.
  let answer = () => {}
  const asked = new Promise<void>((resolve) => {
    answer = resolve
  })
  await page.route(/\/projects\/shop\/(backups|databases)$/, async (route) => {
    await asked
    await route.continue()
  })
  const drawer = page.getByRole("dialog", { name: "Suspicious actions" })

  await page.goto("/projects/shop")
  const attention = page
    .getByRole("region", { name: "Needs attention", includeHidden: true })
    .getByRole("listitem", { includeHidden: true })
  await attention.filter({ hasText: pod }).getByRole("button", { name: "View" }).click()
  await expect(drawer).toContainText("cat /etc/shadow")
  answer()
  await expect(attention.filter({ hasText: "backups are failing" })).toHaveCount(1)
  await expect(drawer).toContainText("Terminal shell in container (user=root")

  await page.goto("/cluster/security")
  await page.getByRole("button", { name: new RegExp(pod) }).click()
  await expect(drawer).toContainText("cat /etc/shadow")
})

test("a secret comes first, and the vulnerabilities with a fix before the others", async ({
  page,
}) => {
  await page.goto("/projects/shop/services/Deployment/web?mode=findings")
  const main = page.getByRole("main")
  await expect(main).toContainText("The image contains secrets")
  await expect(main.getByRole("region", { name: "Secrets in the image" })).toContainText(
    "/app/.env",
  )
  const found = main.getByRole("region", { name: "Known vulnerabilities" })
  const first = found.getByRole("listitem").first()
  await expect(first).toContainText("libcurl")
  await expect(first).toContainText("8.3.0-r2 → 8.4.0-r0")
  await expect(first.getByRole("link", { name: /CVE-2023-38545/ })).toHaveAttribute(
    "href",
    "https://avd.aquasec.com/nvd/cve-2023-38545",
  )
  await expect(found).not.toContainText("busybox")
  await found.getByRole("button", { name: "All 4" }).click()
  await expect(found).toContainText("Version 1.36.1-r2, no fix yet")
})

test("nothing found, not scanned, not readable and not installed read differently", async ({
  page,
}) => {
  const main = page.getByRole("main")
  const api = "/projects/shop/services/Deployment/api?mode=findings"
  await page.goto(api)
  await expect(main).toContainText("Nothing found")

  await withoutAlerts(page, 403)
  await page.goto(api)
  await expect(main).toContainText("Couldn't check everything")

  await withoutAlerts(page, 404)
  const scan = (over: Partial<Schemas.ServiceVulnerabilities>) =>
    page.route("**/services/*/api/vulnerabilities", (route) =>
      route.fulfill({
        json: { vulnerabilities: [], secrets: [], errors: [], unscanned: [], ...over },
      }),
    )
  await scan({})
  await page.goto(api)
  await expect(main).toContainText("Not scanned yet")

  await scan({ error: status(404) })
  await page.goto(api)
  await expect(main).toContainText("No checks for services are installed")
  await main.getByRole("link", { name: "See what to install" }).click()
  await expect(page).toHaveURL(/\/cluster\/security/)
})

test("a failed request is said, with what the other source found", async ({ page }) => {
  await page.route("**/api/v1/projects/shop/alerts", (route) => route.fulfill({ status: 500 }))
  await page.goto("/projects/shop/services/Deployment/web?mode=findings")
  const main = page.getByRole("main")
  await expect(main.getByRole("region", { name: "Vulnerabilities" })).toBeVisible()
  await expect(main.getByRole("term").filter({ hasText: "Behavior" })).toBeVisible()
  await page.goto("/projects/shop")
  await expect(page.getByRole("region", { name: "Needs attention" })).toContainText(
    "Some checks failed to load (security reports)",
  )
})

test("a container without a scan is named, and the rest is not called clean", async ({ page }) => {
  await page.route("**/services/*/api/vulnerabilities", async (route) => {
    const response = await route.fetch()
    const json = { ...(await response.json()), complete: false, unscanned: ["proxy"] }
    await route.fulfill({ response, json })
  })
  const main = page.getByRole("main")
  await page.goto("/projects/shop/services/Deployment/api?mode=findings")
  await expect(main).toContainText("Some images not scanned")
  await expect(main).toContainText("Not scanned: proxy")
  await expect(main).not.toContainText("Nothing found")
})

test("the overview has no line for a service whose images are clean", async ({ page }) => {
  const answered = page.waitForResponse("**/services/*/api/vulnerabilities")
  await page.goto("/projects/shop/services/Deployment/api")
  await answered
  await expect(page.getByRole("main")).toContainText("Service details")
  await expect(page.getByRole("main")).not.toContainText(
    /vulnerabilit(y|ies) with a fix|secrets? in the image/,
  )
})

test("a check that stopped is said, and the cluster is not called clean", async ({ page }) => {
  await page.route("**/api/v1/cluster/security", async (route) => {
    const response = await route.fetch()
    const read = (await response.json()) as Schemas.ClusterSecurity
    await route.fulfill({ response, json: { ...read, items: [] } })
  })
  await page.route("**/api/v1/cluster/components/health", (route) =>
    route.fulfill({
      json: {
        items: [
          {
            component: "falco",
            down: { apiVersion: "apps/v1", kind: "DaemonSet", name: "falco", namespace: "falco" },
          },
        ],
      } satisfies Schemas.ComponentHealthList,
    }),
  )
  await page.goto("/cluster/security")
  const services = page.getByRole("region", { name: "Services" })
  await expect(services).toContainText("New suspicious actions may go unnoticed")
  await expect(services).not.toContainText("Nothing found")
  await services.getByRole("button", { name: "View component" }).click()
  await expect(page.getByRole("dialog", { name: "Falco" })).toBeVisible()
})

test("a cluster without the checks offers them", async ({ page }) => {
  await page.route("**/api/v1/cluster/security", (route) =>
    route.fulfill({
      json: {
        items: [],
        scans: { error: status(404), errors: [], services: 0 },
        alerts: { error: status(404), errors: [] },
      } satisfies Schemas.ClusterSecurity,
    }),
  )
  const answer = await page.request.get("/api/v1/cluster/capabilities")
  const list = (await answer.json()) as Schemas.CapabilityList
  const ids = ["trivy-operator", "falco", "crowdsec"]
  const items = list.items.map((capability) =>
    capability.components.some((c) => ids.includes(c.id))
      ? { ...capability, existing: false, installations: [] }
      : capability,
  )
  await page.route("**/api/v1/cluster/capabilities", (route) =>
    route.fulfill({ json: { ...list, items } }),
  )
  await page.goto("/cluster/security")
  await expect(page.getByRole("region", { name: "Services" })).toContainText(
    "No checks for services are installed",
  )
  await expect(page.getByRole("region", { name: "Block attacks" })).toHaveCount(0)
  const offered = page.getByRole("region", { name: "Can be installed" })
  await offered.getByRole("listitem").filter({ hasText: "Falco" }).getByRole("button").click()
  await expect(page.getByRole("dialog", { name: "Falco" })).toBeVisible()
})
