import type { Locator, Page } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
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
      expect(main.getByText("Some checks failed to load")).toBeVisible(),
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
    expect(main.getByText("The project's service list didn't load.")).toBeVisible(),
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
    "Run history didn't load. Refresh and look under Runs for the last run's status. Running now stops any active run first.",
  )
})

test("the public addresses are not called missing while they are unread", async ({ page }) => {
  await fail(page, "settings/domains")
  await open(page, "/cluster/settings", (main) =>
    expect(main.getByText("Couldn't read this setting. Try again later").first()).toBeVisible(),
  )
  await expect(page.getByText("Couldn't find it, so the DNS record")).toHaveCount(0)
})

test.describe("with an unready server", () => {
  test.use({ demoEnv: { ZEABUR_DEMO_DOWN: "vps-3" } })

  test("a server says that a problem may be missing when the problems are unread", async ({
    page,
  }) => {
    await fail(page, "cluster/problems")
    await open(page, "/cluster/servers/vps-3", (main) =>
      expect(main.getByText("Some checks failed to load (cluster problems)")).toBeVisible(),
    )
  })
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
  await expect(drawer.getByRole("button", { name: "Review changes" })).toBeDisabled()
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
const denied = (kind: string, group = ""): Schemas.Status => ({
  code: 403,
  reason: "Forbidden",
  message: "list refused",
  details: { kind, group },
})

const postgres = denied("clusters", "postgresql.cnpg.io")

test("a refused database list keeps the project and sidebar from claiming emptiness", async ({
  page,
}) => {
  await page.route("**/api/v1/projects/default/databases", (route) =>
    route.fulfill({
      json: {
        items: [],
        errors: [postgres],
        operators: [{ engine: "postgresql", module: "cloudnative-pg", error: postgres }],
      },
    }),
  )
  await page.goto("/projects/default")
  await expect(page.getByRole("main")).toContainText("Viewing databases needs more permissions.")
  await expect(page.getByText("Couldn't read this project's services.")).toBeVisible()
  await expect(page.getByText("No services yet")).toBeHidden()
  await expect(page.getByRole("main")).not.toContainText("No services here")
  await page.unrouteAll()
  await page.reload()
  await expect(page.getByRole("main")).toContainText("No services here")
})

const menu = (page: Page) =>
  page.getByRole("button", { name: "More actions for this project" }).click()

test("Activity distinguishes unread events from an empty fallback", async ({ page }) => {
  await fail(page, "projects/shop/timeline", "projects/shop/events")
  await page.clock.install()
  await page.goto("/projects/shop")
  await menu(page)
  await page.getByRole("menuitem", { name: "Activity" }).click()
  const activity = page.getByRole("dialog", { name: "Activity" })
  await expect(async () => {
    await page.clock.runFor(10_000)
    await expect(failed(activity)).toBeVisible({ timeout: 500 })
  }).toPass()
  await expect(activity).not.toContainText("No recent events")
  await page.route("**/api/v1/projects/shop/events", (route) =>
    route.fulfill({ json: { items: [], totalSize: 0 } }),
  )
  await page.reload()
  await menu(page)
  await page.getByRole("menuitem", { name: "Activity" }).click()
  await expect(activity).toContainText("No recent events")
})

async function partialProject(page: Page, error: Schemas.Status) {
  await page.route("**/api/v1/projects/shop", async (route) => {
    const response = await route.fetch()
    const project: Schemas.ProjectDocument = await response.json()
    project.errors.push(error)
    if (error.details?.kind === "cronjobs")
      project.services = project.services.filter((s) => s.kind !== "CronJob")
    if (error.details?.kind === "statefulsets")
      project.services = project.services.filter((s) => s.kind !== "StatefulSet")
    if (error.details?.kind === "pods") for (const service of project.services) service.pods = []
    await route.fulfill({ response, json: project })
  })
}

test("unread schedules block Pause but leave Restart all available", async ({ page }) => {
  await partialProject(page, denied("cronjobs", "batch"))
  await page.goto("/projects/shop/services/Deployment/web?tab=settings")
  const settings = page.getByRole("tabpanel", { name: "Settings" })
  await expect(settings).toContainText(
    /Scheduled tasks\s*Viewing scheduled tasks needs more permissions\./,
  )
  await page.goto("/projects/shop")
  await menu(page)
  await expect(page.getByRole("menuitem", { name: "Restart all services" })).toBeEnabled()
  await page.goto("/projects/shop/settings")
  await expect(page.getByRole("main")).toContainText("Couldn't read scheduled tasks")
  await expect(page.getByRole("button", { name: "Pause", exact: true })).toBeDisabled()
})

for (const path of ["services/Deployment/web", "databases/mongodb/sessions"])
  test(`Files and the terminal explain unread pods for ${path}`, async ({ page }) => {
    await partialProject(page, denied("pods"))
    await page.route("**/api/v1/projects/shop/databases", async (route) => {
      const response = await route.fetch()
      const data: Schemas.ProjectDatabases = await response.json()
      for (const database of data.items) database.pods = []
      await route.fulfill({ response, json: data })
    })
    await page.goto(`/projects/shop/${path}?tab=files`)
    const why = "Viewing replicas needs more permissions."
    await expect(page.getByRole("tabpanel", { name: "Files" })).toContainText(why)
    await page
      .getByRole("navigation", { name: "Project sections" })
      .getByRole("button", { name: "Terminal" })
      .click()
    await expect(page.getByRole("region", { name: "Terminal" })).toContainText(why)
  })

test("Restart all and Pause name the missing workload kind", async ({ page }) => {
  await partialProject(page, denied("statefulsets", "apps"))
  await page.goto("/projects/shop")
  await menu(page)
  const restart = page.getByRole("menuitem", { name: /Restart all services/ })
  await expect(restart).toBeDisabled()
  await expect(restart).toContainText("Couldn't read services.")
  await page.goto("/projects/shop/settings")
  await expect(page.getByRole("main")).toContainText("Couldn't read services")
  await expect(page.getByRole("button", { name: "Pause", exact: true })).toBeDisabled()
})

for (const path of ["databases", "object-storage"])
  test(`Pause names a refused provider in ${path} but skips absent providers`, async ({ page }) => {
    const error = path === "databases" ? postgres : denied("seaweeds", "seaweed.seaweedfs.com")
    const provider = (failure: Schemas.Status) => {
      const errors = failure.code === 404 ? [] : [failure]
      return path === "databases"
        ? {
            items: [],
            errors,
            operators: [{ engine: "postgresql", module: "cloudnative-pg", error: failure }],
          }
        : { items: [], errors, module: "seaweedfs-operator", error: failure }
    }
    await page.route(`**/api/v1/projects/shop/${path}`, (route) =>
      route.fulfill({ json: provider(error) }),
    )
    await page.goto("/projects/shop/settings")
    const pause = page.getByRole("button", { name: "Pause", exact: true })
    await expect(page.getByRole("main")).toContainText(
      path === "databases" ? "Couldn't read databases" : "Couldn't read object storage",
    )
    await expect(pause).toBeDisabled()
    await page.unrouteAll()
    await partialProject(page, denied("pods"))
    await page.route(`**/api/v1/projects/shop/${path}`, (route) => {
      const absent = { ...error, code: 404, reason: "NotFound" }
      return route.fulfill({ json: provider(absent) })
    })
    await page.reload()
    await expect(pause).toBeEnabled()
  })

for (const failure of ["refused", "malformed"])
  test(`a ${failure} scaling rule prevents manual scaling`, async ({ page }) => {
    const error = denied("scaledobjects", "keda.sh")
    const partial =
      failure === "refused" ? { error, errors: [] } : { errors: [{ ...error, code: 422 }] }
    await page.route("**/api/v1/projects/shop/scaling", (route) =>
      route.fulfill({
        json: { ...partial, items: [], horizontal: [], canCreate: { allowed: true } },
      }),
    )
    await page.goto("/projects/shop/services/Deployment/web?tab=settings")
    await expect(page.getByText(/so the number of replicas can't be changed now/)).toBeVisible()
    await expect(page.getByRole("textbox", { name: "Replicas" })).toBeDisabled()
  })
