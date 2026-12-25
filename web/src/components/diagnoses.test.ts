import { describe, test, expect } from "bun:test"
import { readFileSync } from "node:fs"
import { resolve } from "node:path"

import type { Schemas } from "@/api/client"
import { logsReadable } from "@/api/logs-access"
import { PodCause, Remedy } from "@/api/zeabur"
import { actionLink, diagnosisAction, type Diagnosis } from "@/components/diagnoses"
import { en } from "@/i18n/en"
import { statusOf } from "@/model/service"
import { diagnosis as diagnosisOf, service as serviceOf } from "@/test/fixtures"

const withLogs = (canReadLogs: Schemas.AccessReview) => ({ canReadLogs })

const diagnosis = (remedy: Schemas.Remedy): Diagnosis =>
  diagnosisOf({ kind: "crashLoop", remedy, pods: ["web-1"] })

/** What `zeabur-gaps` says of the workload in its fixture `name`. */
const diagnosed = (name: string): Diagnosis[] =>
  JSON.parse(
    readFileSync(
      resolve(
        import.meta.dir,
        `../../../crates/zeabur-gaps/fixtures/gaps/diagnose-${name}/expected.json`,
      ),
      "utf8",
    ),
  )

describe("a diagnosis's action", () => {
  test("opens the tab the server's remedy is done in", () => {
    expect(diagnosisAction(diagnosis("readLogs"))).toStrictEqual({
      tab: "logs",
      label: "diagnosis.action.logs",
      pod: "web-1",
    })
    expect(diagnosisAction(diagnosis("setHealthChecks"))).toStrictEqual({
      tab: "health-checks",
      label: "diagnosis.action.healthChecks",
    })
    expect(diagnosisAction(diagnosis("setRequests")).label).toBe("diagnosis.action.reservation")
    expect(diagnosisAction(diagnosis("editObject")).tab).toBe("yaml")
  })

  test("opens the events instead of logs for someone who may not read logs", () => {
    expect(diagnosisAction(diagnosis("readLogs"), false)).toStrictEqual({
      tab: "events",
      label: "diagnosis.action.events",
      pod: "web-1",
    })
    expect(diagnosisAction(diagnosis("setMemory"), false).tab).toBe("compute")
    expect(logsReadable(withLogs({ allowed: false, denied: true }))).toBe(false)
    expect(logsReadable(withLogs({ allowed: false }))).toBe(true)
    expect(logsReadable(undefined)).toBe(true)
  })

  test("edits the Kubernetes Service with the wrong selector, not the workload", () => {
    const opened = (fixture: string, service: { kind: string; name: string }) =>
      diagnosed(fixture).map((d) => {
        const action = diagnosisAction(d)
        const { to, search } = actionLink("shop", service, action)
        return { label: action.label, to, search }
      })
    const edits = (service: string) => [
      {
        label: "diagnosis.action.yaml" as const,
        to: "/projects/$project/objects" as const,
        search: { object: `core/v1/services/${service}`, view: "yaml" as const },
      },
    ]
    expect(
      opened("service-with-the-name-of-a-workload-selects-no-pod", {
        kind: "Deployment",
        name: "api",
      }),
    ).toEqual(edits("api"))
    expect(
      opened("replicas-their-governing-service-does-not-select", {
        kind: "StatefulSet",
        name: "queue",
      }),
    ).toEqual(edits("queue-peers"))
  })

  test("opens the networking tab when the Kubernetes Service doesn't exist", () => {
    const [missing] = diagnosed("replicas-without-their-governing-service")
    expect(missing && diagnosisAction(missing)).toEqual({
      tab: "networking",
      label: "diagnosis.action.networkingTab",
    })
  })

  test("has words in the catalogue for every remedy", () => {
    for (const remedy of Object.values(Remedy))
      expect(en[diagnosisAction(diagnosis(remedy)).label], remedy).toBeTruthy()
  })
})

describe("the status's plain word", () => {
  test("has words for every cause the server names", () => {
    for (const word of Object.values(PodCause)) expect(en[`reason.${word}`], word).toBeTruthy()
  })

  test("rests on the failing pod: running again after a recent crash, its restarts and last exit", () => {
    const pod = (extra: Partial<Schemas.PodSummary>): Schemas.PodSummary => ({
      id: "projects/shop/pods/worker-1",
      name: "worker-1",
      containers: ["worker"],
      health: "fail",
      origin: { kind: "Pod", name: "worker-1" },
      phase: "Running",
      ready: true,
      restarts: 5,
      containerStatuses: [
        {
          name: "worker",
          ready: true,
          restarts: 5,
          lastTermination: { exitCode: 1, reason: "Error", finishedAt: "2026-10-17T02:57:13Z" },
        },
      ],
      ...extra,
    })
    const service = (p: Schemas.PodSummary) =>
      serviceOf({
        name: "worker",
        status: { health: "fail", word: "failing", reason: "Error" },
        replicas: { ready: 1, desired: 1 },
        pods: [p],
      })
    const running = statusOf(service(pod({})))
    expect(running.task).toBe(false)
    expect(running.pod).toStrictEqual({
      running: true,
      restarts: 5,
      lastExit: { code: 1, finished: "2026-10-17T02:57:13Z" },
    })
    const waiting = statusOf(service(pod({ ready: false, reason: "CrashLoopBackOff" })))
    expect(waiting.pod?.running).toBe(false)
  })
})
