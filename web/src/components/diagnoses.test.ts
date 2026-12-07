import { describe, test, expect } from "bun:test"

import type { Schemas } from "@/api/client"
import { logsReadable } from "@/api/logs-access"
import { PodCause } from "@/api/zeabur"
import { diagnosisAction, type Diagnosis } from "@/components/diagnoses"
import { en } from "@/i18n/en"
import { statusOf } from "@/model/service"
import { service as serviceOf } from "@/test/fixtures"

const withLogs = (canReadLogs: Schemas.AccessReview) => ({ canReadLogs })

const diagnosis = (kind: Diagnosis["kind"], cause: string): Diagnosis => ({
  kind,
  group: { key: kind },
  cause: { key: cause },
  why: { key: `${cause}.why` },
  fix: { key: `${cause}.fix` },
  evidence: [],
  pods: ["web-1"],
})

describe("a diagnosis's action", () => {
  test("follows a concrete fix to where it is done", () => {
    const held = {
      ...diagnosis("unexplained", "x"),
      fix: { key: "diagnosis.unexplained.fix.multiAttach" },
    }
    expect(diagnosisAction(held).tab).toBe("yaml")
    const oom = {
      ...diagnosis("unexplained", "x"),
      fix: { key: "diagnosis.unexplained.fix.outOfMemory" },
    }
    expect(diagnosisAction(oom).label).toBe("diagnosis.action.memory")
  })

  test("opens the events instead of logs for someone who may not read logs", () => {
    const crash = diagnosis("crashLoop", "diagnosis.crashLoop.cause.exitCode")
    expect(diagnosisAction(crash, false)).toStrictEqual({
      tab: "events",
      label: "diagnosis.action.events",
      pod: "web-1",
    })
    expect(diagnosisAction(diagnosis("outOfMemory", "x"), false).tab).toBe("compute")
    expect(logsReadable(withLogs({ allowed: false, denied: true }))).toBe(false)
    expect(logsReadable(withLogs({ allowed: false }))).toBe(true)
    expect(logsReadable(undefined)).toBe(true)
  })

  test("opens the tab its fix is done in", () => {
    expect(
      diagnosisAction(diagnosis("crashLoop", "diagnosis.crashLoop.cause.exitCode")),
    ).toStrictEqual({
      tab: "logs",
      label: "diagnosis.action.logs",
      pod: "web-1",
    })
    expect(diagnosisAction(diagnosis("outOfMemory", "x")).tab).toBe("compute")
    expect(diagnosisAction(diagnosis("probeFailure", "x"))).toStrictEqual({
      tab: "health-checks",
      label: "diagnosis.action.healthChecks",
    })
    expect(diagnosisAction(diagnosis("configMissing", "x")).tab).toBe("variables")
    expect(diagnosisAction(diagnosis("quotaBlocked", "x")).label).toBe("diagnosis.action.replicas")
    expect(diagnosisAction(diagnosis("podSecurity", "x")).tab).toBe("security")
  })

  test("follows the cause where one kind has several", () => {
    const unreachable = (cause: string) =>
      diagnosisAction(diagnosis("unreachable", `diagnosis.unreachable.cause.${cause}`)).tab
    expect(unreachable("noService")).toBe("networking")
    expect(unreachable("targetPort")).toBe("networking")
    expect(unreachable("noReadyEndpoints")).toBe("events")
    const unschedulable = (cause: string) =>
      diagnosisAction(diagnosis("unschedulable", `diagnosis.unschedulable.cause.${cause}`)).label
    expect(unschedulable("cpu")).toBe("diagnosis.action.reservation")
    expect(unschedulable("placement")).toBe("diagnosis.action.events")
    const configMissing = (cause: string) =>
      diagnosisAction(diagnosis("configMissing", `diagnosis.configMissing.cause.${cause}`)).tab
    expect(configMissing("object")).toBe("variables")
    expect(configMissing("volume")).toBe("storage")
    const unexplained = (cause: string) =>
      diagnosisAction(diagnosis("unexplained", `diagnosis.unexplained.cause.${cause}`)).tab
    expect(unexplained("notReady")).toBe("logs")
    expect(unexplained("waiting")).toBe("events")
  })

  test("has words in the catalogue for every action", () => {
    const kinds: Diagnosis["kind"][] = [
      "crashLoop",
      "runFailed",
      "outOfMemory",
      "imagePull",
      "probeFailure",
      "unreachable",
      "quotaBlocked",
      "unschedulable",
      "configMissing",
      "podSecurity",
      "unexplained",
    ]
    for (const kind of kinds)
      expect(en[diagnosisAction(diagnosis(kind, "x")).label], kind).toBeTruthy()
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
