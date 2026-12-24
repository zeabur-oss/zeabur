import type { Page } from "@playwright/test"

import type {
  MetricsStoreSetting,
  PodSample,
  ProjectUsage,
  ServiceMetrics,
  Status,
} from "../src/api/zeabur.ts"
import { answer, answerWith } from "./api.ts"
import { expect, test } from "./fixtures.ts"

// /usage, /metrics and /settings/metrics-store are stubbed through ./api.ts, so every state shows on
// any server. ZEABUR_E2E_NAMESPACE, ZEABUR_E2E_SERVICE and ZEABUR_E2E_POD as in ui.spec.ts.
const env = (name: string, fallback = "") => process.env[name] ?? fallback
const namespace = env("ZEABUR_E2E_NAMESPACE")
const service = env("ZEABUR_E2E_SERVICE", "talker")
const pod = env("ZEABUR_E2E_POD")
const short = pod.split("-").at(-1) ?? pod
const page_ = `/projects/${encodeURIComponent(namespace)}/services/Deployment/${service}?tab=usage`
const STORE = "observability/vmsingle-vm-victoria-metrics-k8s-stack:8428"
const MiB = 2 ** 20

const forbidden = (kind: string, group = "", name?: string): Status => ({
  code: 403,
  reason: "Forbidden",
  message: `${group ? `${kind}.${group}` : kind} is forbidden`,
  details: { kind, group, name },
})

const missing: Status = { code: 404, reason: "NotFound", message: "not found" }

const measured = (pods: { pod: string; cpu: number; memory: number }[]): ProjectUsage["pods"] => ({
  items: pods.map((p) => ({
    origin: { apiVersion: "metrics.k8s.io/v1beta1", kind: "PodMetrics", name: p.pod },
    pod: p.pod,
    cpuMillicores: p.cpu,
    memoryBytes: p.memory,
    containers: [],
  })),
})

function usage(pods: ProjectUsage["pods"]): ProjectUsage {
  return {
    id: `projects/${namespace}/usage`,
    window: "15s",
    pods,
  }
}

const END = 1_760_003_600

function history(
  samples: ServiceMetrics["samples"],
  extra: Partial<ServiceMetrics> = {},
): ServiceMetrics {
  return {
    id: `projects/${namespace}/services/deployment/${service}/metrics`,
    source: { service: STORE, via: "service-proxy" },
    range: "1h",
    step: 15,
    end: new Date(END * 1000).toISOString(),
    samples,
    errors: [],
    ...extra,
  }
}

/** A sample of the pod at each of the hour's 241 steps. */
const samples = (millicores: number, bytes: number, name = pod): PodSample[] =>
  Array.from({ length: 241 }, (_, i) => {
    const wave = 1 + Math.sin(i / 20) / 4
    return {
      metadata: { name },
      timestamp: new Date((END - 3_600 + i * 15) * 1000).toISOString(),
      window: "120s",
      usage: {
        cpu: `${Math.round(millicores * wave * 1e6)}n`,
        memory: String(Math.round(bytes * wave)),
      },
    }
  })

async function stubUsage(page: Page, body: ProjectUsage) {
  await answer(page, "getProjectUsage", [namespace], body)
}

async function stubHistory(page: Page, body: ServiceMetrics) {
  await answer(page, "getServiceMetrics", [namespace, "deployment", service], body)
}

test.beforeAll(() => {
  if (!namespace || !pod) throw new Error("ZEABUR_E2E_NAMESPACE and ZEABUR_E2E_POD are not set")
})

test("the cards show the live total, and a replica without a sample is listed", async ({
  page,
}) => {
  await stubUsage(page, usage(measured([])))
  await stubHistory(page, history({ error: missing }))
  await page.goto(page_)
  const row = page
    .getByRole("region", { name: "Replicas" })
    .getByRole("row")
    .filter({ hasText: short })
  await expect(row).toContainText("No sample yet")
  await stubUsage(page, usage(measured([{ pod, cpu: 42, memory: 120 * MiB }])))
  await page.reload()
  await expect(page.getByRole("region", { name: "CPU" })).toContainText("0.04 cores")
  await expect(page.getByRole("region", { name: "Memory" })).toContainText("120 MiB")
})

test("without metrics-server, the reserved amounts stay and Install is offered", async ({
  page,
}) => {
  await stubUsage(page, usage({ error: missing }))
  await stubHistory(page, history({ error: missing }))
  await page.goto(page_)
  const panel = page.getByRole("region", { name: "Current usage" })
  await expect(panel).toContainText("Live usage needs metrics-server.")
  await panel.getByRole("button", { name: "Install" }).click()
  await expect(page.getByRole("dialog", { name: /Metrics Server/ })).toBeVisible()
  await page.keyboard.press("Escape")
  await expect(panel).toContainText(/Each replica \(×\d+\)/)
  await page.goto(`/projects/${encodeURIComponent(namespace)}?view=list`)
  const table = page.getByRole("table", { name: /Services/ })
  await expect(table).toBeVisible()
  await expect(table.getByRole("columnheader", { name: "Memory" })).toHaveCount(0)
})

test("a refused read of live usage is a quiet line with the missing right", async ({ page }) => {
  await stubUsage(page, usage({ error: forbidden("pods", "metrics.k8s.io") }))
  await stubHistory(page, history({ error: missing }))
  await page.goto(page_)
  const panel = page.getByRole("region", { name: "Current usage" })
  await expect(panel).toContainText("Seeing live usage")
  await panel.getByRole("button", { name: "Details" }).click()
  await expect(panel).toContainText("list pods.metrics.k8s.io")
})

test("the services table shows each service's live CPU and memory", async ({ page }) => {
  await stubUsage(page, usage(measured([{ pod, cpu: 1234, memory: 3 * 2 ** 30 }])))
  await page.goto(`/projects/${encodeURIComponent(namespace)}?view=list`)
  const row = page
    .getByRole("table", { name: /Services/ })
    .getByRole("row")
    .filter({ hasText: service })
    .first()
  await expect(row).toContainText("1.23 cores")
  await expect(row).toContainText("3 GiB")
})

test("history in each state: no store, not allowed, not answering, no samples", async ({
  page,
}) => {
  await stubUsage(page, usage({ error: missing }))
  const panel = page.getByRole("region", { name: "History" })

  await stubHistory(page, history({ error: missing }))
  await page.goto(page_)
  await expect(panel).toContainText("History needs a metrics store.")
  await expect(panel.getByRole("link", { name: "Choose another store" })).toHaveAttribute(
    "href",
    "/cluster/settings#settings-metrics-store",
  )

  await stubHistory(
    page,
    history({
      error: forbidden("services/proxy", "", "vmsingle-vm-victoria-metrics-k8s-stack"),
    }),
  )
  await page.reload()
  await expect(panel).toContainText("Seeing usage history")
  await panel.getByRole("button", { name: "Details" }).click()
  await expect(panel).toContainText("get services/proxy")

  await stubHistory(
    page,
    history({ error: { ...missing, code: 503, message: "no endpoints available" } }),
  )
  await page.reload()
  await expect(panel).toContainText("The metrics store did not respond.")

  await stubHistory(page, history({ items: [] }))
  await page.reload()
  await expect(panel).toContainText(`No samples for ${service} in the last hour.`)
})

test("history draws a line per replica or the total, and keeps the choice in the URL", async ({
  page,
}) => {
  await stubUsage(page, usage({ error: missing }))
  await stubHistory(
    page,
    history(
      // With the replica it replaced, there is more than one line to add up.
      { items: [...samples(40, 100 * MiB), ...samples(30, 80 * MiB, `${service}-old-x1y2z`)] },
      { restarts: [{ pod, at: END - 1_800, oomKilled: true }] },
    ),
  )
  await page.goto(page_)
  const main = page.getByRole("main")
  const memory = page.getByRole("region", { name: "Memory" })
  await expect(main.getByLabel("CPU, last hour")).toBeVisible()
  await expect(main.getByLabel("Memory, last hour")).toBeVisible()
  await expect(memory.getByText(short, { exact: true })).toBeVisible()
  await expect(main).toContainText(`History is from ${STORE}`)
  await expect(memory).toContainText("Out of memory")
  await main.getByRole("button", { name: "Total" }).click()
  await expect(page).toHaveURL(/split=total/)
  await expect(memory.getByText("Total", { exact: true })).toBeVisible()
  await main.getByRole("button", { name: "24h" }).click()
  await expect(page).toHaveURL(/range=24h/)
})

test("the metrics store setting says where it is kept, who may change it, and saves", async ({
  page,
}) => {
  const setting: MetricsStoreSetting = {
    id: "settings/metrics-store",
    service: STORE,
    default: STORE,
    source: "default",
    storedIn: { apiVersion: "v1", kind: "ConfigMap", namespace: "zeabur", name: "zeabur-settings" },
    canChange: { allowed: true },
    error: missing,
    errors: [],
  }
  let saved: unknown
  await answer(page, "getMetricsStore", [], setting)
  await answerWith(page, "setMetricsStore", [{ service: "" }], (request): MetricsStoreSetting => {
    saved = request.postDataJSON()
    return {
      ...setting,
      service: "monitoring/prometheus-operated:9090",
      source: "setting",
      error: undefined,
    }
  })
  await page.goto("/cluster/settings")
  const panel = page.getByRole("region", { name: "Usage history" })
  await expect(panel).toContainText("Not found")
  await expect(panel).toContainText("Usually only cluster administrators can change this.")
  await panel.getByRole("button", { name: "Where this is kept" }).hover()
  // Base UI's tooltip popup carries no tooltip role.
  await expect(page.getByText("config file zeabur-settings in the namespace zeabur")).toBeVisible()
  const input = panel.getByRole("textbox", { name: "History source" })
  await input.fill("monitoring/prometheus-operated:9090")
  await panel.getByRole("button", { name: "Save" }).click()
  await expect(panel).toContainText("Responding")
  expect(saved).toEqual({ service: "monitoring/prometheus-operated:9090" })
  await expect(panel.getByRole("button", { name: "Use the default" })).toBeVisible()
})
