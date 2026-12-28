import { expect, test } from "../fixtures"

// The services table of a project with many services (`analytics`) and of a small one (`shop`).

test("a project with many services can be searched and filtered by type", async ({ page }) => {
  await page.goto("/projects/analytics?view=list")
  const table = page.getByRole("table", { name: "Services" })
  const link = (name: string) => table.getByRole("link", { name, exact: true })
  const search = page.getByRole("searchbox", { name: "Search by name, image, domain, or server" })

  await expect(search).toBeVisible()
  await page.keyboard.press("/")
  await expect(search).toBeFocused()
  await expect(search).toHaveJSProperty("placeholder", "")
  await search.fill("StatefulSet")
  await expect(link("clickhouse")).toBeVisible()
  await expect(link("dashboard")).toHaveCount(0)
  await expect(page).toHaveURL(/q=StatefulSet/)
  await search.press("Escape")
  await expect(search).toHaveValue("")
  await expect(page).not.toHaveURL(/q=/)
  await expect(link("dashboard")).toBeVisible()

  await page.getByRole("combobox", { name: "Type" }).click()
  await page.getByRole("option", { name: "With a domain" }).click()
  await expect(page).toHaveURL(/type=domain/)
  await expect(link("dashboard")).toBeVisible()
  await expect(link("clickhouse")).toHaveCount(0)

  await search.fill("no-such-service")
  await expect(table).toHaveCount(0)
  await expect(page.getByText("No services match")).toBeVisible()
  await page.getByRole("button", { name: "Clear filters" }).click()
  await expect(page).not.toHaveURL(/type=|q=/)
  await expect(search).toHaveValue("")
  await expect(table).toBeVisible()
})

test("the first rows show, and a button lists the rest", async ({ page }) => {
  await page.goto("/projects/analytics?view=list&sort=name")
  const table = page.getByRole("table", { name: "Services" })
  const last = table.getByRole("link", { name: "warehouse-sync", exact: true })
  await expect(table).toBeVisible()
  await expect(last).toHaveCount(0)
  await page.getByRole("button", { name: /^Show \d+ more services$/ }).click()
  await expect(last).toBeVisible()
})

test("headers sort, and a number starts from the largest", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 })
  await page.goto("/projects/analytics?view=list")
  const table = page.getByRole("table", { name: "Services" })
  await expect(table.getByRole("columnheader", { name: "Status" })).toHaveAttribute(
    "aria-sort",
    "ascending",
  )
  await expect(table.getByRole("columnheader", { name: "Restarts" })).toBeVisible()

  const memory = table.getByRole("columnheader", { name: "Memory" })
  await memory.getByRole("button").press("Enter")
  await expect(memory).toHaveAttribute("aria-sort", "descending")
  await memory.getByRole("button").press("Enter")
  await expect(memory).toHaveAttribute("aria-sort", "ascending")
  await expect(page).toHaveURL(/sort=memory&desc=true/)
})

test("a phone picks the number to sort by and reads it under the state", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto("/projects/analytics?view=list")
  const table = page.getByRole("table", { name: "Services" })
  await expect(table.getByRole("columnheader", { name: "Memory" })).toHaveCount(0)
  await page.getByRole("combobox", { name: "Sort by number" }).click()
  await page.getByRole("option", { name: "Most memory first" }).click()
  await expect(page).toHaveURL(/sort=memory/)
  await expect(table.getByRole("row").nth(1)).toContainText(/Memory [\d.,]+ [MG]iB/)
})

test("a small project has sortable headers and no filter, also from its address", async ({
  page,
}) => {
  await page.goto("/projects/shop?view=list&q=no-such-service&status=healthy")
  const table = page.getByRole("table", { name: "Services" })
  await expect(table.getByRole("link", { name: "worker", exact: true })).toBeVisible()
  await expect(
    page.getByRole("searchbox", { name: "Search by name, image, domain, or server" }),
  ).toHaveCount(0)
  await expect(table.getByRole("columnheader", { name: "Memory" })).toHaveCount(0)
  await table.getByRole("button", { name: "Name" }).click()
  await expect(table.getByRole("columnheader", { name: "Name" })).toHaveAttribute(
    "aria-sort",
    "ascending",
  )
})

test("a large group of the sidebar starts closed", async ({ page }) => {
  await page.goto("/projects/analytics?view=list")
  const sidebar = page.getByRole("navigation", { name: "Project sections" })
  const group = sidebar.getByRole("button", { name: /^analytics/ })
  await expect(group).toHaveAttribute("aria-expanded", "false")
  await group.click()
  await expect(sidebar.getByRole("link", { name: /^dashboard/ })).toBeVisible()
})

test("with several servers the list says where each service runs", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 })
  await page.goto("/projects/analytics?view=list")
  const table = page.getByRole("table", { name: "Services" })
  await expect(table.getByRole("columnheader", { name: "Server" })).toBeVisible()
  const row = table
    .getByRole("row")
    .filter({ hasText: /vps-\d/ })
    .first()
  const [server] = /vps-\d/.exec(await row.innerText()) ?? [""]
  await page
    .getByRole("searchbox", { name: "Search by name, image, domain, or server" })
    .fill(server)
  await expect(page).toHaveURL(new RegExp(`q=${server}`))
  for (const found of await table
    .getByRole("row")
    .filter({ has: page.getByRole("link") })
    .all())
    await expect(found).toContainText(/vps-\d|servers/)

  await page.setViewportSize({ width: 390, height: 844 })
  await expect(table.getByRole("columnheader", { name: "Server" })).toHaveCount(0)
  await expect(table.getByRole("row").nth(1)).toContainText(/vps-\d|servers/)
  await expect(table.getByRole("link", { name: /vps-\d/ })).toHaveCount(0)
})

test("with one server the list and the forms say nothing about servers", async ({ page }) => {
  await page.route("**/api/v1/cluster/nodes", async (route) => {
    const response = await route.fetch()
    const body = await response.json()
    await route.fulfill({ response, json: { ...body, items: body.items.slice(0, 1) } })
  })
  await page.goto("/projects/blog?view=list")
  await expect(page.getByRole("table", { name: "Services" })).toBeVisible()
  await page.goto("/projects/blog/create/image")
  await expect(page.getByRole("heading", { name: "Will be created" })).toBeVisible()
  await expect(page.getByText("It runs on a server that has room for it.")).toHaveCount(0)
})
