import type { Locator, Page, Request } from "@playwright/test"

import denied from "../../../fixtures/component-job-denied.json" with { type: "json" }
import scenes from "../../../fixtures/component-progress.json" with { type: "json" }
import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"

const installed = (page: Page) =>
  page.getByRole("list", { name: "Installed", exact: true }).getByRole("listitem")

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
    return route.fulfill({ json: { plan: changed(plan, route.request()), written: [] } })
  })
  await page.goto("/cluster/components")
  await page.getByRole("button", { name: "VictoriaLogs" }).click()
  return { drawer: page.getByRole("dialog", { name: "VictoriaLogs" }), applied }
}

const lastState = {
  waiting: { verdict: "waiting", next: "wait", continues: true },
  failed: { verdict: "failed", next: "check", continues: false },
  ready: { verdict: "done", next: undefined, continues: false },
  pending: { verdict: "needsReview", next: "review", continues: false },
} as const

/** The plan with the state of its last step. */
const withLast = (plan: Plan, patch: Partial<Schemas.ComponentStep>): Plan => ({
  ...plan,
  next: patch.state === "pending" ? plan.next : undefined,
  progress: {
    ...plan.progress,
    step: plan.steps.at(-1)?.id,
    ...lastState[patch.state ?? "pending"],
    cause: patch.chart?.job?.failure,
  },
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
  await expect(installed(page).filter({ hasText: "VictoriaLogs" })).toContainText(
    "Waiting for VictoriaLogs to be ready",
  )
  await expect(page.getByRole("button", { name: "VictoriaLogs" }).getByRole("status")).toHaveText(
    "Waiting for VictoriaLogs to be ready, Step 2 of 2",
  )
})

test("an install that goes on in a new page keeps the values of the steps to come", async ({
  page,
}) => {
  let operatorReady = false
  const { drawer, applied } = await openLogs(page, (plan) => {
    const [operator, ...rest] = plan.steps
    if (!operator || applied.length === 0) return plan
    if (operatorReady) return withLast(plan, { state: "pending" })
    return {
      ...plan,
      next: undefined,
      progress: { ...plan.progress, ...lastState.waiting, step: operator.id },
      steps: [{ ...operator, state: "waiting" }, ...rest],
    }
  })
  const retention = drawer.getByRole("combobox", { name: "Keep logs for" })
  await retention.click()
  await page.getByRole("option", { name: "30 days" }).click()
  await drawer.getByRole("button", { name: "Install", exact: true }).click()
  await expect(drawer.getByRole("status")).toContainText("You can close this")

  page.on("dialog", (dialog) => void dialog.accept())
  operatorReady = true
  await page.reload()
  await page.getByRole("button", { name: "VictoriaLogs" }).click()
  await expect(retention).toContainText("30 days")
  const before = applied.length
  await drawer.getByRole("button", { name: /^(Install|Continue)$/ }).click()
  await expect.poll(() => applied.length).toBeGreaterThan(before)
  expect(JSON.stringify(applied.at(-1)?.postDataJSON())).toContain('"30d"')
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

test("a failed install names the cause without offering a no-op retry", async ({ page }) => {
  let failed = false
  const { drawer, applied } = await openLogs(page, (plan, request) => {
    if (request.url().endsWith("/apply")) {
      failed = true
      return withLast(plan, { state: "failed" })
    }
    if (!failed) return plan
    return withLast(plan, {
      state: "failed",
      chart: {
        job: { name: "helm-install-logs", namespace: "kube-system", failure: "imagePull" },
        workloads: 1,
        readyWorkloads: 0,
        deployedOutside: false,
      },
    })
  })
  await drawer.getByRole("button", { name: "Install", exact: true }).click()
  await expect(drawer).toContainText("The installer couldn't pull its image")
  await expect(drawer).toContainText("can reach the image registry")
  await expect(drawer.getByRole("link", { name: "View logs" })).toBeHidden()
  await expect(drawer.getByRole("button", { name: "Install again" })).toBeHidden()
  expect(applied[0]?.postDataJSON().step.id).toBeTruthy()
})

test("an install that failed before the page opened still says why", async ({ page }) => {
  const { drawer, applied } = await openLogs(page, (plan) =>
    withLast(plan, {
      state: "failed",
      message: "private cluster message",
      chart: {
        job: { name: "helm-install-logs", namespace: "kube-system", failure: "chartNotFound" },
        workloads: 0,
        readyWorkloads: 0,
        deployedOutside: false,
      },
    }),
  )
  await expect(drawer).toContainText("The requested package or version wasn't found")
  await expect(drawer.getByRole("link", { name: "View logs" })).toBeVisible()
  await expect(drawer).not.toContainText("private cluster message")
  await expect(drawer.getByRole("button", { name: "Install again" })).toBeHidden()
  expect(applied).toHaveLength(0)
})

test("Open settings opens this component's YAML when there are no form fields", async ({
  page,
}) => {
  const { drawer, applied } = await openLogs(page, (plan) => {
    const failed = withLast(plan, { state: "failed" })
    return { ...failed, forms: {}, progress: { ...failed.progress, next: "changeSettings" } }
  })
  await drawer.getByRole("button", { name: "Open settings" }).click()
  await expect(drawer.locator(".cm-content").first()).toBeVisible()
  expect(applied).toEqual([])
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
async function alreadyInstalled(
  page: Page,
  component: string,
  displayName: string,
  unfinished: string[] = [],
) {
  const response = await page.request.get("/api/v1/cluster/capabilities")
  const list = (await response.json()) as Schemas.CapabilityList
  const installations = [{ component, displayName, running: true, source: "zeabur" as const }]
  await page.route("**/api/v1/cluster/capabilities", (route) =>
    route.fulfill({
      json: {
        ...list,
        unfinished,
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
    "You don't have permission to see which services use this component.",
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

async function serveProgress(page: Page, progress: Schemas.ComponentProgress) {
  const { component, verdict, completed, step, waitsFor } = progress
  const settings = verdict === "needsInput" ? await installPlan(page, component) : undefined
  const ids = new Set([...(completed ?? []), ...(step ? [step] : [])])
  const steps = [...ids].map((id) => ({
    id,
    component,
    release: id.split("/")[1],
    writes: [],
    state: completed?.includes(id)
      ? "ready"
      : verdict === "failed"
        ? "failed"
        : waitsFor
          ? "waiting"
          : "pending",
    waitsFor: id === step ? waitsFor : undefined,
    chart:
      id === step && waitsFor?.kind === "Job"
        ? {
            job: {
              name: waitsFor.name,
              namespace: waitsFor.namespace,
              failure: progress.cause,
            },
            workloads: 0,
            readyWorkloads: 0,
            deployedOutside: false,
          }
        : undefined,
  }))
  await page.route(`**/cluster/components/${component}/plan`, (route) =>
    route.fulfill({
      json: {
        progress,
        steps,
        components: [component],
        action: "install",
        catalogVersion: "0.8.0",
        checks: [],
        warnings: [],
        releases: settings?.releases ?? [],
        forms: settings?.forms ?? {},
        secrets: settings?.secrets ?? [],
        leftovers: [],
        done: verdict === "done",
        next: verdict === "needsReview" ? step : undefined,
      },
    }),
  )
}

async function checkNext(drawer: Locator, name: string) {
  if (name === "abort") {
    await expect(drawer).toContainText("將 K3s 更新到 v1.36.3 或同系列更新的版本，再回來套用變更。")
    await expect(drawer.getByRole("link", { name: /K3s/ })).toHaveAttribute(
      "href",
      /upgrade\/steps\/#/,
    )
  }
  if (name === "releaseDenied") await expect(drawer).toContainText("管理員")
  if (name === "needsInput") {
    await drawer.getByRole("button", { name: "開啟設定" }).click()
    await expect(drawer.getByRole("textbox", { name: "OAuth 用戶端 ID" })).toBeFocused()
  }

  if (name === "logDenied") await expect(drawer).toContainText("更新 K3s 後，再回來套用變更。")
}

test.describe("component progress", () => {
  test.use({ locale: "zh-TW" })
  const verdicts = {
    running: "正在安裝",
    waiting: "正在等待 cert-manager 就緒",
    failed: "安裝失敗",
    failedAndTryingAgain: "安裝失敗，正在自動重試",
    needsInput: "需要填寫設定",
    needsReview: "還有變更要套用",
    resultUnknown: "讀不到安裝結果",
    done: "已安裝",
  } satisfies Record<Schemas.Verdict, string>

  test("jobDenied", async ({ page }) => {
    await alreadyInstalled(page, "cert-manager", "cert-manager", ["cert-manager"])
    await page.route("**/cluster/components/cert-manager/plan", (route) =>
      route.fulfill({
        status: 403,
        json: {
          type: "/problems/forbidden",
          title: "Forbidden",
          kind: "forbidden",
          summary: { key: "problem.summary.forbidden" },
          status: 403,
          detail: "private cluster message",
          fix: "",
          denied,
        },
      }),
    )
    await page.goto("/cluster/components?component=cert-manager")
    const drawer = page.getByRole("dialog")
    const details = drawer.getByRole("button", { name: "詳細資料" })
    await expect(details).toHaveAttribute("aria-expanded", "false")
    await expect(drawer.getByText(/kube-system/)).toBeHidden()
    await details.click()
    await expect(drawer.getByText(/kube-system\/helm-install-cert-manager/)).toBeVisible()
    await expect(page.locator("main li").filter({ hasText: "cert-manager" }).first()).toContainText(
      "無法更新進度",
    )
    await expect(drawer).not.toContainText("private cluster message")
    await expect(drawer.getByRole("button", { name: "再試一次" })).toBeEnabled()
  })

  // Use the same observations as the API and CLI, including after a reload.
  for (const [name, scene] of Object.entries(scenes)) {
    test(name, async ({ page }) => {
      const progress = scene as Schemas.ComponentProgress
      const { component, verdict, step, waitsFor } = progress
      const displayName =
        component === "cert-manager" ? "cert-manager" : "Tailscale Kubernetes operator"
      await alreadyInstalled(page, component, displayName, verdict === "done" ? [] : [component])
      await serveProgress(page, progress)
      const writes: string[] = []
      page.on("request", (request) => {
        if (request.url().endsWith("/apply")) writes.push(request.url())
      })
      await page.goto(`/cluster/components?component=${component}`)
      const drawer = page.getByRole("dialog")
      await expect(drawer).toContainText(verdicts[verdict])
      if (verdict !== "done")
        await expect(
          page.locator("main li").filter({ hasText: displayName }).first(),
        ).toContainText(verdicts[verdict])
      const details = drawer.getByRole("button", { name: "詳細資料" })
      await expect(details).toHaveAttribute("aria-expanded", "false")
      const raw = /cert-manager\/|tailscale-operator\/|kube-system|JobRunning|pods\/log/
      expect(await drawer.innerText()).not.toMatch(raw)
      await checkNext(drawer, name)
      await details.click()
      if (step) await expect(drawer.getByText(step, { exact: true }).first()).toBeVisible()
      if (waitsFor?.reason) await expect(drawer.getByText(waitsFor.reason)).toBeVisible()
      if (name === "logDenied") {
        await expect(drawer).toContainText("get pods/log")
        await expect(drawer.getByRole("link", { name: "檢視日誌" })).toBeHidden()
      }
      await page.reload()
      await expect(drawer).toContainText(verdicts[verdict])
      expect(writes).toEqual([])
    })
  }
})

test("reopening the drawer reads the progress of an install again", async ({ page }) => {
  const unknown = scenes.releaseDenied as Schemas.ComponentProgress
  await alreadyInstalled(page, unknown.component, "cert-manager", [unknown.component])
  await serveProgress(page, unknown)
  await page.goto(`/cluster/components?component=${unknown.component}`)
  const drawer = page.getByRole("dialog")
  await expect(drawer).toContainText("Couldn't read the installation result")
  await drawer.getByRole("button", { name: "Close" }).click()
  await expect(drawer).toBeHidden()
  await serveProgress(page, { ...unknown, verdict: "failed", next: undefined })
  await page.getByRole("button", { name: "cert-manager", exact: true }).click()
  await expect(drawer).toContainText("Install failed")
})

test("an install whose answer was lost can go on once the cluster has caught up", async ({
  page,
}) => {
  const component = "keda"
  const running = { ...(scenes.running as Schemas.ComponentProgress), component }
  await page.goto("/cluster/components")
  await page.getByRole("button", { name: "KEDA", exact: true }).click()
  const drawer = page.getByRole("dialog")
  const install = drawer.getByRole("button", { name: "Install", exact: true })
  await expect(install).toBeEnabled()
  let sent = false
  await page.route(`**/cluster/components/${component}/apply`, (route) => {
    sent = true
    return route.abort()
  })
  const real = await installPlan(page, component)
  let ended = false
  await page.route(`**/cluster/components/${component}/plan`, (route) => {
    if (!sent) return route.fulfill({ json: real })
    const progress = ended
      ? {
          ...(scenes.interrupted as Schemas.ComponentProgress),
          component,
          completed: [real.steps[0].id],
        }
      : { ...running, continues: true }
    const next = ended ? real.steps.at(-1)?.id : undefined
    const steps = real.steps.map((s, i) => (ended && i === 0 ? { ...s, state: "ready" } : s))
    return route.fulfill({ json: { ...real, steps, next, progress } })
  })
  await install.click()
  await expect(drawer).toContainText("Installing")
  ended = true
  await expect(drawer.getByRole("button", { name: "Continue" })).toBeEnabled()
})

test("the list reads the components again when an install ends in the background", async ({
  page,
}) => {
  await page.clock.install()
  const running = scenes.running as Schemas.ComponentProgress
  const { component } = running
  await alreadyInstalled(page, component, "cert-manager", [component])
  await serveProgress(page, { ...running, continues: true })
  await page.goto("/cluster/components")
  await expect(page.locator("main li").filter({ hasText: "cert-manager" }).first()).toContainText(
    "Installing",
  )
  await serveProgress(page, { ...running, verdict: "done", continues: false })
  const read = page.waitForRequest("**/api/v1/cluster/capabilities")
  await page.clock.fastForward(3_000)
  await read
})

test("during an automatic retry the person can review and apply different settings", async ({
  page,
}) => {
  const saved = { uid: "logs", resourceVersion: "2", digest: "saved" }
  let state: "new" | "retry" | "done" = "new"
  const { drawer, applied } = await openLogs(page, (plan, request) => {
    const body = request.postDataJSON() as Schemas.ComponentRequest
    const edited = JSON.stringify(body.values)?.includes('"30d"')
    if (request.url().endsWith("/apply")) state = edited ? "done" : "retry"
    if (state === "new") return plan
    if (state === "done") return { ...withLast(plan, { state: "ready" }), done: true }
    const current = {
      ...plan,
      releases: plan.releases.map((r) =>
        r.release === "logs" ? { ...r, settingsVersion: saved } : r,
      ),
    }
    if (edited && body.settingsVersions?.["victoria-logs/logs"]?.digest === saved.digest)
      return {
        ...current,
        next: "victoria-logs/logs",
        progress: { ...plan.progress, completed: ["victoria-metrics-operator/operator"] },
      }
    const failed = withLast(current, { state: "failed" })
    return {
      ...failed,
      progress: {
        ...failed.progress,
        release: "victoria-logs/logs",
        verdict: "failedAndTryingAgain",
        next: "changeSettings",
        continues: true,
      },
    }
  })
  await drawer.getByRole("button", { name: "Install", exact: true }).click()
  await expect(drawer).toContainText("trying again automatically")
  await drawer.getByRole("button", { name: "Open settings" }).click()
  const keep = drawer.getByRole("combobox", { name: "Keep logs for" })
  await expect(keep).toBeFocused()
  await keep.click()
  await page.getByRole("option", { name: "30 days" }).click()
  await drawer.getByRole("button", { name: "Review changes" }).click()
  await drawer.getByRole("button", { name: "Continue", exact: true }).click({ timeout: 5000 })
  await expect(drawer).toContainText("Installed")
  expect(
    applied.map((request) => (request.postDataJSON() as Schemas.ComponentStepRequest).step.id),
  ).toEqual(["victoria-metrics-operator/operator", "victoria-logs/logs"])
  expect(applied.at(-1)?.postData()).toContain('"30d"')
})

test("a removal with the drawer closed returns the component to Can be installed", async ({
  page,
}) => {
  await alreadyInstalled(page, "keda", "KEDA")
  const plan = await installPlan(page, "keda")
  const removal: Plan = {
    ...plan,
    action: "remove",
    progress: { ...plan.progress, action: "remove" },
    steps: plan.steps.map((step) => ({
      ...step,
      writes: step.writes.map((write) => ({ ...write, op: "delete", uid: "original" })),
    })),
  }
  await page.route("**/api/v1/cluster/components/keda/plan", (route) =>
    route.fulfill({
      json:
        route.request().postDataJSON().action === "remove"
          ? removal
          : { ...withLast(plan, { state: "ready" }), done: true },
    }),
  )
  await page.route("**/api/v1/cluster/components/keda/apply", async (route) => {
    await page.unroute("**/api/v1/cluster/capabilities")
    await route.fulfill({
      json: { plan: { ...withLast(removal, { state: "ready" }), done: true }, written: [] },
    })
  })
  await page.goto("/cluster/components")
  await installed(page).getByRole("button", { name: "KEDA", exact: true }).click()
  await page
    .getByRole("dialog", { name: "KEDA", exact: true })
    .getByRole("button", { name: "Remove" })
    .click()
  await page
    .getByRole("dialog", { name: "Remove KEDA" })
    .getByRole("button", { name: "Remove", exact: true })
    .click()
  await expect(page.getByRole("dialog")).toBeHidden()
  await expect(page.getByRole("status").filter({ hasText: "Removed" })).toBeVisible()
  await expect(
    page
      .getByRole("list", { name: "Can be installed" })
      .getByRole("button", { name: "KEDA", exact: true }),
  ).toBeVisible({ timeout: 5000 })
})
