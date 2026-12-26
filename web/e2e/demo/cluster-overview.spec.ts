import { expect, test } from "../fixtures"

test("a server with several problems is one row that names them all", async ({ page }) => {
  await page.goto("/cluster")
  const attention = page.getByRole("region", { name: "Needs attention" })
  const row = attention.getByRole("listitem").filter({ hasText: "vps-1" })
  await expect(row).toHaveCount(1)
  await expect(row).toContainText("88%")
  await expect(row).toContainText("169% of memory is reserved")
  await expect(row).toContainText("105% of CPU is reserved")
  await row.getByRole("link", { name: "View vps-1" }).click()
  await expect(page.getByRole("heading", { level: 1, name: "vps-1" })).toBeVisible()
})

test.describe("with the kubectl terminal", () => {
  test.use({ demoEnv: { ZEABUR_DEMO_TOOLS: "1" } })

  test("a server's page, terminal and menu are each reached with the keyboard", async ({
    page,
  }) => {
    await page.goto("/cluster")
    const card = page
      .getByRole("list", { name: "Servers" })
      .getByRole("listitem")
      .filter({ hasText: "vps-3" })
    const link = card.getByRole("link", { name: "vps-3" })
    // The button shows once the page knows that the person is an administrator.
    const shell = card.getByRole("button", { name: "Server terminal on vps-3" })
    await expect(shell).toBeVisible()
    await link.focus()
    await page.keyboard.press("Tab")
    await expect(shell).toBeFocused()
    await page.keyboard.press("Enter")
    await expect(page.getByRole("region", { name: "Terminal" })).toContainText("root@vps-3:~#")

    await card.getByRole("button", { name: "Server terminal on vps-3" }).focus()
    await page.keyboard.press("Tab")
    await expect(card.getByRole("button", { name: "Actions for vps-3" })).toBeFocused()
    await page.keyboard.press("Enter")
    await page.getByRole("menuitem", { name: "View YAML" }).click()
    await expect(page.getByRole("dialog", { name: "YAML of vps-3" })).toContainText("kind: Node")
    await page.keyboard.press("Escape")
    await expect(page.getByRole("dialog")).toBeHidden()
    await expect(page).toHaveURL(/\/cluster$/)

    await link.focus()
    await page.keyboard.press("Enter")
    await expect(page).toHaveURL(/\/cluster\/servers\/vps-3$/)
  })
})

test("the list of servers stays chosen after a reload", async ({ page }) => {
  await page.goto("/cluster")
  await page.getByRole("tab", { name: "List" }).click()
  await page.reload()
  await expect(page.getByRole("tab", { name: "List" })).toHaveAttribute("aria-selected", "true")
  const servers = page.getByRole("list", { name: "Servers" })
  await expect(servers.getByRole("button", { name: "Server terminal on vps-1" })).toBeVisible()
})

test("a figure that was not read is not zero", async ({ page }) => {
  await page.route("**/api/v1/cluster/nodes", async (route) => {
    if (route.request().method() !== "GET") return route.fallback()
    const response = await route.fetch()
    const answer = await response.json()
    for (const node of answer.items) delete node.disk
    await route.fulfill({ response, json: answer })
  })
  await page.goto("/cluster/servers/vps-3")
  const main = page.getByRole("main")
  await expect(main.getByText("Not read").first()).toBeAttached()
  await expect(main.getByText("0%", { exact: true })).toHaveCount(0)
})

test("a project's bar is its share of the whole cluster", async ({ page }) => {
  await page.goto("/cluster")
  const usage = page.getByRole("region", { name: "Project usage" })
  // The largest project uses a sixth of the memory: 2.8 of 17.5 GiB.
  await expect(usage.getByRole("listitem").filter({ hasText: "analytics" })).toContainText("16%")
  await expect(usage).toContainText("Not in use")
})

test("without measurements the resource switch shows reservations and still opens a project", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await page.route("**/api/v1/cluster/usage", async (route) => {
    const response = await route.fetch()
    const data = await response.json()
    data.usageError = { code: 503, reason: "Unavailable", message: "No measurements" }
    for (const item of data.items) delete item.usage
    await route.fulfill({ response, json: data })
  })
  await page.goto("/cluster")
  const usage = page.getByRole("region", { name: "Project usage" })
  await expect(usage).toContainText("The rows show what replicas reserve.")
  await usage.getByRole("button", { name: "CPU", exact: true }).click()
  const project = usage.getByRole("listitem").filter({ hasText: "analytics" })
  await expect(project).toContainText(/cores?/)
  await usage.getByRole("button", { name: "Memory", exact: true }).click()
  await expect(project).toContainText(/(MiB|GiB)/)
  await project.getByRole("button", { name: "Services of analytics" }).click()
  await expect(
    project.getByRole("list", { name: "Services" }).getByRole("link").first(),
  ).toBeVisible()
})

test("a server that is not in the cluster says so", async ({ page }) => {
  await page.goto("/cluster/servers/gone")
  await expect(page.getByText("The cluster has no server named gone.")).toBeVisible()
})

test("project usage tells a failed read from an empty sample", async ({ page }) => {
  let code = 500
  await page.route("**/api/v1/projects/analytics/usage", async (route) => {
    if (code === 500) return route.fulfill({ status: 500, json: {} })
    const pods = code
      ? { error: { code, reason: "Unavailable", message: "No metrics" } }
      : { items: [] }
    await route.fulfill({ json: { pods } })
  })
  for (const [status, text] of [
    [500, "Couldn't read usage"],
    [403, "You don't have permission to view usage"],
    [404, "Metrics Server isn't installed"],
    [503, "Couldn't read usage"],
    [0, "No sample"],
  ] as const) {
    code = status
    await page.goto("/cluster")
    const usage = page.getByRole("region", { name: "Project usage" })
    await usage.getByRole("button", { name: "Services of analytics" }).click()
    await expect(usage).toContainText(text)
    if (status) await expect(usage).not.toContainText("No sample")
  }
})
