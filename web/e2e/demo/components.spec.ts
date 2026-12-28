import type { Page, Request } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"

const installed = (page: Page) =>
  page.getByRole("list", { name: "Installed" }).getByRole("listitem")

test("the installed components have the catalog's names and summaries, with their state", async ({
  page,
}) => {
  await page.goto("/cluster/components")
  await expect(installed(page).filter({ hasText: "Traefik Proxy" })).toContainText("Running")
  await expect(installed(page).filter({ hasText: "cert-manager" })).toContainText(
    "Issues TLS certificates for your domains",
  )
})

test("a component that is down comes first, with the workload to blame and its logs", async ({
  page,
}) => {
  await page.route("**/api/v1/cluster/components/health", (route) =>
    route.fulfill({
      json: {
        items: [
          {
            component: "traefik",
            down: {
              apiVersion: "apps/v1",
              kind: "Deployment",
              name: "traefik",
              namespace: "kube-system",
            },
          },
        ],
      },
    }),
  )
  await page.goto("/cluster/components")
  const first = installed(page).first()
  await expect(first).toContainText("Stopped working")
  await expect(first).toContainText("traefik has no ready replica")
  await first.getByRole("link", { name: "View logs" }).click()
  await expect(page).toHaveURL(/kube-system.*traefik.*logs/)
})

test("a search finds a component by its summary or its id, and its details open from the row", async ({
  page,
}) => {
  await page.goto("/cluster/components")
  const search = page.getByRole("searchbox", { name: "Search components" })
  await search.fill("nothing like this")
  await expect(page.getByText("No components match")).toBeVisible()
  await page.getByRole("button", { name: "Clear search" }).click()

  await search.fill("keda-http")
  await expect(page.getByRole("button", { name: "KEDA HTTP Add-on" })).toBeVisible()
  await search.fill("postgres")
  await page.getByRole("button", { name: "CloudNativePG" }).click()
  const drawer = page.getByRole("dialog", { name: "CloudNativePG" })
  await expect(drawer).toContainText("Runs PostgreSQL databases")
  await expect(drawer.getByRole("button", { name: "Install", exact: true })).toBeEnabled()
})

type Plan = Schemas.ComponentPlan

/** The demo's plan to install `id`. A test answers from it, so no request is open when it ends. */
async function installPlan(page: Page, id: string): Promise<Plan> {
  const response = await page.request.post(`/api/v1/cluster/components/${id}/plan`, {
    data: { action: "install" },
  })
  expect(response.ok()).toBe(true)
  return (await response.json()) as Plan
}

/** VictoriaLogs, open to install. Every plan and apply of it answers as `changed` says; the
 * applies are kept. */
async function openLogs(page: Page, changed: (plan: Plan, request: Request) => Plan = (p) => p) {
  const plan = await installPlan(page, "victoria-logs")
  const applied: Request[] = []
  await page.route("**/api/v1/cluster/components/victoria-logs/plan", (route) =>
    route.fulfill({ json: changed(plan, route.request()) }),
  )
  await page.route("**/api/v1/cluster/components/victoria-logs/apply", (route) => {
    applied.push(route.request())
    return route.fulfill({ json: { plan: changed(plan, route.request()), writes: [] } })
  })
  await page.goto("/cluster/components")
  await page.getByRole("button", { name: "VictoriaLogs" }).click()
  return { drawer: page.getByRole("dialog", { name: "VictoriaLogs" }), applied }
}

/** The plan with the state of its last step. */
const withLast = (plan: Plan, patch: Partial<Schemas.ComponentStep>): Plan => ({
  ...plan,
  steps: plan.steps.map((step, i) =>
    i === plan.steps.length - 1 ? { ...step, ...patch } : { ...step, state: "ready" },
  ),
})

test("install starts at once with the chosen values and goes on when the drawer closes", async ({
  page,
}) => {
  const { drawer, applied } = await openLogs(page, (plan, request) =>
    request.url().endsWith("/apply") ? withLast(plan, { state: "waiting" }) : plan,
  )
  await expect(drawer).toContainText("Needs more permissions")
  const permissions = drawer.getByRole("button", { name: "View permissions" })
  await expect(permissions).toHaveAttribute("aria-expanded", "false")
  await permissions.click()
  await expect(permissions).toHaveAttribute("aria-expanded", "true")
  await drawer.getByRole("combobox", { name: "Keep logs for" }).click()
  await page.getByRole("option", { name: "30 days" }).click()
  await drawer.getByRole("button", { name: "Install", exact: true }).click()
  await expect(drawer.getByRole("status")).toContainText("You can close this")
  expect(JSON.stringify(applied[0]?.postDataJSON())).toContain('"30d"')

  await drawer.getByRole("button", { name: "Close" }).click()
  await expect(installed(page).filter({ hasText: "VictoriaLogs" })).toContainText("Installing")
})

test("leaving a stored Secret blank sends no replacement", async ({ page }) => {
  const component = "victoria-logs"
  const key = "logs/auth/token"
  const { drawer, applied } = await openLogs(page, (plan, request) => {
    if (request.url().endsWith("/apply"))
      return { ...withLast(plan, { state: "ready" }), done: true }
    return {
      ...plan,
      secrets: [{ component, key, input: "token", state: "kept" }],
      forms: {
        [component]: {
          groups: [],
          inputs: [
            {
              name: "token",
              label: "Access token",
              description: "Lets the logs in.",
              required: true,
              schema: { type: "string" },
              secret: { name: "auth", key: "token" },
            },
          ],
        },
      },
    }
  })
  const token = drawer.getByLabel("Access token")
  await expect(token).toHaveValue("")
  await expect(token).toHaveAccessibleDescription(
    "Lets the logs in. Set at the last install. Paste a new value to replace it.",
  )
  await token.fill("replacement")
  await token.clear()
  await drawer.getByRole("button", { name: "Install", exact: true }).click()
  await expect.poll(() => applied.length).toBeGreaterThan(0)
  const request = applied[0]?.postDataJSON() as Schemas.ComponentRequest
  expect(request.values?.[component]?.secrets).toBeUndefined()
})

test("a failed install says why and what to check, and tries again from the same place", async ({
  page,
}) => {
  const { drawer, applied } = await openLogs(page, (plan, request) =>
    request.url().endsWith("/apply")
      ? withLast(plan, {
          state: "failed",
          chart: {
            job: { name: "helm-install-logs", namespace: "kube-system", failure: "imagePull" },
            workloads: 1,
            readyWorkloads: 0,
            deployedOutside: false,
          },
        })
      : plan,
  )
  await drawer.getByRole("button", { name: "Install", exact: true }).click()
  await expect(drawer).toContainText("The installer couldn't pull its image")
  await expect(drawer).toContainText("can reach the image registry")
  await expect(drawer.getByRole("link", { name: "View logs" })).toBeVisible()
  await drawer.getByRole("button", { name: "Install again" }).click()
  await expect.poll(() => applied.length).toBeGreaterThan(1)
})

test("an install that failed before the page opened still says why", async ({ page }) => {
  const { drawer, applied } = await openLogs(page, (plan) =>
    withLast(plan, { state: "failed", message: "The chart needs a newer Kubernetes." }),
  )
  await expect(drawer).toContainText("The chart needs a newer Kubernetes.")
  await expect(drawer.getByRole("button", { name: "Install again" })).toBeVisible()
  expect(applied).toHaveLength(0)
})

test("another tool's values stay until the person chooses Zeabur's", async ({ page }) => {
  const { drawer, applied } = await openLogs(page, (plan, request) => {
    const taken = JSON.stringify(request.postDataJSON()).includes(".spec.retentionPeriod")
    const [write, ...rest] = plan.steps.at(-1)?.writes ?? []
    if (!write) return plan
    const conflicts = [
      {
        field: ".spec.retentionPeriod",
        manager: "kubectl",
        controller: false,
        now: "90d\n",
        zeabur: "14d\n",
      },
    ]
    return withLast(plan, {
      state: request.url().endsWith("/apply") ? "waiting" : "pending",
      writes: [{ ...write, conflicts, takeOver: taken }, ...rest],
    })
  })
  await expect(drawer).toContainText("1 setting changed with another tool")
  await expect(drawer).toContainText("Changed by kubectl")
  expect(applied).toHaveLength(0)
  await drawer.getByRole("button", { name: "Use Zeabur OSS settings" }).click()
  await expect(drawer.getByRole("status")).toContainText("You can close this")
  expect(JSON.stringify(applied[0]?.postDataJSON())).toContain(".spec.retentionPeriod")
})

test("a setting taken over stays so when the next plan asks for something else", async ({
  page,
}) => {
  const { drawer, applied } = await openLogs(page, (plan, request) => {
    const taken = JSON.stringify(request.postDataJSON()).includes(".spec.retentionPeriod")
    const [write, ...rest] = plan.steps.at(-1)?.writes ?? []
    if (!write) return plan
    const conflicts = [{ field: ".spec.retentionPeriod", manager: "kubectl", controller: false }]
    const next = withLast(plan, {
      state: request.url().endsWith("/apply") ? "waiting" : "pending",
      writes: [{ ...write, conflicts, takeOver: taken }, ...rest],
    })
    if (!taken) return next
    const databases = [{ namespace: "shop", name: "orders", members: 1 }]
    const restarts = { type: "restarts" as const, component: "cloudnative-pg", databases }
    return { ...next, warnings: [...next.warnings, restarts] }
  })
  await drawer.getByRole("button", { name: "Use Zeabur OSS settings" }).click()
  await expect(drawer).toContainText("shop/orders")
  expect(applied).toHaveLength(0)
  await drawer.getByRole("button", { name: "Install", exact: true }).click()
  await expect(drawer.getByRole("status")).toContainText("You can close this")
  expect(JSON.stringify(applied[0]?.postDataJSON())).toContain(".spec.retentionPeriod")
})

test("a component that K3s installed says who updates it, without a button to change it", async ({
  page,
}) => {
  await page.goto("/cluster/components")
  await page.getByRole("button", { name: "Traefik Proxy" }).click()
  const drawer = page.getByRole("dialog", { name: "Traefik Proxy" })
  await expect(drawer).toContainText("Installed and updated by K3s")
  await expect(drawer.getByRole("link", { name: /How to change it/ })).toBeVisible()
  await expect(drawer.getByRole("button", { name: "Remove" })).toHaveCount(0)
})

/** The component, installed by Zeabur and running. */
async function alreadyInstalled(page: Page, component: string, displayName: string) {
  const response = await page.request.get("/api/v1/cluster/capabilities")
  const list = (await response.json()) as Schemas.CapabilityList
  const installations = [{ component, displayName, running: true, source: "zeabur" as const }]
  await page.route("**/api/v1/cluster/capabilities", (route) =>
    route.fulfill({
      json: {
        ...list,
        items: list.items.map((capability) =>
          capability.components.some((c) => c.id === component)
            ? { ...capability, existing: true, installations }
            : capability,
        ),
      },
    }),
  )
}

test("a component says that the services using it are unread", async ({ page }) => {
  await alreadyInstalled(page, "cloudnative-pg", "CloudNativePG")
  await page.route("**/api/v1/cluster/components/cloudnative-pg/users", (route) =>
    route.fulfill({ status: 403, json: { title: "Forbidden", status: 403 } }),
  )
  await page.goto("/cluster/components")
  await page.getByRole("button", { name: "CloudNativePG" }).click()
  await expect(page.getByRole("dialog", { name: "CloudNativePG" })).toContainText(
    "You don't have permission to list the objects using this component.",
  )
})

test("a removal says what the component is for and which databases use the component", async ({
  page,
}) => {
  await alreadyInstalled(page, "cloudnative-pg", "CloudNativePG")
  // The demo has no install to remove: its install plan stands in for the removal.
  const plan = await installPlan(page, "cloudnative-pg")
  await page.route("**/api/v1/cluster/components/cloudnative-pg/plan", (route) => {
    const { action } = route.request().postDataJSON() as Schemas.ComponentRequest
    return route.fulfill({ json: { ...plan, action, done: action === "install" } })
  })
  let answerUsers = () => {}
  const asked = new Promise<void>((resolve) => {
    answerUsers = resolve
  })
  await page.route("**/api/v1/cluster/components/cloudnative-pg/users", async (route) => {
    await asked
    await route.continue()
  })
  await page.goto("/cluster/components")
  await page.getByRole("button", { name: "CloudNativePG" }).click()
  const drawer = page.getByRole("dialog", { name: "CloudNativePG" })
  const planned = page.waitForResponse(
    (response) => response.request().postData()?.includes('"remove"') ?? false,
  )
  await drawer.getByRole("button", { name: "Remove" }).click()
  await planned
  const question = page.getByRole("dialog", { name: "Remove CloudNativePG" })
  await expect(question.getByRole("button", { name: "Remove", exact: true })).toBeDisabled()
  answerUsers()
  await expect(question).toContainText("Runs PostgreSQL databases")
  await expect(question).toContainText("databases use it")
  await expect(question.getByRole("button", { name: "Remove", exact: true })).toBeEnabled()
})

test("without the catalog, the page says what still works", async ({ page }) => {
  await page.route("**/api/v1/cluster/capabilities", (route) =>
    route.fulfill({ json: { catalogueCommit: "", items: [] } }),
  )
  await page.route("**/api/v1/cluster/catalog", (route) =>
    route.fulfill({ json: { url: "https://catalog.example/", error: "connection refused" } }),
  )
  await page.goto("/cluster/components")
  await expect(page.getByText("Couldn't download the component catalog")).toBeVisible()
  await expect(page.getByRole("button", { name: "Try again" })).toBeEnabled()
})

test("a security component leads to the page with what it found", async ({ page }) => {
  await page.goto("/cluster/components")
  await page.getByRole("button", { name: "Trivy Operator" }).click()
  await page.getByRole("dialog").getByRole("link", { name: "View" }).click()
  await expect(page).toHaveURL(/\/cluster\/security$/)
  await expect(page.getByRole("dialog")).toHaveCount(0)
})

test("a component field and the YAML edit the same value and keep other settings", async ({
  page,
}) => {
  await page.goto("/cluster/components")
  await page.getByRole("searchbox", { name: "Search components" }).fill("Longhorn")
  await page.getByRole("button", { name: "Longhorn" }).click()
  const drawer = page.getByRole("dialog", { name: "Longhorn" })
  const copies = drawer.getByRole("textbox", { name: /Copies of each volume/ })
  const other = drawer.getByRole("button", { name: "Other settings and YAML" })
  const yaml = drawer.locator(".cm-content")
  await copies.fill("3")
  await other.click()
  await expect(yaml).toContainText("defaultReplicaCount: 3")
  await yaml.click()
  await page.keyboard.press("ControlOrMeta+a")
  await page.keyboard.insertText("defaultSettings: {defaultReplicaCount: 2}\nkeep: me\n")
  await drawer.getByRole("button", { name: "Apply", exact: true }).click()
  await expect(copies).toHaveValue("2")
  await copies.clear()
  await other.click()
  await expect(yaml).toContainText("keep: me")
  await expect(yaml).not.toContainText("defaultReplicaCount")
})

test("a stale drawer shows both copy counts and keeps the typed one for review", async ({
  page,
}) => {
  const path = "/api/v1/cluster/components/longhorn"
  await page.goto("/cluster/components?component=longhorn")
  const drawer = page.getByRole("dialog", { name: "Longhorn" })
  const copies = drawer.getByRole("textbox", { name: "Copies of each volume" })
  await expect(copies).toHaveAttribute("placeholder", "1")
  await copies.fill("2")

  const first = await installPlan(page, "longhorn")
  const other = {
    action: "install",
    values: {
      longhorn: {
        releases: {
          longhorn: {
            defaultSettings: { defaultReplicaCount: 3 },
            persistence: { defaultClass: true },
          },
        },
      },
    },
    settingsVersions: Object.fromEntries(
      first.releases.map((r) => [`${r.component}/${r.release}`, r.settingsVersion]),
    ),
  }
  const reviewed = await page.request.post(`${path}/plan`, { data: other })
  expect(reviewed.ok()).toBe(true)
  const plan = (await reviewed.json()) as Plan
  const saved = await page.request.post(`${path}/apply`, {
    data: {
      ...other,
      catalogVersion: plan.catalogVersion,
      step: plan.steps.find((s) => s.id === plan.next),
    },
  })
  expect(saved.ok()).toBe(true)
  await drawer.getByRole("button", { name: "Install", exact: true }).click()
  await expect(drawer).toContainText("The settings changed while you were editing.")
  await expect(drawer).toContainText("Nothing was saved. Your changes are still here.")
  await expect(copies).toHaveValue("2")
  // The default class changed too, but not in this drawer.
  await expect(drawer.getByRole("term").filter({ hasText: /^(Now|Your value)$/ })).toHaveText([
    "Now",
    "Your value",
    "Now",
  ])
  for (const [i, value] of ["3", "2", "On"].entries())
    await expect(drawer.getByRole("definition").nth(i)).toHaveText(value)
  const review = page.waitForResponse(
    (response) =>
      response.url().endsWith(`${path}/plan`) && response.request().postDataJSON().values,
  )
  await drawer.getByRole("button", { name: "Review with my changes" }).click()
  const checked = await review
  expect(checked.ok()).toBe(true)
  expect(checked.request().postDataJSON().values.longhorn.releases.longhorn).toEqual({
    defaultSettings: { defaultReplicaCount: 2 },
    persistence: { defaultClass: true },
  })
  await expect(copies).toHaveValue("2")
  const latest = await installPlan(page, "longhorn")
  expect(latest.releases.find((r) => r.release === "longhorn")?.layer).toMatchObject({
    defaultSettings: { defaultReplicaCount: 3 },
  })
})
