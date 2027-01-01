import { afterEach, beforeEach, expect, jest, spyOn, test } from "bun:test"
import { environmentManager, QueryObserver } from "@tanstack/react-query"

import { ApiError, localProblem } from "@/api/client"
import {
  backupProjectsQuery,
  clusterBackupsQuery,
  projectVolumeRestoresQuery,
} from "@/api/queries/backups"
import { buildPhasesQuery, buildsQuery } from "@/api/queries/deployments"
import { deletionFallbackQuery } from "@/api/queries/projects"
import { queryClient, refresh } from "@/api/query-client"
import { serverProblemsQuery } from "@/api/queries/problems"
import { uptimeHistoryQuery, uptimeQuery } from "@/api/queries/networking"
import { build, fetching, projectBuilds } from "@/test/fixtures"

let answer: unknown
const record = () =>
  spyOn(globalThis, "fetch").mockImplementation(fetching(() => Response.json(answer)))
let reads: ReturnType<typeof record>
const leave: (() => void)[] = []
const server = environmentManager.isServer()

beforeEach(() => {
  jest.useFakeTimers()
  environmentManager.setIsServer(() => false)
  answer = { items: [] }
  reads = record()
})

afterEach(() => {
  for (const unsubscribe of leave.splice(0)) unsubscribe()
  queryClient.clear()
  reads.mockRestore()
  environmentManager.setIsServer(() => server)
  jest.useRealTimers()
})

test("deletion follows a lost role but stops at a missing namespace", async () => {
  const failed = (code: number) =>
    deletionFallbackQuery(new ApiError(code, localProblem(code, "gone")))
  const list = new QueryObserver(queryClient, failed(403))
  leave.push(list.subscribe(() => {}))
  await list.refetch()
  expect(reads).toHaveBeenCalled()
  reads.mockClear()
  list.setOptions(failed(404))
  jest.advanceTimersByTime(60_000)
  expect(reads).not.toHaveBeenCalled()
})

test("idle coverage waits for focus or a change", async () => {
  answer = { items: [], running: true }
  const coverage = new QueryObserver(queryClient, backupProjectsQuery)
  leave.push(coverage.subscribe(() => {}))
  await coverage.refetch()
  reads.mockClear()
  answer = { items: [], running: false }
  jest.advanceTimersByTime(60_000)
  expect(reads).toHaveBeenCalledOnce()
  await coverage.refetch({ cancelRefetch: false })
  reads.mockClear()
  jest.advanceTimersByTime(60_000)
  expect(reads).not.toHaveBeenCalled()
  queryClient.getQueryCache().onFocus()
  expect(reads).toHaveBeenCalledOnce()
  await coverage.refetch({ cancelRefetch: false })
  reads.mockClear()
  await refresh(clusterBackupsQuery)
  expect(reads).toHaveBeenCalledOnce()
})

test("cluster history follows a restore until it ends", async () => {
  const result = (outcome: string) => ({
    backups: { items: [] },
    restores: { items: [{ outcome }] },
  })
  answer = result("running")
  const history = new QueryObserver(queryClient, clusterBackupsQuery)
  leave.push(history.subscribe(() => {}))
  await history.refetch()
  reads.mockClear()
  answer = result("succeeded")
  jest.advanceTimersByTime(30_000)
  expect(reads).toHaveBeenCalledOnce()
  await history.refetch({ cancelRefetch: false })
  reads.mockClear()
  jest.advanceTimersByTime(60_000)
  expect(reads).not.toHaveBeenCalled()
})

test("a ready server with no problem skips the project scan", () => {
  const node = (status: string, problem = false) =>
    serverProblemsQuery({ conditions: status ? [{ type: "Ready", status }] : [] }, problem)
  const scan = new QueryObserver(queryClient, node("True"))
  leave.push(scan.subscribe(() => {}))
  queryClient.getQueryCache().onFocus()
  expect(reads).not.toHaveBeenCalled()
  for (const query of [node(""), node("Unknown"), node("False"), node("True", true)]) {
    scan.setOptions(query)
    expect(scan.getCurrentResult().isEnabled).toBe(true)
  }
  expect(reads).toHaveBeenCalledOnce()
})

test("a hidden domain stops reading uptime and history", async () => {
  const url = "https://shop.example.org"
  const live = new QueryObserver(queryClient, uptimeQuery("shop", [url], true))
  const past = new QueryObserver(queryClient, uptimeHistoryQuery("shop", url, "7d", true))
  leave.push(
    live.subscribe(() => {}),
    past.subscribe(() => {}),
  )
  await Promise.all([live.refetch(), past.refetch()])
  reads.mockClear()
  jest.advanceTimersByTime(60_000)
  expect(reads).toHaveBeenCalled()
  await Promise.all([
    live.refetch({ cancelRefetch: false }),
    past.refetch({ cancelRefetch: false }),
  ])
  live.setOptions(uptimeQuery("shop", [url], false))
  past.setOptions(uptimeHistoryQuery("shop", url, "7d", false))
  reads.mockClear()
  jest.advanceTimersByTime(60_000)
  expect(reads).not.toHaveBeenCalled()
})

test("a first build waiting for upload slows down after ten minutes", async () => {
  answer = projectBuilds({
    building: true,
    builds: [build({ awaitingUpload: true })],
    runs: { items: [] },
    error: undefined,
  })
  const builds = new QueryObserver(queryClient, buildsQuery("shop"))
  leave.push(builds.subscribe(() => {}))
  await builds.refetch()
  reads.mockClear()
  jest.advanceTimersByTime(5_000)
  expect(reads).toHaveBeenCalledOnce()
  jest.advanceTimersByTime(600_000)
  await builds.refetch()
  reads.mockClear()
  jest.advanceTimersByTime(29_999)
  expect(reads).not.toHaveBeenCalled()
  jest.advanceTimersByTime(1)
  expect(reads).toHaveBeenCalledOnce()
})

test("an open build slows down and stops when finished", async () => {
  const phases = new QueryObserver(queryClient, buildPhasesQuery("shop", "run", "Building", false))
  leave.push(phases.subscribe(() => {}))
  await phases.refetch()
  reads.mockClear()
  jest.advanceTimersByTime(3_000)
  expect(reads).toHaveBeenCalledOnce()
  jest.advanceTimersByTime(600_000)
  await phases.refetch()
  reads.mockClear()
  jest.advanceTimersByTime(29_999)
  expect(reads).not.toHaveBeenCalled()
  jest.advanceTimersByTime(1)
  expect(reads).toHaveBeenCalledOnce()
  phases.setOptions(buildPhasesQuery("shop", "run", "Succeeded", true))
  await phases.refetch()
  reads.mockClear()
  jest.advanceTimersByTime(60_000)
  expect(reads).not.toHaveBeenCalled()
})

test("the backups page asks once for both disks and skips an empty selection", async () => {
  const disks = new QueryObserver(queryClient, projectVolumeRestoresQuery("shop", []))
  leave.push(disks.subscribe(() => {}))
  expect(reads).not.toHaveBeenCalled()
  disks.setOptions(projectVolumeRestoresQuery("shop", ["one", "two"]))
  await disks.refetch()
  expect(reads).toHaveBeenCalledOnce()
  expect(decodeURIComponent(String(reads.mock.calls[0]?.[0]))).toContain("claims=one,two")
})
