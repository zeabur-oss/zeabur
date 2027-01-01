import type { NodeList, Reservation } from "../../src/api/zeabur.ts"
import { expect, test } from "../fixtures"

test("a server's page lists its services, and a service opens its own page", async ({ page }) => {
  await page.goto("/cluster/servers/vps-1")
  const services = page.getByRole("region", { name: "Running services" })
  await expect(services.getByText("2 of 3 replicas on this server").first()).toBeAttached()
  await expect(services.getByText("coredns")).toBeHidden()
  await expect(services.getByRole("link", { name: "Cluster components" })).toHaveAttribute(
    "href",
    "/cluster/components",
  )
  await services.getByRole("link", { name: "dashboard" }).click()
  await expect(page).toHaveURL(/\/projects\/analytics\/services\/Deployment\/dashboard/)
})

test.describe("with the kubectl terminal", () => {
  test.use({ demoEnv: { ZEABUR_DEMO_TOOLS: "1" } })

  test("a move names what is only on the server, and deletes scratch space only when allowed", async ({
    page,
  }) => {
    await page.goto("/cluster/servers/vps-3")
    await page.getByRole("button", { name: "Maintain", exact: true }).click()
    const drawer = page.getByRole("dialog", { name: "Maintain vps-3" })
    await expect(drawer.getByRole("radio", { name: /Keep the replicas/ })).toBeChecked()
    await expect(drawer.getByRole("button", { name: "Start maintenance" })).toBeEnabled()

    await drawer.getByRole("radio", { name: /Move the replicas/ }).click()
    await expect(drawer).toContainText(
      "data-db-0 is only on vps-3. A replica that uses it can't start",
    )
    await expect(drawer).toContainText("None of its replicas may stop now (PodDisruptionBudget")
    await expect(drawer).toContainText(/other services\s*Show names/)
    await expect(drawer).not.toContainText(/DaemonSet/)
    const command = drawer.getByText("kubectl drain vps-3")
    await expect(command).not.toContainText(/--force|--delete-emptydir-data/)
    const move = drawer.getByRole("button", { name: "Move replicas" })
    await expect(move).toBeDisabled()
    await expect(move).toHaveAccessibleDescription("Allow the deletions above first")
    await drawer.getByRole("checkbox", { name: "Delete this scratch space" }).click()
    await expect(command).toContainText("--delete-emptydir-data")
    await expect(move).toBeDisabled()
    await drawer.getByRole("checkbox", { name: "Delete this replica" }).click()
    await expect(command).toContainText("--force")
    await expect(move).toBeEnabled()

    // The terminal of the dry run is behind the drawer, so it closes and keeps what was chosen.
    await drawer.getByRole("button", { name: "Do a dry run" }).click()
    await expect(drawer).toBeHidden()
    const terminal = page.getByRole("dialog", { name: "Open a kubectl terminal for the cluster" })
    await terminal.getByRole("button", { name: "Cancel" }).click()
    await page.getByRole("button", { name: "Maintain", exact: true }).click()
    await expect(command).toContainText("--delete-emptydir-data --force")

    // Closed without a dry run, it forgets them.
    await drawer.getByRole("button", { name: "Cancel" }).click()
    await page.getByRole("button", { name: "Maintain", exact: true }).click()
    await drawer.getByRole("radio", { name: /Move the replicas/ }).click()
    await expect(command).not.toContainText(/--force|--delete-emptydir-data/)
  })
})

test("without the kubectl terminal, only a restart can be prepared", async ({ page }) => {
  await page.goto("/cluster/servers/vps-3")
  await page.getByRole("button", { name: "Maintain", exact: true }).click()
  const move = page.getByRole("radio", { name: /Move the replicas/ })
  await expect(move).toBeDisabled()
  await expect(move).toContainText("kubectl terminal")
})

test("maintenance starts and ends on the server's page", async ({ page }) => {
  await page.goto("/cluster/servers/vps-3")
  await page.getByRole("button", { name: "Maintain", exact: true }).click()
  await page.getByRole("button", { name: "Start maintenance" }).click()
  const main = page.getByRole("main")
  await expect(main.getByText("No new replicas are placed here")).toBeVisible()
  await main.getByRole("button", { name: "End maintenance" }).click()
  await page
    .getByRole("dialog", { name: "End the maintenance of vps-3" })
    .getByRole("button", { name: "End maintenance" })
    .click()
  await expect(main.getByRole("button", { name: "Maintain", exact: true })).toBeVisible()
  await expect(main.getByText("No new replicas are placed here")).toBeHidden()
})

test("a server in maintenance names what is leaving it and what waits for a server", async ({
  page,
}) => {
  const workload = { namespace: "shop", group: "apps", kind: "StatefulSet", name: "db" }
  const message = "0/3 nodes are available: 1 node(s) were unschedulable."
  await page.route("**/api/v1/cluster/nodes", async (route) => {
    if (route.request().method() !== "GET") return route.fallback()
    const response = await route.fetch()
    const body = await response.json()
    for (const node of body.items) {
      if (node.name !== "vps-3") continue
      const issues = [{ kind: "draining", health: "progress" }]
      Object.assign(node, { cordoned: true, movablePods: 2, leavingPods: 1, issues })
    }
    await route.fulfill({ response, json: body })
  })
  await page.route("**/api/v1/cluster/nodes/vps-3/drain", async (route) => {
    const service = {
      workload,
      pods: ["db-0"],
      localDisks: [],
      emptyDir: false,
      budgets: [],
      conflictingBudgets: [],
    }
    const waiting = [{ workload, pod: "db-1", message }]
    await route.fulfill({
      json: { services: [service], waiting, waitingPartial: true, errors: [] },
    })
  })
  await page.goto("/cluster/servers/vps-3")
  const main = page.getByRole("main")
  await expect(main).toContainText("2 replicas are still leaving this server.")
  await expect(main.getByText("shop/db", { exact: true })).toBeVisible()
  await expect(main).toContainText(message)
  await expect(main).toContainText("look for replicas waiting for placement in each project")
  await main.getByRole("link", { name: "View service" }).click()
  await expect(page).toHaveURL(/\/projects\/shop\/services\/StatefulSet\/db/)
})

test("a removal that stops the cluster needs a second confirmation", async ({ page }) => {
  await page.goto("/cluster/servers/vps-1")
  await page.getByRole("button", { name: "Actions for vps-1" }).click()
  await page.getByRole("menuitem", { name: "Remove server" }).click()
  const dialog = page.getByRole("dialog", { name: "Remove vps-1" })
  const remove = dialog.getByRole("button", { name: "Remove server" })
  await expect(dialog).toContainText("last control-plane server")
  await expect(remove).toBeDisabled()
  await dialog.getByRole("checkbox").click()
  await expect(remove).toBeEnabled()
})

test("a removed server leaves the cluster, whose page has the step left on the machine", async ({
  page,
}) => {
  await page.goto("/cluster/servers/vps-3")
  await page.getByRole("button", { name: "Actions for vps-3" }).click()
  await page.getByRole("menuitem", { name: "Remove server" }).click()
  const dialog = page.getByRole("dialog", { name: "Remove vps-3" })
  await expect(dialog).toContainText("shop/data-db-0")
  await dialog.getByRole("checkbox").click()
  await dialog.getByRole("button", { name: "Remove server" }).click()
  await expect(page).toHaveURL(/\/cluster$/)
  const step = page.getByRole("dialog", { name: "One step left" })
  await expect(step).toContainText("sudo zeatend uninstall")
  await expect(step).toContainText("k3s-agent-uninstall.sh")
  const left = (await (await page.request.get("/api/v1/cluster/nodes")).json()) as NodeList
  expect(left.items.map((node) => node.name)).toEqual(["vps-1", "vps-2"])
})

test("reserving a server says what restarts, and does what the review shows", async ({ page }) => {
  await page.goto("/cluster/servers/vps-3")
  const settings = page.getByRole("region", { name: "Settings" })
  await settings.getByRole("button", { name: "Edit: Who can use it" }).click()
  const drawer = page.getByRole("dialog", { name: "Who can use vps-3" })
  await expect(drawer.getByRole("button", { name: "Review changes" })).toBeDisabled()
  await drawer.getByRole("radio", { name: /Only chosen services/ }).click()
  await expect(drawer).not.toContainText(/taint|toleration/i)
  await expect(drawer.getByRole("checkbox", { name: /^demo-worker/ })).toBeDisabled()
  const alerts = drawer.getByRole("checkbox", { name: /^alerts/ })
  await drawer.getByRole("button", { name: "Clear all" }).click()
  await expect(alerts).not.toBeChecked()
  await drawer.getByRole("button", { name: "Select all" }).click()
  await expect(alerts).toBeChecked()
  await alerts.click()
  await expect(drawer).toContainText("keep the replicas that already run here")

  const planned = page.waitForResponse("**/nodes/vps-3/reservation/plan")
  await drawer.getByRole("button", { name: "Review changes" }).click()
  const { writes } = await (await planned).json()
  const review = page.getByRole("dialog", { name: "Changes to vps-3" })
  const entry = (title: RegExp) => review.getByText(title).locator("..")
  await entry(/stop for a short time/)
    .getByRole("button", { name: /more$/ })
    .click()
  await expect(entry(/stop for a short time/)).toContainText("shop/db")
  await expect(review).not.toContainText("analytics/alerts")
  await expect(entry(/System parts/)).toContainText("kube-system/metrics-server")
  await expect(entry(/System parts/)).toContainText("sites whose domain points to this server")
  await review.getByRole("button", { name: "Back" }).click()
  await expect(drawer.getByRole("checkbox", { name: /^alerts/ })).not.toBeChecked()
  await drawer.getByRole("button", { name: "Review changes" }).click()
  const sent = page.waitForRequest("**/api/v1/cluster/settings/apply")
  await review.getByRole("button", { name: "Apply" }).click()
  await expect(review).toBeHidden()
  const setting = { type: "nodeReservation", node: "vps-3" }
  expect((await sent).postDataJSON()).toEqual({ setting, writes })
  const answer = await page.request.get("/api/v1/cluster/nodes/vps-3/reservation")
  const { services } = (await answer.json()) as Reservation
  const allowed = services.filter((s) => s.allowed).map((s) => s.workload.name)
  expect(allowed).toContain("enricher")
  expect(allowed).not.toContain("alerts")
})

test("a service left out of a reserved server is named, and the server opens again", async ({
  page,
}) => {
  await page.goto("/cluster/servers/vps-2")
  const settings = page.getByRole("region", { name: "Settings" })
  const edit = settings.getByRole("button", { name: "Edit: Who can use it" })
  const review = page.getByRole("dialog", { name: "Changes to vps-2" })
  const drawer = page.getByRole("dialog", { name: "Who can use vps-2" })
  const chosen = drawer.getByRole("checkbox", { name: /^web/ }).first()
  await edit.click()
  await page.getByRole("radio", { name: /Only chosen services/ }).click()
  await page.getByRole("combobox", { name: "Add a service" }).fill("web")
  await page.getByRole("option", { name: /^web/ }).first().click()
  await expect(chosen).toBeChecked()
  await page.getByRole("button", { name: "Review changes" }).click()
  await review.getByRole("button", { name: "Apply" }).click()
  await expect(settings).toContainText("Reserved for collector")

  await edit.click()
  await expect(chosen).toBeChecked()
  await chosen.click()
  await page.getByRole("button", { name: "Review changes" }).click()
  await expect(review).toContainText("1 service can no longer use it")
  await review.getByRole("button", { name: "Back" }).click()
  await page.getByRole("button", { name: "Cancel" }).click()

  // Opening it needs no list of services.
  await page.route("**/nodes/vps-2/reservation", (route) => route.abort())
  await page.reload()
  await edit.click()
  await page.getByRole("radio", { name: /All services/ }).click()
  await page.getByRole("button", { name: "Review changes" }).click()
  await expect(review).toContainText("nothing restarts")
  await review.getByRole("button", { name: "Apply" }).click()
  await expect(settings).toContainText("All services")
})

test("a database cleared on the server that has its disk is named first", async ({ page }) => {
  await page.goto("/cluster/servers/vps-3")
  const settings = page.getByRole("region", { name: "Settings" })
  const edit = settings.getByRole("button", { name: "Edit: Who can use it" })
  const review = page.getByRole("dialog", { name: "Changes to vps-3" })
  await edit.click()
  await page.getByRole("radio", { name: /Only chosen services/ }).click()
  const db = page.locator("label").filter({ hasText: /^dbshop/ })
  await db.click()
  await page.getByRole("button", { name: "Review changes" }).click()
  await expect(review).toContainText("1 service can't start again after its next restart")
  await review.getByRole("button", { name: "Back" }).click()
  await db.click()
  await page.getByRole("button", { name: "Review changes" }).click()
  await review.getByRole("button", { name: "Apply" }).click()
  await expect(settings).toContainText("Reserved for")

  await edit.click()
  await expect(page.getByText("Services you don't choose keep")).toBeHidden()
  await db.click()
  await page.getByRole("button", { name: "Review changes" }).click()
  await expect(review).toContainText("1 service stops and can't start again")
  await expect(review).toContainText("shop/db")
  await expect(review).not.toContainText("can no longer use it")
  await expect(review).not.toContainText("System parts")
})

test("a label of another server is added with one click, and removed", async ({ page }) => {
  await page.goto("/cluster/servers/vps-1")
  const settings = page.getByRole("region", { name: "Settings" })
  const edit = settings.getByRole("button", { name: "Edit: Labels" })
  const drawer = page.getByRole("dialog", { name: "Labels for vps-1" })
  await edit.click()
  await drawer.getByRole("button", { name: "Add disk=ssd" }).click()
  await drawer.getByRole("button", { name: "Add a label" }).click()
  await drawer.getByRole("textbox", { name: "Name of label 2" }).fill("-rack")
  await expect(drawer.getByRole("alert")).toContainText("start and end with a letter or digit")
  await drawer.getByRole("button", { name: "Remove label 2" }).click()
  await drawer.getByRole("button", { name: "Save labels" }).click()
  await expect(settings).toContainText("disk=ssd")

  await edit.click()
  await drawer.getByRole("button", { name: "Remove label 1" }).click()
  await drawer.getByRole("button", { name: "Save labels" }).click()
  await expect(settings).toContainText("No labels.")
})

test("a disconnected server shows last measurements and unclassified services when it can't list projects", async ({
  page,
}) => {
  await page.route("**/api/v1/cluster/nodes", async (route) => {
    if (route.request().method() !== "GET") return route.fallback()
    const response = await route.fetch()
    const json = await response.json()
    const node = json.items.find((n: { name: string }) => n.name === "vps-1")
    node.conditions = [{ type: "Ready", status: "Unknown" }]
    node.issues = [{ kind: "notReady", health: "fail" }]
    await route.fulfill({ response, json })
  })
  let pods = true
  await page.route("**/api/v1/cluster/nodes/vps-1/services", async (route) => {
    const response = await route.fetch()
    const json = await response.json()
    json.errors = (pods ? ["namespaces"] : ["namespaces", "pods"]).map((kind) => ({
      code: 403,
      reason: "Forbidden",
      message: kind,
      details: { kind },
    }))
    if (pods) for (const item of json.items) item.project = false
    else {
      json.items = []
      json.podScan = "unreadable"
    }
    await route.fulfill({ response, json })
  })
  await page.goto("/cluster/servers/vps-1")
  const services = page.getByRole("region", { name: "Services assigned to this server" })
  await expect(
    page.getByText("Usage shows the last measurements this server reported."),
  ).toBeVisible()
  await expect(services.getByText("geoip", { exact: true })).toBeVisible()
  await expect(services).toContainText("the projects that services belong to")
  await expect(services).not.toContainText(/No project services|outside projects/)
  pods = false
  await page.reload()
  await expect(services).toContainText("needs more permissions")
  await expect(services).not.toContainText(/No project services|Only services from projects/)
})

test("without Zeabur Builder, a server can't be kept for builds", async ({ page }) => {
  await page.goto("/cluster/servers/vps-3")
  const answered = page.waitForResponse("**/nodes/vps-3/reservation")
  await page.getByRole("button", { name: "Edit: Who can use it" }).click()
  await answered
  await expect(page.getByRole("radio", { name: /Only chosen services/ })).toBeVisible()
  await expect(page.getByRole("radio", { name: /Only for builds/ })).toBeHidden()
})

test.describe("with Zeabur Builder", () => {
  test.use({ demoEnv: { ZEABUR_DEMO_BUILDER: "1" } })

  test("a server takes only builds until it is opened again", async ({ page }) => {
    await page.goto("/cluster/servers/vps-3")
    const settings = page.getByRole("region", { name: "Settings" })
    const edit = settings.getByRole("button", { name: "Edit: Who can use it" })
    const drawer = page.getByRole("dialog", { name: "Who can use vps-3" })
    const review = page.getByRole("dialog", { name: "Changes to vps-3" })
    await edit.click()
    await drawer.getByRole("radio", { name: /Only for builds/ }).click()
    await expect(drawer.getByRole("region", { name: "Services still running here" })).toContainText(
      "analytics/alerts",
    )
    await drawer.getByRole("button", { name: "Review changes" }).click()
    await expect(review).toContainText("Builds move to vps-3")
    await expect(review).toContainText("starts without a cache")
    await expect(review).toContainText("can't start again after")
    await review.getByRole("button", { name: "Apply" }).click()
    await expect(settings).toContainText("Only for builds")

    await edit.click()
    await expect(drawer.getByRole("button", { name: "Review changes" })).toBeDisabled()
    await drawer.getByRole("radio", { name: /All services/ }).click()
    await drawer.getByRole("button", { name: "Review changes" }).click()
    await expect(review).toContainText("Services can start on vps-3 again")
    await expect(review).toContainText("Builds can run on any server again")
    await review.getByRole("button", { name: "Apply" }).click()
    await expect(settings).toContainText("All services")
  })

  test("a build shows the server it runs on", async ({ page }) => {
    await page.goto("/projects/blog/services/Deployment/docs?tab=deployments")
    await expect(page.getByRole("main").getByText("on vps-2").first()).toBeVisible()
  })
})
