import type { Page } from "@playwright/test"

import type { LogHistory, Status } from "../../src/api/zeabur.ts"
import { answer, refuse } from "../api.ts"
import { comeBack, expect, test } from "../fixtures.ts"

// /logs/history is stubbed for each state.
const namespace = "lab"
const service = "talker"
const pod = "talker-7d9c6b5f4-k8m2p"
const logsPage = `/projects/${encodeURIComponent(namespace)}/services/Deployment/${service}?tab=logs`
function logHistory(lines: LogHistory["lines"], extra: Partial<LogHistory> = {}): LogHistory {
  return {
    id: `projects/${namespace}/services/deployment/${service}/logs/history`,
    source: { service: "observability/vlsingle-victoria-logs:9428", via: "project-member" },
    range: "1h",
    lines,
    limit: 1000,
    truncated: false,
    ...extra,
  }
}

async function stub(page: Page, body: LogHistory) {
  await answer(page, "getServiceLogHistory", [namespace, "deployment", service], body)
}

async function chooseRun(page: Page, name: string) {
  const run = page.getByRole("combobox", { name: "Run" })
  await run.click()
  await page.getByRole("option", { name }).click()
  await expect(run).toHaveText(name)
}

async function openHistory(page: Page) {
  await page.goto(logsPage)
  await chooseRun(page, "Last hour")
  return page.getByRole("tabpanel", { name: "Logs" })
}

test("when history is off, the replica log stays available", async ({ page }) => {
  await answer(page, "getPodLogs", [namespace, pod], {
    origin: { kind: "Pod", name: pod, namespace },
    lines: ["2026-10-22T09:00:00Z still in Kubernetes"],
  })
  await stub(page, logHistory({ items: [] }, { historyUnavailable: "disabled-by-admin" }))
  await page.goto(logsPage)
  const run = page.getByRole("combobox", { name: "Run" })
  await run.click()
  await page.getByRole("option", { name: "Last hour" }).click()
  const logs = page.getByRole("tabpanel", { name: "Logs" })
  await expect(logs.getByText("An administrator turned off project history.")).toHaveCount(1)
  // The picker names the log that shows.
  await expect(run).toHaveText("Current run")
  await expect(logs.getByRole("log")).toContainText("still in Kubernetes")
  await expect(logs.getByRole("alert")).toHaveCount(0)
})

test("without a log store, history says how it is turned on", async ({ page }) => {
  const missing: Status = {
    code: 404,
    reason: "NotFound",
    message: "VictoriaLogs is not installed",
  }
  await stub(page, logHistory({ error: missing }))
  const logs = await openHistory(page)
  await expect(logs).toContainText("Log history isn't turned on")
  await expect(logs).toContainText("Install VictoriaLogs to keep new logs")
  // History is every replica's: no replica to pick, nothing to follow.
  await expect(logs.getByRole("button", { name: /^Replica / })).toHaveCount(0)
  await expect(logs.getByRole("button", { name: "Live updates" })).toHaveCount(0)
})

test("history shows replaced replicas' lines, oldest first, and keeps the range", async ({
  page,
}) => {
  const gone = `${service}-5d8f7c9b4-gone1`
  await stub(
    page,
    logHistory({
      items: [
        {
          writtenAt: "2026-10-22T09:00:00Z",
          pod: gone,
          container: "talker",
          message: "from before",
        },
        { writtenAt: "2026-10-22T09:00:01.5Z", pod, container: "talker", message: "error: now" },
      ],
    }),
  )
  const logs = await openHistory(page)
  const lines = logs.getByRole("log", { name: "Log lines" })
  await expect(lines).toContainText("5d8f7c9b4-gone1")
  await expect(lines.getByText("from before")).toBeVisible()
  await expect(logs.getByRole("button", { name: /^Error/ })).toContainText("1")

  const asked = page.waitForRequest((request) => request.url().includes("range=7d"))
  await chooseRun(page, "Last 7 days")
  await asked
})

test("history in each state: not allowed, not answering, cut at the limit", async ({ page }) => {
  const forbidden: Status = {
    code: 403,
    reason: "Forbidden",
    message: "logs.proxy.zeabur.com is forbidden",
    details: { kind: "logs", group: "proxy.zeabur.com" },
  }
  await stub(page, logHistory({ error: forbidden }))
  const logs = await openHistory(page)
  await expect(logs).toContainText(/Reading this project's log history needs /)
  await logs.getByRole("button", { name: "Details" }).click()
  await expect(logs).toContainText("get logs.proxy.zeabur.com")

  const down: Status = {
    code: 503,
    reason: "ServiceUnavailable",
    message: "VictoriaLogs did not answer in 30 s",
  }
  await stub(page, logHistory({ error: down }))
  await page.reload()
  await chooseRun(page, "Last hour")
  await expect(logs).toContainText("The log store didn't respond")
  await expect(logs).toContainText("VictoriaLogs did not answer in 30 s")

  await stub(
    page,
    logHistory(
      {
        items: [
          { writtenAt: "2026-10-22T09:00:00Z", pod, container: "talker", message: "one" },
          { writtenAt: "2026-10-22T09:00:01Z", pod, container: "talker", message: "two" },
        ],
      },
      { limit: 2, truncated: true },
    ),
  )
  await page.reload()
  await chooseRun(page, "Last hour")
  await expect(logs).toContainText("Latest 2 lines")
})

test("a container that has not started says so and stays, instead of reloading", async ({
  page,
}) => {
  // The kubelet's refusal for a container still pulling its image, as Zeabur answers it.
  const reads = await refuse(page, "getPodLogs", [namespace, pod], {
    type: "/problems/log-unavailable",
    title: "The log is not available",
    status: 404,
    detail: `There is no log of pod ${pod} yet: the container has not started.`,
    fix: "Wait for the container to start; the replica's events say what it is waiting for.",
    fixKey: { key: "problem.logUnavailable.fix.notStarted" },
    kind: "log-unavailable",
    summary: { key: "problem.summary.log-unavailable" },
    unavailableLog: "not-started",
  })
  await page.goto(logsPage)
  const logs = page.getByRole("tabpanel", { name: "Logs" })
  await expect(logs).toContainText("No log yet: the container hasn't started.")
  // The project is read again; the log is not read again with it.
  const projectPath = `/api/v1/projects/${encodeURIComponent(namespace)}`
  const again = page.waitForResponse((r) => new URL(r.url()).pathname === projectPath)
  await comeBack(page)
  await again
  await expect(logs).toContainText("No log yet: the container hasn't started.")
  expect(reads()).toBe(1)
})
