import type { Page } from "@playwright/test"

import type { NodeList, Reservation } from "../../src/api/zeabur.ts"
import { expect, test } from "../fixtures"

test("a server's page lists its services, and a service opens its own page", async ({ page }) => {
  await page.goto("/cluster/servers/vps-1")
  const services = page.getByRole("region", { name: "Running services" })
  await expect(services.getByText("2 of 3 replicas on this server").first()).toBeAttached()
  await expect(services.getByText("coredns")).toBeHidden()
  await services.getByRole("button", { name: /outside projects/ }).click()
  await expect(services.getByText("coredns")).toBeVisible()
  await services.getByRole("link", { name: "clickhouse" }).click()
  await expect(page).toHaveURL(/\/projects\/analytics\/services\/StatefulSet\/clickhouse/)
})

test.describe("with the kubectl terminal", () => {
  test.use({ demoEnv: { ZEABUR_DEMO_TOOLS: "1" } })

  test("a move names what it stops and what cannot move, and shows its command", async ({
    page,
  }) => {
    await page.goto("/cluster/servers/vps-3")
    await page.getByRole("button", { name: "Maintain", exact: true }).click()
    const drawer = page.getByRole("dialog", { name: "Maintain vps-3" })
    await expect(drawer.getByRole("radio", { name: /Keep the replicas/ })).toBeChecked()
    await expect(drawer.getByRole("button", { name: "Start maintenance" })).toBeEnabled()

    await drawer.getByRole("radio", { name: /Move the replicas/ }).click()
    await expect(drawer).toContainText("Its disk data-db-0 is only on vps-3.")
    await expect(drawer).toContainText("cannot lose its only replica")
    await expect(drawer).toContainText("analytics/collector")
    await expect(drawer).not.toContainText(/DaemonSet|PodDisruptionBudget/)
    const command = drawer.getByText("kubectl drain vps-3")
    await expect(command).not.toContainText("--force")
    await drawer.getByRole("button", { name: "Change options" }).click()
    await drawer.getByRole("checkbox", { name: /no controller manages/ }).click()
    await expect(command).toContainText("--force")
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

/** Shows vps-3 in maintenance, with `pinned` replicas whose data is only on it. */
async function inMaintenance(page: Page, pinned: number) {
  await page.route("**/api/v1/cluster/nodes", async (route) => {
    if (route.request().method() !== "GET") return route.fallback()
    const response = await route.fetch()
    const body = await response.json()
    for (const node of body.items)
      if (node.name === "vps-3")
        Object.assign(node, {
          issues: [{ kind: "maintenance", health: "idle" }],
          pinnedPods: pinned,
        })
    await route.fulfill({ response, json: body })
  })
}

test("a server in maintenance can be turned off when no replica stays", async ({ page }) => {
  await inMaintenance(page, 0)
  await page.goto("/cluster/servers/vps-3")
  await expect(page.getByRole("main")).toContainText("You can turn the server off or remove it.")
})

test("a server in maintenance names the replicas that stop with it", async ({ page }) => {
  await inMaintenance(page, 1)
  await page.goto("/cluster/servers/vps-3")
  await expect(page.getByRole("main")).toContainText("It stops while the server is off.")
  await expect(page.getByRole("main")).not.toContainText("You can turn the server off")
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
  await expect(dialog).toContainText("shop/db")
  await dialog.getByRole("checkbox").click()
  await dialog.getByRole("button", { name: "Remove server" }).click()
  await expect(page).toHaveURL(/\/cluster$/)
  const step = page.getByRole("dialog", { name: "One step left" })
  await expect(step).toContainText("sudo zeatend uninstall")
  await expect(step).toContainText("k3s-agent-uninstall.sh")
  const left = (await (await page.request.get("/api/v1/cluster/nodes")).json()) as NodeList
  expect(left.items.map((node) => node.name)).toEqual(["vps-1", "vps-2"])
})

test("reserving a server says what stops, and does what the review shows", async ({ page }) => {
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
  await drawer.getByRole("radio", { name: /Move out now/ }).click()

  const planned = page.waitForResponse("**/nodes/vps-3/reservation/plan")
  await drawer.getByRole("button", { name: "Review changes" }).click()
  const { writes } = await (await planned).json()
  const review = page.getByRole("dialog", { name: "Changes to vps-3" })
  const entry = (title: RegExp) => review.getByText(title).locator("..")
  await entry(/stop for a short time/)
    .getByRole("button", { name: /more$/ })
    .click()
  await expect(entry(/stop for a short time/)).toContainText("shop/db")
  await expect(entry(/moves out now/)).toContainText("analytics/alerts")
  await expect(entry(/removed for good/)).toContainText("lab/debug-toolbox")
  await expect(entry(/System parts/)).toContainText("kube-system/metrics-server")
  await expect(entry(/System parts/)).toContainText("Sites whose domain points to this server")
  await review.getByRole("button", { name: "Back" }).click()
  await expect(drawer.getByRole("checkbox", { name: /^alerts/ })).not.toBeChecked()
  await drawer.getByRole("button", { name: "Review changes" }).click()
  const sent = page.waitForRequest("**/nodes/vps-3/reservation/apply")
  await review.getByRole("button", { name: "Apply" }).click()
  await expect(review).toBeHidden()
  expect((await sent).postDataJSON()).toEqual({ writes })
  const answer = await page.request.get("/api/v1/cluster/nodes/vps-3/reservation")
  const { reserved, now, services } = (await answer.json()) as Reservation
  expect({ reserved, now }).toEqual({ reserved: true, now: true })
  const allowed = services.filter((s) => s.allowed).map((s) => s.workload.name)
  expect(allowed).toContain("collector")
  expect(allowed).not.toContain("alerts")
})

test("a service that starts nowhere else is named before the server is reserved", async ({
  page,
}) => {
  await page.goto("/cluster/servers/vps-3")
  const settings = page.getByRole("region", { name: "Settings" })
  await settings.getByRole("button", { name: "Edit: Who can use it" }).click()
  await page.getByRole("radio", { name: /Only chosen services/ }).click()
  await page.getByRole("button", { name: "Clear all" }).click()
  await page.getByRole("button", { name: "Review changes" }).click()
  const review = page.getByRole("dialog", { name: "Changes to vps-3" })
  const stuck = review.getByText(/can't move to other servers/).locator("..")
  await expect(stuck).toContainText("shop/db")
  const apply = review.getByRole("button", { name: "Apply" })
  await expect(apply).toBeDisabled()
  await review.getByRole("checkbox", { name: /may not start again/ }).click()
  await expect(apply).toBeEnabled()
})

test("a server is reserved and opened to every service again", async ({ page }) => {
  await page.goto("/cluster/servers/vps-2")
  const settings = page.getByRole("region", { name: "Settings" })
  const edit = settings.getByRole("button", { name: "Edit: Who can use it" })
  const review = page.getByRole("dialog", { name: "Changes to vps-2" })
  await edit.click()
  await page.getByRole("radio", { name: /Only chosen services/ }).click()
  await page.getByRole("button", { name: "Review changes" }).click()
  await review.getByRole("button", { name: "Apply" }).click()
  await expect(settings).toContainText("Reserved, with no service chosen yet")

  await edit.click()
  await page.getByRole("radio", { name: /All services/ }).click()
  await page.getByRole("button", { name: "Review changes" }).click()
  await expect(review).toContainText("Nothing restarts")
  await review.getByRole("button", { name: "Apply" }).click()
  await expect(settings).toContainText("All services")
})

test("a label of another server is added with one click, and removed", async ({ page }) => {
  await page.goto("/cluster/servers/vps-1")
  const settings = page.getByRole("region", { name: "Settings" })
  const edit = settings.getByRole("button", { name: "Edit: Labels" })
  const drawer = page.getByRole("dialog", { name: "Labels of vps-1" })
  await edit.click()
  await drawer.getByRole("button", { name: "Add disk=ssd" }).click()
  await drawer.getByRole("button", { name: "Add a label" }).click()
  await drawer.getByRole("textbox", { name: "Name of label 2" }).fill("-rack")
  await expect(drawer.getByRole("alert")).toContainText("begin and end with a letter or digit")
  await drawer.getByRole("button", { name: "Remove label 2" }).click()
  await drawer.getByRole("button", { name: "Save labels" }).click()
  await expect(settings).toContainText("disk=ssd")

  await edit.click()
  await drawer.getByRole("button", { name: "Remove label 1" }).click()
  await drawer.getByRole("button", { name: "Save labels" }).click()
  await expect(settings).toContainText("No labels.")
})
