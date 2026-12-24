// A health check as typed, read from the running release or the project document.
import * as z from "zod/mini"

import type { Schemas } from "@/api/client"

export const probeKinds = ["readiness", "liveness", "startup"] as const
export type ProbeKind = (typeof probeKinds)[number]

export interface ProbeValues {
  handler: Schemas.ProbeHandler | "none"
  path: string
  port: string
  command: string
  periodSeconds: string
  failureThreshold: string
}

const port = z.optional(z.union([z.string(), z.number()]))
const probe = z.object({
  httpGet: z.optional(z.object({ path: z.optional(z.string()), port })),
  tcpSocket: z.optional(z.object({ port })),
  exec: z.optional(z.object({ command: z.optional(z.array(z.string())) })),
  grpc: z.optional(z.object({ port })),
  periodSeconds: z.optional(z.number()),
  failureThreshold: z.optional(z.number()),
})
const template = z.object({
  spec: z.object({
    containers: z.array(
      z.object({
        name: z.string(),
        readinessProbe: z.optional(probe),
        livenessProbe: z.optional(probe),
        startupProbe: z.optional(probe),
      }),
    ),
  }),
})

const none: ProbeValues = {
  handler: "none",
  path: "",
  port: "",
  command: "",
  periodSeconds: "",
  failureThreshold: "",
}

const text = (value: string | number | undefined) => (value === undefined ? "" : String(value))

/** The check of `container` in a release's pod template; `undefined` when it cannot be read. */
export function templateProbe(
  release: unknown,
  container: string,
  kind: ProbeKind,
): ProbeValues | undefined {
  const parsed = template.safeParse(release)
  if (!parsed.success) return undefined
  const found = parsed.data.spec.containers.find((c) => c.name === container)?.[`${kind}Probe`]
  if (!found) return none
  const { httpGet, tcpSocket, exec, grpc } = found
  return {
    handler: httpGet ? "HTTPGet" : tcpSocket ? "TCPSocket" : exec ? "Exec" : grpc ? "GRPC" : "none",
    path: httpGet?.path ?? "",
    port: text((httpGet ?? tcpSocket ?? grpc)?.port),
    command: exec?.command?.join(" ") ?? "",
    periodSeconds: text(found.periodSeconds),
    failureThreshold: text(found.failureThreshold),
  }
}

const summaryHandler = {
  HTTP: "HTTPGet",
  TCP: "TCPSocket",
  gRPC: "GRPC",
  exec: "Exec",
} as const

/** The check as the project document sums it up, for a workload with no release to read. */
export const summaryProbe = (summary: Schemas.ProbeSummary | null | undefined): ProbeValues =>
  summary
    ? {
        ...none,
        handler: summaryHandler[summary.handler],
        path: summary.path ?? "",
        port: summary.port ?? "",
      }
    : none

/** With the number of a port that the check names: an edit takes a number only. */
export const numbered = (
  values: ProbeValues,
  ports: readonly Schemas.ContainerPort[],
): ProbeValues => ({
  ...values,
  port: text(ports.find((p) => p.name === values.port)?.port ?? values.port),
})

const whole = (value: string) => /^[1-9]\d*$/.test(value.trim())
const optional = (value: string) => value.trim() === "" || whole(value)

export function probeProblems(values: ProbeValues) {
  const { handler, port, command, periodSeconds, failureThreshold } = values
  return {
    port: handler !== "none" && handler !== "Exec" && !whole(port),
    command: handler === "Exec" && command.trim() === "",
    periodSeconds: handler !== "none" && !optional(periodSeconds),
    failureThreshold: handler !== "none" && !optional(failureThreshold),
  }
}

export function probeRequest(value: ProbeValues): Schemas.ProbeRequest | null {
  if (value.handler === "none") return null
  const number = (typed: string) => (typed.trim() === "" ? undefined : Number(typed))
  return {
    handler: value.handler,
    path: value.handler === "HTTPGet" ? value.path || "/" : undefined,
    port: value.handler === "Exec" ? undefined : number(value.port),
    command: value.handler === "Exec" ? value.command.trim().split(/\s+/) : undefined,
    periodSeconds: number(value.periodSeconds),
    failureThreshold: number(value.failureThreshold),
  }
}
