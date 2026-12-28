import { expect, test } from "../fixtures"

test("a server with several problems is one row that names them all", async ({ page }) => {
  await page.goto("/cluster")
  const attention = page.getByRole("region", { name: "Needs attention" })
  const row = attention.getByRole("listitem").filter({ hasText: "vps-1" })
  await expect(row).toHaveCount(1)
  await expect(row).toContainText("88%")
  await expect(row).toContainText(/\d+% of memory is reserved/)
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
  await expect(servers.getByRole("button", { name: "Actions for vps-1" })).toBeVisible()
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
  // The largest project uses about a seventh of the memory.
  await expect(usage.getByRole("listitem").filter({ hasText: "analytics" })).toContainText("15%")
  // One server has no reading.
  await expect(usage).not.toContainText("Not in use")
})

test("a server that is not in the cluster says so", async ({ page }) => {
  await page.goto("/cluster/servers/gone")
  await expect(page.getByText("The cluster has no server named gone.")).toBeVisible()
})

test.describe("with Longhorn", () => {
  test.use({ demoEnv: { ZEABUR_DEMO_LONGHORN: "1" } })

  test("reviewing a suggestion fills in the setting without saving", async ({ page }) => {
    await page.goto("/cluster")
    await expect(page.getByText(/Longhorn keeps 1 copy of each new volume/)).toBeVisible()
    await page.getByRole("link", { name: "Review setting" }).click()
    const copies = page.getByRole("textbox", { name: "Copies of each volume" })
    await expect(copies).toHaveValue("2")
    await expect(copies).toBeFocused()
    expect(new URL(page.url()).searchParams.has("value")).toBe(false)
    await page.reload()
    await expect(copies).toHaveValue("2")
    await page.keyboard.press("Escape")
    await expect(page.getByRole("dialog")).toBeHidden()
    await page.goto("/cluster")
    await expect(page.getByText(/Longhorn keeps 1 copy of each new volume/)).toBeVisible()
  })

  test("a link cannot supply a missing suggestion", async ({ page }) => {
    await page.route("**/api/v1/cluster/gaps", (route) =>
      route.fulfill({ json: { items: [], errors: [] } }),
    )
    await page.goto("/cluster/components?component=longhorn&input=defaultReplicaCount&value=3")
    const copies = page.getByRole("textbox", { name: "Copies of each volume" })
    await expect(copies).toHaveAttribute("placeholder", "1")
    await expect(copies).toHaveValue("")
  })

  test("readers see who can change the setting", async ({ page }) => {
    await page.route("**/api/v1/account/cluster-admin", (route) =>
      route.fulfill({ json: { allowed: false } }),
    )
    await page.goto("/cluster")
    const section = page.getByRole("region", { name: "Suggestions" })
    await expect(section).toContainText("1 → 2")
    await expect(section).toContainText("Ask a cluster administrator.")
    await expect(section.getByRole("link", { name: "Review setting" })).toBeHidden()
  })

  test("a finished install leaves the suggestion open to review", async ({ page }) => {
    await page.goto("/cluster/components?component=longhorn")
    const copies = page.getByRole("textbox", { name: "Copies of each volume" })
    await expect(copies).toHaveAttribute("placeholder", "1")
    const plan = await page.request
      .post("/api/v1/cluster/components/longhorn/plan", {
        data: { action: "install" },
      })
      .then((response) => response.json())
    await page.route("**/components/longhorn/apply", async (route) => {
      await page.getByRole("dialog").waitFor({ state: "hidden" })
      const progress = { ...plan.progress, verdict: "done", next: undefined, continues: false }
      const installed = { ...plan, next: undefined, done: true, progress }
      await route.fulfill({ json: { plan: installed, written: [] } })
    })
    await page.getByRole("dialog").getByRole("button", { name: "Continue" }).click()
    await expect(page.getByRole("dialog").getByRole("status")).toContainText("You can close this")
    await page.keyboard.press("Escape")
    await expect(page.getByRole("dialog")).toBeHidden()
    await expect(page.getByRole("status").filter({ hasText: "Installed" })).toBeVisible()
    await page.getByRole("tab", { name: "Overview" }).click()
    await page.getByRole("link", { name: "Review setting" }).click()
    await expect(copies).toHaveValue("2")
  })

  test("confirming a conflict sends the same copies again", async ({ page }) => {
    await page.goto("/cluster")
    await page.getByRole("link", { name: "Review setting" }).click()
    await expect(page.getByRole("textbox", { name: "Copies of each volume" })).toHaveValue("2")
    const requests: unknown[] = []
    await page.route("**/components/longhorn/plan", async (route) => {
      requests.push(route.request().postDataJSON().values)
      const response = await route.fetch()
      const plan = await response.json()
      plan.done = false
      plan.steps.at(-1).writes.push({
        kind: "HelmChart",
        name: "longhorn",
        namespace: "kube-system",
        conflicts: [{ field: ".spec.version", manager: "kubectl", controller: false }],
      })
      await route.fulfill({ response, json: plan })
    })
    await page.getByRole("button", { name: "Continue" }).click()
    await page.getByRole("button", { name: "Use Zeabur OSS settings" }).click()
    const values = {
      longhorn: { releases: { longhorn: { defaultSettings: { defaultReplicaCount: 2 } } } },
    }
    await expect.poll(() => requests).toEqual([values, values])
  })
})

test("a refused suggestion read stays visible without findings", async ({ page }) => {
  const errors = [{ code: 403, details: { kind: "helmchartconfigs", group: "helm.cattle.io" } }]
  await page.route("**/api/v1/cluster/gaps", (route) =>
    route.fulfill({ json: { items: [], errors } }),
  )
  await page.goto("/cluster")
  await expect(page.getByRole("region", { name: "Suggestions" })).toContainText(
    "cluster component settings",
  )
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
