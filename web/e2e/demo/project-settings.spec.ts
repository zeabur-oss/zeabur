import type { Schemas } from "../../src/api/client"
import { change } from "../api"
import { expect, test } from "../fixtures"

test("the name and description change in a drawer, without a review", async ({ page }) => {
  const name = `Lab ${Date.now()}`
  await page.goto("/projects/lab/settings")
  await page.getByRole("button", { name: "Edit", exact: true }).click()
  const drawer = page.getByRole("dialog", { name: "Name and description" })
  await drawer.getByRole("textbox", { name: "Name", exact: true }).fill(name)
  await drawer.getByRole("textbox", { name: /^Description/ }).fill("Things we try")
  await drawer.getByRole("button", { name: "Save changes" }).click()
  await expect(drawer).toBeHidden()
  const main = page.getByRole("main")
  await expect(main.getByText(name)).toBeVisible()
  await expect(main.getByText("Things we try")).toBeVisible()
})

test("pausing says what stops, what stays and what still runs", async ({ page }) => {
  let answer = () => {}
  const answered = new Promise<void>((resolve) => (answer = resolve))
  await page.route("**/api/v1/projects/shop/databases", async (route) => {
    await answered
    await route.continue()
  })
  await page.goto("/projects/shop/settings")
  const pause = page.getByRole("button", { name: "Pause", exact: true })
  await expect(pause).toBeDisabled()
  answer()
  await pause.click()
  const dialog = page.getByRole("dialog", { name: "Pause all services" })
  await expect(dialog).toContainText("their domains won't open")
  await expect(dialog).toContainText("Settings stay")
  await expect(dialog).not.toContainText("Data and settings stay")
  await expect(dialog).toContainText("nightly-report still runs on schedule")
  await expect(dialog).toContainText("orders and sessions keep running")
  await expect(dialog.getByRole("button", { name: "Pause all services" })).toBeEnabled()
})

test("pausing names the disk it deletes first, and waits for the person to confirm it", async ({
  page,
}) => {
  await page.route("**/api/v1/projects/shop/plan", async (route) => {
    const response = await route.fetch()
    const plan = (await response.json()) as Schemas.PlanResponse
    const dataLoss: Schemas.DataLoss[] = [
      {
        kind: "claimsOfStatefulSet",
        workload: { kind: "StatefulSet", name: "redis" },
        claim: "data",
      },
    ]
    await route.fulfill({ response, json: { ...plan, preview: { ...plan.preview, dataLoss } } })
  })
  await page.goto("/projects/shop/settings")
  await page.getByRole("button", { name: "Pause", exact: true }).click()
  const dialog = page.getByRole("dialog", { name: "Pause all services" })
  await expect(dialog.getByRole("list", { name: "Data this loses" })).toContainText(
    "The disks of redis are deleted with all their data.",
  )
  await expect(dialog).not.toContainText("Settings stay")
  await expect(dialog).toContainText(/The disks of redis are deleted.*nightly-report still runs/)
  const pause = dialog.getByRole("button", { name: "Pause all services" })
  await expect(pause).toBeDisabled()
  await dialog.getByRole("checkbox", { name: "I understand that this data is lost" }).click()
  await expect(pause).toBeEnabled()
})

test("a channel that can't send names the reason, and its secret is typed again", async ({
  page,
}) => {
  await page.goto("/projects/shop/settings")
  const row = page.getByRole("region", { name: "Notify when something goes wrong" })
  await expect(row).toContainText("Can't send to Webhook")
  await row.getByRole("button", { name: /^Edit channel/ }).click()
  await expect(page.getByRole("dialog")).toContainText("When to notify")
})

test("Settings keeps the project's menu and gives the Namespace to copy", async ({ page }) => {
  await page.goto("/projects/shop/settings")
  const nav = page.getByRole("navigation", { name: "Project sections" })
  await expect(nav.getByRole("link", { name: "Settings", exact: true })).toHaveAttribute(
    "aria-current",
    "page",
  )
  await expect(page.getByRole("button", { name: "Copy Namespace" })).toBeVisible()
})

test("only ticked projects can connect, until all can again", async ({ page }) => {
  await page.goto("/projects/lab/settings")
  const main = page.getByRole("main")
  const drawer = page.getByRole("dialog", { name: "Connections from other projects" })
  const save = async (choose: () => Promise<void>) => {
    await page.getByRole("button", { name: "Edit: Connections from other projects" }).click()
    await choose()
    await drawer.getByRole("button", { name: "Save changes" }).click()
    // Who can connect changes, so the review asks first.
    const review = page.getByRole("dialog", { name: "Connections to lab from other projects" })
    await review.getByRole("button", { name: "Save changes" }).click()
    await expect(drawer).toBeHidden()
  }
  await save(async () => {
    await drawer.getByRole("radio", { name: /^Only allowed projects/ }).click()
    await expect(drawer).toContainText("no other project can connect")
    await drawer.getByRole("checkbox", { name: "blog" }).click()
  })
  await expect(main).toContainText("Only blog can connect to the services here")
  await save(() => drawer.getByRole("radio", { name: /^All projects/ }).click())
  await expect(main).toContainText("Every project can connect to the services here")
})

test("a build limit is a number of GiB and cores", async ({ page }) => {
  await page.goto("/projects/lab/settings")
  const main = page.getByRole("main")
  const drawer = page.getByRole("dialog", { name: "Build resources" })
  const edit = () => page.getByRole("button", { name: "Edit: Build resources" }).click()
  await edit()
  await drawer.getByRole("radio", { name: /^Set a limit/ }).click()
  await drawer.getByRole("textbox", { name: "Memory" }).fill("64")
  await expect(drawer).toContainText("The largest server only has")
  await expect(drawer.getByRole("button", { name: "Save changes" })).toBeDisabled()
  await drawer.getByRole("textbox", { name: "Memory" }).fill("1.5")
  await drawer.getByRole("button", { name: "Save changes" }).click()
  await expect(main).toContainText("Each build uses at most 1.5 GiB of memory")
  await edit()
  await drawer.getByRole("radio", { name: /^Use the default limit/ }).click()
  await drawer.getByRole("button", { name: "Save changes" }).click()
  await expect(main).toContainText("Uses the default limit")
})

test("the link of a build that ran out of memory opens the build's limits", async ({ page }) => {
  await page.goto("/projects/lab/settings#builds")
  const drawer = page.getByRole("dialog", { name: "Build resources" })
  await expect(drawer.getByRole("radio", { name: /^Set a limit/ })).toBeVisible()
  await page.keyboard.press("Escape")
  await expect(drawer).toBeHidden()
})

test("a project that is a reserved namespace offers only to stop being one", async ({ page }) => {
  await page.route("**/api/v1/projects/lab/namespace", async (route) => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...(await response.json()), system: true } })
  })
  await page.goto("/projects/lab/settings")
  const main = page.getByRole("main")
  await expect(main).toContainText("Kubernetes or Zeabur OSS keeps this namespace for its own use")
  await expect(main.getByRole("button", { name: "Delete" })).toHaveCount(0)
  await main.getByRole("button", { name: "Remove", exact: true }).click()
  await expect(page.getByRole("dialog")).toBeVisible()
})

test("Pause names unread workloads", async ({ page }) => {
  await change(page, "getProject", ["shop"], (body) => ({
    ...body,
    services: [],
    errors: [
      {
        code: 403,
        reason: "Forbidden",
        message: "forbidden",
        details: { group: "apps", kind: "deployments" },
        denied: { verb: "list", group: "apps", resource: "deployments", namespace: "shop" },
      },
    ],
  }))
  await page.goto("/projects/shop/settings")
  await expect(page.getByRole("button", { name: "Pause", exact: true })).toBeDisabled()
  await expect(page.getByRole("main")).toContainText("Couldn't read services, so")
  await expect(page.getByRole("main")).not.toContainText("No service here can be paused")
})

test("Pause checks scaling again when opened", async ({ page }) => {
  let scaled = false
  await change(page, "getProjectScaling", ["shop"], (body) => ({
    ...body,
    horizontal: scaled ? [{ kind: "Deployment" as const, name: "api" }] : [],
  }))
  await page.goto("/projects/shop/settings")
  const pause = page.getByRole("button", { name: "Pause", exact: true })
  await expect(pause).toBeEnabled()
  scaled = true
  const plan = page.waitForRequest("**/projects/shop/plan")
  await pause.click()
  expect((await plan).postDataJSON().changes).not.toContainEqual(
    expect.objectContaining({ workload: { kind: "Deployment", name: "api" } }),
  )
  await expect(page.getByRole("dialog")).toContainText("api")
})

test("project details, builds and connections respect their own permissions even on a direct link", async ({
  page,
}) => {
  let readOnly = true
  await page.route("**/api/v1/projects/lab/namespace", async (route) => {
    const response = await route.fetch()
    const denied = { allowed: false, denied: true }
    await route.fulfill({
      response,
      json: {
        ...(await response.json()),
        readOnly,
        canAdopt: denied,
        canChange: readOnly ? denied : { allowed: true },
      },
    })
  })
  const main = page.getByRole("main")
  const build = main.getByRole("button", { name: "Edit: Build resources" })
  const reach = main.getByRole("button", { name: "Edit: Connections from other projects" })
  for (const part of ["builds", "connections"]) {
    await page.goto(`/projects/lab/settings#${part}`)
    if (part === "connections") await page.reload()
    await expect(main).toContainText("Connections from other projects")
    await expect(main).toContainText("Build resources")
    await expect(build).toBeHidden()
    await expect(reach).toBeHidden()
    await expect(page.getByRole("dialog")).toBeHidden()
  }
  readOnly = false
  await page.reload()
  const drawer = page.getByRole("dialog", { name: "Connections from other projects" })
  await expect(drawer).toBeVisible()
  await page.keyboard.press("Escape")
  await expect(drawer).toBeHidden()
  await expect(build).toBeHidden()
  await main.getByRole("button", { name: "Edit", exact: true }).click()
  await expect(page.getByRole("dialog", { name: "Name and description" })).toBeVisible()
})
