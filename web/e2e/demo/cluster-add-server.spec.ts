import type { Page } from "@playwright/test"

import { expect, test } from "../fixtures"

const drawer = (page: Page) => page.getByRole("dialog", { name: "Add server" })

type Node = { id: string; name: string; roles: string[]; issues: unknown[] }

const without = (roles: string[], role: string) => roles.filter((r) => r !== role)

/** Changes the list of servers. */
async function nodes(page: Page, change: (items: Node[]) => Node[]) {
  await page.route("**/api/v1/cluster/nodes", async (route) => {
    if (route.request().method() !== "GET") return route.fallback()
    const response = await route.fetch()
    const answer: { items: Node[] } = await response.json()
    await route.fulfill({ response, json: { ...answer, items: change(answer.items) } })
  })
}

/** Changes what the cluster says about itself. */
async function cluster(page: Page, distribution: string | undefined) {
  await page.route("**/api/v1/cluster", async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), distribution } })
  })
}

test("a person adds a worker with the commands for their two servers", async ({ page }) => {
  await page.goto("/cluster")
  await page.getByRole("button", { name: "Add server" }).click()
  await expect(drawer(page)).toContainText("Waiting for the new server to join")
  await drawer(page)
    .getByRole("textbox", { name: "SSH address of vps-1" })
    .fill("root@203.0.113.10")
  const next = drawer(page).getByRole("textbox", { name: "SSH address of the new server" })
  await next.fill("root@203.0.113.20;reboot")
  await expect(drawer(page)).toContainText("Enter an address such as")
  await expect(drawer(page)).not.toContainText("reboot |")
  await expect(drawer(page).getByRole("listitem").filter({ hasText: "node join" })).toContainText(
    "ssh root@203.0.113.10 sudo zeatend node add | ssh root@NEW_SERVER sudo zeatend node join",
  )
  await next.fill("root@203.0.113.20")
  await expect(drawer(page)).toContainText("ssh root@203.0.113.20 sudo zeatend apply")
})

test("a second server that manages a K3s cluster on SQLite needs the move to etcd first", async ({
  page,
}) => {
  await nodes(page, (items) =>
    items.map((node) => ({ ...node, roles: without(node.roles, "etcd") })),
  )
  await page.goto("/cluster")
  await page.getByRole("button", { name: "Add server" }).click()
  await expect(drawer(page)).not.toContainText("2379")
  await drawer(page).getByRole("radio", { name: "Run services and manage the cluster" }).click()
  await expect(drawer(page)).toContainText("Move the cluster's data to etcd first")
  await expect(drawer(page)).toContainText("node add --role server")
  await expect(drawer(page)).toContainText(
    "Between the servers that manage the cluster: TCP 2379, 2380",
  )
  await expect(drawer(page)).toContainText("the new one included: TCP 6443")
})

test("an agent gets a prompt with the addresses instead", async ({ page }) => {
  await page.goto("/cluster")
  await page.getByRole("button", { name: "Add server" }).click()
  await drawer(page).getByRole("button", { name: "AI agent" }).click()
  await drawer(page).getByRole("textbox", { name: "SSH address of the new server" }).fill("vps-4")
  await expect(drawer(page)).toContainText("New server: vps-4")
  await expect(drawer(page)).not.toContainText("zeatend node join")
})

test("a cluster that Zeatend did not set up gets its own instructions", async ({ page }) => {
  await cluster(page, "rke2")
  await page.goto("/cluster")
  await page.getByRole("button", { name: "Add server" }).click()
  await expect(drawer(page)).toContainText("9345")
  await drawer(page).getByRole("button", { name: "Not set up by Zeatend" }).click()
  await expect(drawer(page).getByRole("link", { name: "Add a server to RKE2" })).toBeVisible()
  await expect(drawer(page)).not.toContainText("zeatend node")
})

test("a cluster of a provider shows no commands", async ({ page }) => {
  await cluster(page, undefined)
  await page.goto("/cluster")
  await page.getByRole("button", { name: "Add server" }).click()
  await expect(drawer(page)).toContainText("the provider's console")
  await expect(drawer(page).getByRole("textbox")).toHaveCount(0)
})

test("the drawer sees the new server start, then says what comes next", async ({ page }) => {
  await page.clock.install()
  let joined: "no" | "starting" | "ready" = "no"
  await nodes(page, (items) => {
    const like = items.find((node) => node.name === "vps-3")
    if (!like || joined === "no") return items
    const issues =
      joined === "ready" ? [] : [{ id: "vps-4/notReady", kind: "notReady", health: "fail" }]
    return [...items, { ...like, id: "vps-4", name: "vps-4", issues }]
  })
  await page.goto("/cluster")
  await page.getByRole("button", { name: "Add server" }).click()
  await expect(drawer(page)).toContainText("Waiting for the new server to join")
  joined = "starting"
  await page.clock.runFor(31_000)
  await expect(drawer(page)).toContainText("vps-4 has joined and is starting")
  joined = "ready"
  await page.clock.runFor(31_000)
  await expect(drawer(page)).toContainText("vps-4 has joined the cluster")
  await expect(drawer(page)).toContainText("Revoke the join token")
  await drawer(page).getByRole("link", { name: "View vps-4" }).click()
  await expect(page).toHaveURL(/\/cluster\/servers\/vps-4$/)
})
