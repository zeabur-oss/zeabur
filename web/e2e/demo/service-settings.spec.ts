import type { ProjectDocument } from "../../src/api/zeabur.ts"
import type { Page } from "@playwright/test"
import { parse } from "yaml"

import type { Schemas } from "../../src/api/client"
import { asking, change, claims, refuse } from "../api"
import { comeBack, expect, test } from "../fixtures"
import { refusePath } from "./refuse"

async function open(page: Page, service = "web") {
  await page.goto(`/projects/shop/services/Deployment/${service}?tab=settings`)
  return page.getByRole("tabpanel", { name: "Settings" })
}

type PodTemplateSpec = {
  template: { spec: { containers: { securityContext?: Record<string, unknown> }[] } }
}

const review = (page: Page) =>
  page.locator("[data-slot=draft-bar]").getByRole("button", { name: "Details", exact: true })

test("edits wait in the bar by name, and leaving asks before they are lost", async ({ page }) => {
  // Other specs read the numbers of `web`, so what is saved here goes to `api`.
  const settings = await open(page, "api")
  const replicas = settings.getByRole("textbox", { name: "Replicas" })
  const before = await replicas.inputValue()
  const after = String(Number(before) + 1)
  await replicas.fill("many")
  await expect(
    page.locator("[data-slot=draft-bar]").getByRole("button", { name: "Apply", exact: true }),
  ).toBeDisabled()
  await replicas.fill(after)
  await expect(page.getByText(`Replicas ${before} → ${after}`, { exact: true })).toBeVisible()
  await settings.getByRole("textbox", { name: "Maximum memory" }).fill(`${256 + Number(after)}Mi`)
  await expect(page.getByText("2 changes pending")).toBeVisible()

  // Other tabs keep the edits; leaving the service does not.
  await page.getByRole("tab", { name: "Logs" }).click()
  await page.getByRole("tab", { name: /^Settings/ }).click()
  await expect(replicas).toHaveValue(after)
  await page.getByRole("link", { name: "Projects", exact: true }).click()
  const leave = page.getByRole("dialog", { name: "Leave without saving?" })
  await leave.getByRole("button", { name: "Stay" }).click()
  await expect(replicas).toHaveValue(after)

  await review(page).click()
  const plan = page.getByRole("dialog", { name: "Save changes to api" })
  await expect(plan).toContainText(`Scale api from ${before} to ${after} replicas.`)
  await plan.getByRole("button", { name: /^(Apply|Save|Scale)/ }).click()
  await expect(plan).toBeHidden()
  await expect(review(page)).toBeHidden()
  await page.reload()
  await expect(replicas).toHaveValue(after)
})

test("a suggestion above the maximum says what to raise, and fills in once it fits", async ({
  page,
}) => {
  const settings = await open(page)
  const maximum = settings.getByRole("textbox", { name: "Maximum memory" })
  await maximum.fill("150Mi")
  const edit = settings.getByRole("button", { name: "Edit Reserved resources" })
  await edit.click()
  const drawer = page.getByRole("dialog")
  await expect(drawer.getByText("To use it, raise Maximum memory first.")).toBeVisible()
  await expect(drawer.getByRole("button", { name: "Use suggestion" })).toHaveCount(0)
  await page.keyboard.press("Escape")
  await maximum.fill("256Mi")
  await edit.click()
  await drawer.getByRole("button", { name: "Use suggestion" }).click()
  await expect(drawer.getByRole("textbox", { name: "Reserved memory" })).toHaveValue(/^175/)
  await expect(drawer.getByText("The reserved amount can't be more")).toHaveCount(0)
})

test("a health check is set in a drawer and dropped with Discard", async ({ page }) => {
  const settings = await open(page)
  await settings.getByRole("button", { name: "Edit Restart check" }).click()
  const check = page.getByRole("dialog", { name: "Restart check" })
  await check.getByRole("combobox", { name: "Check" }).click()
  await page.getByRole("option", { name: "Command" }).click()
  await check.getByRole("button", { name: "Add to changes" }).click()
  await expect(check.getByRole("textbox", { name: "Command" })).toHaveAttribute(
    "aria-invalid",
    "true",
  )
  const command = check.getByRole("textbox", { name: "Command" })
  await command.fill("sh -c 'pg_isready -q")
  await expect(command).toHaveAccessibleDescription("A quotation mark is missing.")
  await command.fill("sh -c 'pg_isready -q && true'")
  await check.getByRole("button", { name: "Add to changes" }).click()
  await expect(check).toBeHidden()
  await expect(settings.locator("#health-checks")).toContainText("pg_isready -q && true")

  await page.getByRole("button", { name: "Discard", exact: true }).click()
  await expect(settings.locator("#health-checks")).not.toContainText("pg_isready")
  await expect(review(page)).toBeHidden()
})

const forbidden: Schemas.Problem = {
  type: "/problems/forbidden",
  status: 403,
  title: "Forbidden",
  kind: "forbidden",
  detail: "Read denied",
  fix: "Ask a cluster administrator.",
  summary: { key: "problem.summary.forbidden" },
}

test("the settings show without the deployments and the YAML", async ({ page }) => {
  await refuse(page, "listServiceReleases", ["shop", "deployment", "web"], forbidden)
  const yaml = await refuse(
    page,
    "getObject",
    ["shop", "apps", "v1", "deployments", "web"],
    forbidden,
  )
  await change(page, "getProject", ["shop"], (project) => ({
    ...project,
    services: project.services.map((service) =>
      service.name === "web"
        ? {
            ...service,
            imagePullSecrets: ["team-registry"],
            containers: service.containers.map((container) => ({
              ...container,
              startCommand: { type: "program" as const, args: ["--listen", "0.0.0.0"] },
              ports: [{ name: "http", port: 8000 }],
              probes: {
                readiness: { handler: "httpGet" as const, path: "/ready", port: "http" },
                liveness: {
                  handler: "exec" as const,
                  command: ["pg_isready", "-d", "my shop"],
                  periodSeconds: 30,
                  failureThreshold: 5,
                },
              },
            })),
          }
        : service,
    ),
  }))
  const settings = await open(page)
  const checks = settings.locator("#health-checks")
  await expect(checks).toContainText("HTTP /ready on port 8000")
  await expect(checks).toContainText("pg_isready -d 'my shop', every 30 s, fails after 5 in a row")
  await expect(settings.locator("#security")).toContainText("--listen 0.0.0.0")
  await expect.poll(yaml).toBeGreaterThan(0)
  await expect(settings.locator("#images")).toContainText("team-registry")
  await expect(settings.getByRole("textbox", { name: "Image", exact: true })).toBeVisible()
})

test("a scheduled task shows its image and registry login", async ({ page }) => {
  await change(page, "getProject", ["shop"], (project) => ({
    ...project,
    services: project.services.map((service) =>
      service.name === "nightly-report"
        ? { ...service, imagePullSecrets: ["team-registry"] }
        : service,
    ),
  }))
  await page.goto("/projects/shop/services/CronJob/nightly-report?tab=settings")
  const images = page.locator("#images")
  await expect(images.getByRole("textbox", { name: "Image", exact: true })).not.toHaveValue("")
  await expect(images).toContainText("team-registry")
})

test("the image is text for a person who can't change this one service", async ({ page }) => {
  await change(page, "getObject", ["shop", "apps", "v1", "deployments", "web"], (object) => ({
    ...object,
    canEdit: { allowed: false, denied: true },
  }))
  const settings = await open(page)
  await expect(settings.getByRole("button", { name: "Edit Restart check" })).toBeVisible()
  await expect(settings.locator("#images").getByRole("textbox")).toHaveCount(0)
})

test("a disk turns read-only or is unmounted, and Undo brings it back", async ({ page }) => {
  await page.goto("/projects/lab/services/Deployment/editor?tab=settings#storage")
  const storage = page.locator("#storage")
  const edit = storage.getByRole("button", { name: /^Edit / }).first()
  await edit.click()
  await page.getByRole("dialog").getByRole("button", { name: "Advanced" }).click()
  await page.getByRole("dialog").getByRole("switch", { name: "Read-only" }).click()
  await page.getByRole("dialog").getByRole("button", { name: "Add to changes" }).click()
  await expect(storage).toContainText("Read-only")
  await edit.click()
  await page.getByRole("dialog").getByRole("button", { name: "Unmount disk" }).click()
  await expect(storage).toContainText("Unmounts when applied; its files stay")
  await expect(review(page)).toBeVisible()
  await storage.getByRole("button", { name: "Undo" }).click()
  await expect(storage).not.toContainText("Unmounts when applied")
})

test("YAML opens from its row and comes back", async ({ page }) => {
  const settings = await open(page)
  await settings.getByRole("link", { name: "Open YAML" }).click()
  await expect(page).toHaveURL(/of=apps(%2F|\/)Deployment(%2F|\/)web/)
  await expect(page.getByRole("heading", { level: 1, name: "Kubernetes objects" })).toBeVisible()
  await expect(page.getByRole("textbox", { name: "YAML of Deployment/web" })).toBeVisible()
  await page.goBack()
  await expect(settings.getByRole("textbox", { name: "Replicas" })).toBeVisible()
})

test("settings that Argo CD manages are text, and a card says where to change them", async ({
  page,
}) => {
  await page.route("**/api/v1/projects/shop", async (route) => {
    const response = await route.fetch()
    const body = await response.json()
    const managed = (service: { name: string }) =>
      service.name === "web" ? { ...service, provenance: { tool: "Argo CD" } } : service
    await route.fulfill({ response, json: { ...body, services: body.services.map(managed) } })
  })
  const settings = await open(page)
  await expect(settings.getByText("Managed by Argo CD: change it at its source")).toBeVisible()
  await expect(settings.getByRole("region", { name: "Replicas and resources" })).toContainText(
    /\d+ MiB/,
  )
  await expect(settings.getByRole("region", { name: "Name" })).toContainText(/Created.*\d{4}/)
  await expect(settings.getByRole("textbox")).toHaveCount(0)
  await expect(settings.getByRole("switch")).toHaveCount(0)
  await expect(settings.getByRole("button", { name: "Delete service" })).toHaveCount(0)
  await expect(settings.getByRole("link", { name: "Open YAML" })).toBeVisible()
})

test("a link to one setting opens the page there", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 600 })
  await page.goto("/projects/shop/services/Deployment/web?tab=settings#security")
  await expect(page.locator("#security")).toBeInViewport()
})

test("stopping a build says whether another source can still update the service", async ({
  page,
}) => {
  const path = "/api/v1/projects/blog"
  const project = (await (await page.request.get(path)).json()) as ProjectDocument
  const sources = project.services.find((s) => s.name === "docs")?.buildSources ?? {}
  await page.route("**" + path, (route) => route.fulfill({ json: project }))
  // The demo's build secret has no version to review for deletion.
  await page.route("**" + path + "/plan", async (route) => {
    const restart = { op: "restart", workload: { kind: "Deployment", name: "docs" } }
    await route.fulfill({ response: await route.fetch({ postData: { changes: [restart] } }) })
  })
  const review = async () => {
    await page.goto("/projects/blog/services/Deployment/docs?tab=settings")
    await page.getByRole("button", { name: "Stop building", exact: true }).click()
    return page.getByRole("dialog")
  }
  await expect(await review()).toContainText("stops updating when you push")
  for (const source of Object.values(sources)) source.candidates.push("nightly")
  await expect(await review()).toContainText("Other sources push to the same image repository")
})

test("the drawer that connects a source stays open when the service gets its first Build", async ({
  page,
}) => {
  let arrive = () => {}
  const arrives = new Promise<void>((resolve) => (arrive = resolve))
  await page.route("**/api/v1/projects/lab/builds", async (route) => {
    await arrives
    await route.continue()
  })
  // The demo cluster has no Keel; here it has one.
  await page.route("**/api/v1/cluster/capabilities", (route) =>
    route.fulfill({ json: { items: [] } }),
  )
  await page.goto("/projects/lab/services/Deployment/storefront?tab=settings")
  const settings = page.getByRole("tabpanel", { name: "Settings" })
  await settings.getByRole("button", { name: "Connect Git" }).click()
  const repository = page.getByRole("dialog").getByRole("textbox", { name: "Repository" })
  await repository.fill("git@github.com:example/private.git")
  arrive()
  await expect(page.locator("#build")).toContainText("Build options")
  await expect(repository).toHaveValue("git@github.com:example/private.git")
})

/** Serves a project whose services the test changes, as another session would. */
async function changing(
  page: Page,
  project: string,
  change: (service: Schemas.Service) => Schemas.Service,
) {
  await page.route(`**/api/v1/projects/${project}`, async (route) => {
    const response = await route.fetch()
    const document = (await response.json()) as Schemas.ProjectDocument
    await route.fulfill({
      response,
      json: { ...document, services: document.services.map(change) },
    })
  })
}

test("a switch nobody touched follows the cluster and stages nothing", async ({ page }) => {
  let auto = false
  await changing(page, "shop", (s) =>
    s.name === "web" && s.configReload ? { ...s, configReload: { ...s.configReload, auto } } : s,
  )
  const settings = await open(page)
  const reload = settings.getByRole("switch", { name: /^Restart when/ })
  await expect(reload).not.toBeChecked()
  auto = true
  await comeBack(page)
  await expect(reload).toBeChecked()
  await expect(review(page)).toBeHidden()
})

test("a security setting put back follows the cluster again", async ({ page }) => {
  let podSecurity: Schemas.Service["podSecurity"] = "baseline"
  await changing(page, "shop", (s) => (s.name === "web" ? { ...s, podSecurity } : s))
  const settings = await open(page)
  const security = settings.getByRole("combobox", { name: "Permissions at run time" })
  const choose = async (name: RegExp) => {
    await security.click()
    await page.getByRole("option", { name }).click()
  }
  await choose(/^Strict/)
  await expect(review(page)).toBeVisible()
  await choose(/^Compatible/)
  await expect(review(page)).toBeHidden()
  podSecurity = "restricted"
  await comeBack(page)
  await expect(security).toHaveText(/Strict/)
  await expect(review(page)).toBeHidden()
})

test("a service that can access its server says so, and takes no other profile", async ({
  page,
}) => {
  await changing(page, "shop", (s) =>
    s.name === "web" ? { ...s, podSecurity: undefined, reachesHost: true } : s,
  )
  const settings = await open(page)
  await expect(settings).toContainText("It can access the server it runs on.")
  const security = settings.getByRole("combobox", { name: "Permissions at run time" })
  await expect(security).toHaveText(/Set in YAML/)
  await expect(security).toBeDisabled()
})

/** Sets the first container's security context in the YAML of `web`. */
async function setSecurityContext(page: Page, securityContext: Record<string, unknown>) {
  const project = "/api/v1/projects/shop"
  const read = await page.request.get(`${project}/objects/apps/v1/deployments/web`)
  expect(read.ok()).toBe(true)
  const { yaml } = (await read.json()) as Schemas.ObjectDocument
  const { spec } = parse(yaml) as { spec: PodTemplateSpec }
  const [first] = spec.template.spec.containers
  if (first) first.securityContext = securityContext
  const changes: Schemas.Change[] = [
    {
      op: "edit",
      resource: { group: "apps", version: "v1", resource: "deployments" },
      name: "web",
      specOnly: true,
      yaml: JSON.stringify({ spec }),
    },
  ]
  const planned = await page.request.post(`${project}/plan`, { data: { changes } })
  expect(planned.ok()).toBe(true)
  const { objects } = (await planned.json()) as Schemas.PlanResponse
  const writes = objects.map(({ target, write }) => ({ target, write }))
  const applied = await page.request.post(`${project}/apply`, { data: { changes, writes } })
  expect(applied.ok()).toBe(true)
}

test("Strict removes an added capability, and names a setting that it can't change", async ({
  page,
}) => {
  const drop = { allowPrivilegeEscalation: false, capabilities: { drop: ["ALL"], add: ["CHOWN"] } }
  await setSecurityContext(page, drop)
  const settings = await open(page)
  const security = settings.getByRole("combobox", { name: "Permissions at run time" })
  await expect(security).toHaveText(/Set in YAML/)
  await expect(settings).toContainText(
    "Its YAML has capabilities.add: CHOWN, which Strict doesn't allow.",
  )
  const makeStrict = async () => {
    await security.click()
    await page.getByRole("option", { name: /^Strict/ }).click()
    await review(page).click()
  }
  await makeStrict()
  await expect(page.getByRole("dialog")).toContainText(
    "Strict removes added capabilities from web (CHOWN).",
  )

  await setSecurityContext(page, { ...drop, runAsUser: 0 })
  await page.reload()
  await makeStrict()
  await expect(page.getByRole("dialog")).toContainText(
    "web has runAsUser: 0 in its YAML, which Strict doesn't allow.",
  )
})

test("the edit of a disk that is gone goes with it", async ({ page }) => {
  let gone = false
  await changing(page, "lab", (s) =>
    s.name === "editor" && gone
      ? { ...s, containers: s.containers.map((c) => ({ ...c, mounts: [] })) }
      : s,
  )
  await page.goto("/projects/lab/services/Deployment/editor?tab=settings#storage")
  const storage = page.locator("#storage")
  await storage
    .getByRole("button", { name: /^Edit \// })
    .first()
    .click()
  const drawer = page.getByRole("dialog")
  await drawer.getByRole("button", { name: "Advanced" }).click()
  await drawer.getByRole("switch", { name: "Read-only" }).click()
  await drawer.getByRole("button", { name: "Add to changes" }).click()
  await expect(review(page)).toBeVisible()
  gone = true
  await comeBack(page)
  await expect(storage.getByRole("button", { name: /^Edit \// })).toHaveCount(0)
  await expect(review(page)).toBeHidden()
})

test("a new disk cannot take the path of one that waits to be unmounted", async ({ page }) => {
  await page.goto("/projects/lab/services/Deployment/editor?tab=settings#storage")
  const storage = page.locator("#storage")
  await storage.getByRole("button", { name: "Edit /data" }).click()
  const drawer = page.getByRole("dialog")
  await drawer.getByRole("button", { name: "Unmount disk" }).click()
  await storage.getByRole("button", { name: "Add disk" }).click()
  await drawer.getByRole("textbox", { name: "Mount path" }).fill("/data")
  await expect(drawer).toContainText("Another mount uses this path.")
})

test("a disk is added in plain words, and deleted only after its name is typed", async ({
  page,
}) => {
  await page.goto("/projects/shop/services/Deployment/web?tab=settings#storage")
  const before = await claims(page, "shop")
  const storage = page.locator("#storage")
  await expect(storage).toContainText("its files are lost when it restarts")
  await storage.getByRole("button", { name: "Add disk" }).click()
  const form = page.getByRole("dialog", { name: "Add disk" }).first()
  await form.getByRole("textbox", { name: "Mount path" }).fill("/uploads")
  // The default class keeps it on one server; a cluster with several offers better.
  await expect(form.getByRole("radio", { name: /A copy on each of 2 servers/ })).toBeChecked()
  // A disk of one server has no size to ask: nothing holds it to one.
  await form.getByRole("radio", { name: /On one server only/ }).click()
  await expect(form.getByRole("textbox", { name: "Size" })).toHaveCount(0)
  await expect(form).toContainText("It has no size limit of its own")
  await form.getByRole("radio", { name: /A copy on each of 2 servers/ }).click()
  await expect(form.getByRole("textbox", { name: "Size" })).toBeVisible()
  await expect(form).toContainText("files already in /uploads aren't moved")
  await expect(form).toContainText("they all have to run on one server")
  await expect(form).not.toContainText("ReadWriteOnce")

  // Two replicas share the disk, which the plan warns about first.
  await form.getByRole("button", { name: "Add disk" }).click()
  const plan = page.getByRole("dialog", { name: "Add disk" }).last()
  await expect(plan).toContainText("Replicas on other servers won't start.")
  await plan.getByRole("button", { name: "Add disk" }).click()
  await expect(form).toBeHidden()

  await storage.getByRole("button", { name: "Edit /uploads" }).click()
  expect(await claims(page, "shop")).toEqual([...before, "web-uploads"].sort())
  await page.getByRole("dialog").getByRole("button", { name: "Delete disk" }).click()
  const deletion = page.getByRole("dialog", { name: /^Delete / })
  const apply = deletion.getByRole("button", { name: "Delete disk" })
  await expect(deletion).toContainText("web can no longer read the files in /uploads.")
  await expect(deletion).toContainText(/backup/)
  await expect(apply).toBeDisabled()
  await deletion.getByRole("textbox").fill("web-uploads")
  await apply.click()
  await expect(storage).not.toContainText("/uploads")
  expect(await claims(page, "shop")).toEqual(before)
})

test("a disk of a StatefulSet is changed in place, never added or removed", async ({ page }) => {
  await page.goto("/projects/shop/services/StatefulSet/redis?tab=settings#storage")
  const storage = page.locator("#storage")
  await expect(storage).toContainText("A copy on each of vps-2 and vps-3")
  await expect(storage.getByRole("button", { name: "Add disk" })).toHaveCount(0)
  await storage.getByRole("button", { name: "Edit /data" }).click()
  const drawer = page.getByRole("dialog")
  await expect(drawer.getByRole("textbox", { name: "Size" })).toBeVisible()
  await expect(drawer.getByRole("button", { name: /disk$/ })).toHaveCount(0)
})

test("a deletion lists what was made for the service, not that nothing else uses it", async ({
  page,
}) => {
  await page.route("**/api/v1/projects/shop/plan", async (route) => {
    // The demo has no service that can be deleted: the plan of a restart stands in for it.
    const restart = { op: "restart", workload: { kind: "Deployment", name: "web" } }
    const response = await route.fetch({ postData: { changes: [restart] } })
    const plan = (await response.json()) as Schemas.PlanResponse
    const target = { kind: "Deployment", name: "web" }
    const warnings: Schemas.PlanWarning[] = [
      { type: "deletesOwned", target, objects: [{ kind: "Secret", name: "web-tls" }] },
      {
        type: "deletesOwned",
        target: { kind: "Cluster", name: "orders" },
        objects: [{ kind: "Secret", name: "orders-app" }],
      },
    ]
    await route.fulfill({ response, json: asking({ ...plan, warnings }) })
  })
  await page.goto("/projects/shop/services/Deployment/web?tab=settings")
  await page.getByRole("button", { name: "Delete service" }).click()
  const review = page.getByRole("dialog")
  await expect(review).toContainText("Also deletes what was made for orders: Secret orders-app.")
  await expect(review).toContainText("The objects Zeabur OSS created are selected.")
  await expect(review).not.toContainText(/nothing else uses|Only this service uses/)
})

test("a new disk asks for a storage class when the cluster can't choose one", async ({ page }) => {
  await change(page, "getProjectStorage", ["shop"], (storage) => ({
    ...storage,
    classes:
      "items" in storage.classes
        ? {
            items: storage.classes.items.map((c) => ({
              ...c,
              default: false,
              provisioner: "kubernetes.io/no-provisioner",
            })),
          }
        : storage.classes,
  }))
  await page.goto("/projects/shop/services/Deployment/web?tab=settings#storage")
  await page.locator("#storage").getByRole("button", { name: "Add disk" }).click()
  const form = page.getByRole("dialog", { name: "Add disk" }).first()
  await form.getByRole("textbox", { name: "Mount path" }).fill("/uploads")
  await expect(form.getByRole("combobox", { name: "Storage class" })).toHaveCount(0)
  await form.getByRole("button", { name: "Add disk" }).click()
  await expect(form).toContainText("Choose one, or the disk stays pending.")
  await expect(page.getByRole("dialog", { name: "Add disk" })).toHaveCount(1)
  await form.getByRole("combobox", { name: "Storage class" }).click()
  await page.getByRole("option", { name: /local-path/ }).click()
  await expect(form).not.toContainText("the disk stays pending")
})

test("on a phone the bar has the names of the edits only", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  const settings = await open(page)
  await settings.getByRole("textbox", { name: "Replicas" }).fill("7")
  await settings.getByRole("textbox", { name: "Maximum memory" }).fill("777Mi")
  const bar = page.locator("[data-slot=draft-bar]")
  await expect(bar.getByText("Maximum memory")).toBeVisible()
  const buttons = bar.getByRole("button")
  await expect(buttons).toHaveText(["Details", "Discard", "Apply"])
  // At the end of the text, at every width.
  const right = async (name: string) => {
    const box = await bar.getByRole("button", { name, exact: true }).boundingBox()
    return (box?.x ?? 0) + (box?.width ?? 0)
  }
  expect(await right("Discard")).toBeLessThan(await right("Apply"))
  const edge = await bar.boundingBox()
  expect((edge?.x ?? 0) + (edge?.width ?? 0) - (await right("Apply"))).toBeLessThan(24)
  await expect(bar.getByText("→ 777 MiB")).toBeHidden()
  await page.setViewportSize({ width: 1440, height: 900 })
  await expect(bar.getByText("→ 777 MiB")).toBeVisible()
})

test("a service whose volume does not exist has no empty Backups section", async ({ page }) => {
  await page.goto("/projects/lab/services/Deployment/editor?tab=settings")
  const title = page.locator("#storage-backups")
  await expect(title).toBeAttached()
  await expect(title).toBeHidden()
})

test("automatic replicas do not block a CPU edit", async ({ page }) => {
  await changing(page, "shop", (s) =>
    s.name === "api" && s.replicas ? { ...s, replicas: { ...s.replicas, desired: 1001 } } : s,
  )
  await change(page, "getProjectScaling", ["shop"], (body) => ({
    ...body,
    items: [],
    horizontal: [{ kind: "Deployment" as const, name: "api" }],
  }))
  const settings = await open(page, "api")
  const replicas = settings.getByRole("textbox", { name: "Replicas" })
  await expect(replicas).toHaveValue("1001")
  await expect(replicas).toBeDisabled()
  await settings.getByLabel("Maximum CPU").fill("1")
  await expect(review(page)).toBeEnabled()
  await expect(replicas).toHaveAttribute("aria-invalid", "false")
})

test("patch updates follow the edited version", async ({ page }) => {
  await page.route("**/api/v1/cluster/capabilities", (route) =>
    route.fulfill({ json: { items: [] } }),
  )
  const settings = await open(page, "api")
  await settings.getByRole("textbox", { name: "Version" }).fill("2.4.0")
  await settings.getByRole("combobox", { name: "Automatic updates" }).click()
  await page.getByRole("option", { name: "Patch releases only" }).click()
  await expect(settings).toContainText("2.4.x")
})

test("a manual deployment keeps its repository visible in Settings and above both build actions on a phone", async ({
  page,
}) => {
  await page.route("**/api/v1/cluster/capabilities", (route) =>
    route.fulfill({ json: { items: [] } }),
  )
  const service = "/projects/lab/services/Deployment/storefront"
  const repository = "github.com/example/storefront.git"
  await page.setViewportSize({ width: 860, height: 900 })
  await page.goto(`${service}?tab=settings`)
  const main = page.getByRole("main")
  await expect(main.getByText(repository, { exact: true })).toHaveAttribute(
    "title",
    `https://${repository}`,
  )
  await expect(main).toContainText("Zeabur Builder builds this repository.")
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto(`${service}?tab=deployments`)
  const source = main.getByText(repository, { exact: true })
  await expect(source).toBeVisible()
  const bottom = await source.evaluate((node) => node.getBoundingClientRect().bottom)
  for (const name of ["Build settings", "Build again"]) {
    const action = main.getByRole("button", { name, exact: true })
    await expect(action).toBeVisible()
    expect(
      await action.evaluate((node) => node.getBoundingClientRect().top),
    ).toBeGreaterThanOrEqual(bottom)
  }
})

test("the output folder is set, shown again and removed in the build options", async ({ page }) => {
  await page.goto("/projects/blog/services/Deployment/docs?tab=settings")
  const edit = page.getByRole("button", { name: "Edit Build options" })
  const drawer = page.getByRole("dialog")
  const folder = drawer.getByRole("textbox", { name: "Output folder" })
  const save = drawer.getByRole("button", { name: "Save", exact: true })
  await edit.click()
  await expect(folder).toHaveValue("")
  await folder.fill("../dist")
  await save.click()
  await expect(drawer).toContainText("A folder in the root directory, like dist.")
  await folder.fill("docs/.vitepress/dist")
  const planned = page.waitForRequest("**/api/v1/projects/blog/plan")
  await save.click()
  const asked = (await planned).postData()
  expect(asked).toContain("docs/.vitepress/dist")
  await expect(drawer).toBeHidden()

  const build = page.locator("#build")
  await expect(build).toContainText("Output folder set")
  await edit.click()
  await expect(folder).toHaveValue("docs/.vitepress/dist")
  await expect(drawer.getByRole("listitem")).toHaveText([/NPM_TOKEN/])
  await folder.fill("")
  await save.click()
  // Its variables are keys of a Secret, whose old values are not kept.
  await expect(drawer).toContainText("RAILPACK_SPA_OUTPUT_DIR")
  await expect(drawer).toContainText("RAILPACK_STATIC_FILE_ROOT")
  await drawer.getByRole("button", { name: "Save build options" }).click()
  await expect(drawer).toBeHidden()
  await expect(build).not.toContainText("Output folder set")
})

test("an output folder set by hand does not stop another build option", async ({ page }) => {
  await change(page, "getProjectBuilds", ["blog"], (body) => ({
    ...body,
    builds: body.builds.map((build) => ({ ...build, outputDir: "/app/my site" })),
  }))
  await page.goto("/projects/blog/services/Deployment/docs?tab=settings")
  await page.getByRole("button", { name: "Edit Build options" }).click()
  const drawer = page.getByRole("dialog")
  await expect(drawer.getByRole("textbox", { name: "Output folder" })).toHaveValue("/app/my site")
  await drawer.getByLabel("Add or replace").fill("SENTRY_TOKEN=s3cret")
  await drawer.getByRole("button", { name: "Save", exact: true }).click()
  await expect(drawer).toBeHidden()
})

test("without the right to read secrets, the build options list the folder's variable", async ({
  page,
}) => {
  const name = "RAILPACK_SPA_OUTPUT_DIR"
  await change(page, "getProjectBuilds", ["blog"], (body) => ({
    ...body,
    builds: body.builds.map((build) => ({
      ...build,
      env: [...build.env, { name, secretName: "docs-build-env", key: name }],
    })),
  }))
  await refusePath(page, "projects/blog/secrets/docs-build-env/reveal")
  await page.goto("/projects/blog/services/Deployment/docs?tab=settings")
  await page.getByRole("button", { name: "Edit Build options" }).click()
  const drawer = page.getByRole("dialog")
  await expect(drawer.getByRole("listitem")).toHaveText([/NPM_TOKEN/, /RAILPACK_SPA_OUTPUT_DIR/])
  await expect(drawer.getByRole("textbox", { name: "Output folder" })).toHaveCount(0)
})

test("build options plan the paths and variables with one request", async ({ page }) => {
  const asked: string[] = []
  page.on("request", (request) => {
    if (request.method() === "POST") asked.push(new URL(request.url()).pathname)
  })
  await page.goto("/projects/blog/services/Deployment/docs?tab=settings")
  await page.getByRole("button", { name: "Edit Build options" }).click()
  const drawer = page.getByRole("dialog")
  const review = drawer.getByRole("button", { name: "Save", exact: true })
  await expect(review).toBeDisabled()
  await drawer.getByRole("button", { name: "Remove", exact: true }).click()
  await drawer.getByLabel("Add or replace").fill("SENTRY_TOKEN=s3cret")
  await review.click()
  await expect(drawer).toContainText("NPM_TOKEN")
  await expect(drawer).toContainText("SENTRY_TOKEN")
  await expect(drawer).toContainText("A deleted value can't be restored here.")
  expect(asked.filter((path) => path.startsWith("/api/v1/projects/blog/"))).toEqual([
    "/api/v1/projects/blog/plan",
  ])
})
