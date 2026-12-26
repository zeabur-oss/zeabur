import type { Locator, Page } from "@playwright/test"

import { expect, test } from "../fixtures"

/** Fails every read of these paths of the API. */
const fail = (page: Page, ...paths: string[]) =>
  page.route(
    (url) => paths.some((path) => url.pathname === `/api/v1/${path}`),
    (route) =>
      route.request().method() === "GET"
        ? route.fulfill({ status: 500, json: {} })
        : route.fallback(),
  )

/** Opens the page and waits until its failed reads are no longer retried. */
async function open(page: Page, at: string, seen: (main: Locator) => Promise<void>) {
  await page.clock.install()
  await page.goto(at)
  await expect(async () => {
    await page.clock.runFor(10_000)
    await seen(page.getByRole("main"))
  }).toPass()
}

const failed = (within: Locator | Page) => within.getByRole("alert")

test("a project is not called empty while its databases are unread", async ({ page }) => {
  await fail(page, "projects/default/databases")
  await open(page, "/projects/default", (main) => expect(failed(main).first()).toBeVisible())
  await expect(page.getByText("No services yet")).toHaveCount(0)
  await expect(page.getByText("These services aren't in Zeabur OSS yet")).toHaveCount(0)
  await expect(page.getByText("Couldn't read this project's services.").first()).toBeVisible()
})

for (const path of ["backups", "databases", "gaps"])
  test(`a project says that a problem may be missing when its ${path} are unread`, async ({
    page,
  }) => {
    await fail(page, `projects/shop/${path}`)
    await open(page, "/projects/shop", (main) =>
      expect(main.getByText("so a problem may be missing here")).toBeVisible(),
    )
  })

test("creating says which choices are missing because of a failed read", async ({ page }) => {
  await fail(page, "projects/shop/databases")
  await open(page, "/projects/shop/create", (main) =>
    expect(failed(main.getByRole("region", { name: "Databases and storage" }))).toBeVisible(),
  )
  await expect(page.getByText("Object storage", { exact: true })).toBeVisible()
})

test("the form of a database says that the read failed, not that there is none", async ({
  page,
}) => {
  await fail(page, "projects/shop/databases")
  await open(page, "/projects/shop/create/postgresql", (main) => expect(failed(main)).toBeVisible())
  await expect(page.getByText("Zeabur OSS has no form called")).toHaveCount(0)
})

test("a new database says that the services it can be connected to are unread", async ({
  page,
}) => {
  await fail(page, "projects/shop")
  await open(page, "/projects/shop/create/postgresql", (main) =>
    expect(main.getByText("Couldn't read this project's services.")).toBeVisible(),
  )
  await expect(page.getByText("No service in this project that you may change.")).toHaveCount(0)
})

test("an app is not offered as new while it is unknown whether the project has it", async ({
  page,
}) => {
  await fail(page, "projects/shop/templates")
  await open(page, "/projects/shop/create/template/miniflux", (main) =>
    expect(failed(main)).toBeVisible(),
  )
  await expect(page.getByRole("button", { name: /^(Deploy|Review)/ })).toHaveCount(0)
})

test("services can't be paused while it is unknown which databases keep running", async ({
  page,
}) => {
  await fail(page, "projects/shop/databases")
  await open(page, "/projects/shop/settings", (main) =>
    expect(main.getByText(/so the services can't be paused now/)).toBeVisible(),
  )
  await expect(page.getByRole("button", { name: "Pause", exact: true })).toBeDisabled()
})

test("deleting a project says that its backups are unread", async ({ page }) => {
  await fail(page, "projects/shop/backups")
  await page.clock.install()
  await page.goto("/projects/shop/settings")
  await page.getByRole("button", { name: "Delete", exact: true }).click()
  const dialog = page.getByRole("dialog")
  await expect(async () => {
    await page.clock.runFor(10_000)
    await expect(failed(dialog)).toBeVisible()
  }).toPass()
  await expect(dialog.getByText("Not backed up in the last day")).toHaveCount(0)
})

test("the replicas can't be changed while it is unknown whether a rule sets them", async ({
  page,
}) => {
  await fail(page, "projects/shop/scaling")
  await open(page, "/projects/shop/services/Deployment/web?tab=settings", (main) =>
    expect(main.getByText(/so the number of replicas can't be changed now/)).toBeVisible(),
  )
  await expect(page.getByRole("textbox", { name: "Replicas" })).toBeDisabled()
})

test("the health checks are not shown as unset while the deployments are unread", async ({
  page,
}) => {
  await fail(page, "projects/shop/services/deployment/web/releases")
  await open(page, "/projects/shop/services/Deployment/web?tab=settings", (main) =>
    expect(main.getByText("Couldn't read the health checks.")).toBeVisible(),
  )
})

test("a database can be connected only once the databases are read", async ({ page }) => {
  await fail(page, "projects/shop/databases")
  await open(page, "/projects/shop/services/Deployment/web?tab=variables", (main) =>
    expect(main.getByRole("button", { name: "Connect a database" })).toBeVisible(),
  )
  await page.getByRole("button", { name: "Connect a database" }).click()
  const drawer = page.getByRole("dialog")
  await expect(failed(drawer)).toBeVisible()
  await expect(drawer.getByText("No database in this project can be connected.")).toHaveCount(0)
})

test("the variables say that the ConfigMaps are unread", async ({ page }) => {
  await fail(page, "projects/shop/configmaps")
  await open(page, "/projects/shop/services/Deployment/web?tab=variables", (main) =>
    expect(failed(main)).toBeVisible(),
  )
})

test("an object store is not called unused while the services are unread", async ({ page }) => {
  await fail(page, "projects/lab")
  await open(page, "/projects/lab/object-storage/files", (main) =>
    expect(main.getByText("Couldn't read which services use it.")).toBeVisible(),
  )
  await expect(page.getByText("Not connected to a service yet")).toHaveCount(0)
})

test("running a task now says that it is unknown whether a run is going", async ({ page }) => {
  await page.route("**/api/v1/projects/shop", async (route) => {
    const response = await route.fetch()
    const project = await response.json()
    for (const service of project.services)
      if (service.schedule) service.schedule.concurrency = "replace"
    await route.fulfill({ response, json: project })
  })
  await fail(page, "projects/shop/services/cronjob/nightly-report/runs")
  await open(page, "/projects/shop/services/CronJob/nightly-report", (main) =>
    expect(main.getByRole("button", { name: "Run now" })).toBeEnabled(),
  )
  await page.getByRole("button", { name: "Run now" }).click()
  await expect(page.getByRole("dialog")).toContainText(
    "Couldn't check whether the last run has finished.",
  )
})

test("the public addresses are not called missing while they are unread", async ({ page }) => {
  await fail(page, "settings/domains")
  await open(page, "/cluster/settings", (main) =>
    expect(main.getByText("Couldn't read this setting. Try again later").first()).toBeVisible(),
  )
  await expect(page.getByText("Couldn't find it, so the DNS record")).toHaveCount(0)
})

test("a server says that a problem may be missing when the problems are unread", async ({
  page,
}) => {
  await fail(page, "cluster/problems")
  await open(page, "/cluster/servers/vps-3", (main) =>
    expect(main.getByText("so a problem may be missing here")).toBeVisible(),
  )
})

test("the form of an app says that the cluster's settings are unread, not that they are unset", async ({
  page,
}) => {
  await fail(page, "cluster")
  await open(page, "/projects/shop/create/template/miniflux", (main) =>
    expect(failed(main)).toBeVisible(),
  )
  await expect(page.getByText("over HTTP only")).toHaveCount(0)
})

test("a new database does not count the servers while they are unread", async ({ page }) => {
  await fail(page, "cluster/nodes")
  await open(page, "/projects/shop/create/postgresql", (main) =>
    expect(main.getByRole("button", { name: "Create", exact: true })).toBeEnabled(),
  )
  await page.getByRole("button", { name: "More settings" }).click()
  await expect(page.getByLabel("Replicas")).toBeVisible()
  await expect(page.getByText("This cluster has one server")).toHaveCount(0)
})

test("one key of a secret can be chosen only once the keys are read", async ({ page }) => {
  await fail(page, "projects/shop/secrets")
  await page.clock.install()
  await page.goto("/projects/shop/services/Deployment/web?tab=variables")
  await page.getByRole("button", { name: "More options", exact: true }).click()
  await page.getByTestId("use-shared").click()
  const drawer = page.getByRole("dialog")
  await drawer.getByRole("combobox").first().click()
  await page
    .getByRole("option", { name: /Secret\)/ })
    .first()
    .click()
  await drawer.getByRole("radio", { name: /^One key/ }).click()
  await expect(async () => {
    await page.clock.runFor(10_000)
    await expect(failed(drawer)).toBeVisible()
  }).toPass()
})

test.describe("with the kubectl terminal", () => {
  test.use({ demoEnv: { ZEABUR_DEMO_TOOLS: "1" } })

  test("replicas can't be moved while it is unknown what the move stops", async ({ page }) => {
    await fail(page, "cluster/nodes/vps-3/drain")
    await page.clock.install()
    await page.goto("/cluster/servers/vps-3")
    await page.getByRole("button", { name: "Maintain", exact: true }).click()
    const drawer = page.getByRole("dialog", { name: "Maintain vps-3" })
    await drawer.getByRole("radio", { name: /Move the replicas/ }).click()
    await expect(async () => {
      await page.clock.runFor(10_000)
      await expect(failed(drawer)).toBeVisible()
    }).toPass()
    await expect(drawer.getByRole("button", { name: "Move replicas" })).toBeDisabled()
  })
})

test("the app list reports a failed read and manual YAML still works without examples", async ({
  page,
}) => {
  await fail(page, "cluster/templates", "projects/shop/creatable")
  await open(page, "/projects/shop/create", (main) =>
    expect(failed(main.getByRole("region", { name: "Ready-made apps" }))).toBeVisible(),
  )
  await page.goto("/projects/shop/create/yaml")
  const main = page.getByRole("main")
  await expect(main).toContainText("Couldn't load the examples")
  await expect(main.getByRole("button", { name: "Insert example" })).toBeDisabled()
  const editor = main.getByRole("textbox", { name: "YAML to create" })
  await editor.press("ControlOrMeta+Home")
  await page.keyboard.insertText("# manual edit\n")
  await expect(editor).toContainText("# manual edit")
  await expect(main.getByRole("button", { name: "Review changes" })).toBeEnabled()
})
