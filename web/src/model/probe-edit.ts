// A health check as typed, read from the running release or the project document.
import * as z from "zod/mini"

import type { Schemas } from "@/api/client"
import { joinWords, splitWords } from "@/lib/shell-words"

export const probeKinds = ["readiness", "liveness", "startup"] as const
export type ProbeKind = (typeof probeKinds)[number]

export interface ProbeValues {
  handler: Schemas.ProbeHandler | "none"
  path: string
  port: string
  /** One line, with shell quotes around an argument that has spaces. */
  command: string
  periodSeconds: string
  failureThreshold: string
}

/** What Kubernetes takes for an unset timing
 * (https://kubernetes.io/docs/tasks/configure-pod-container/configure-liveness-readiness-startup-probes/#configure-probes). */
export const probeDefaults = { periodSeconds: "10", failureThreshold: "3" }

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

/** The check of `container` in a pod template, of its only one when left out; `undefined` when it
 * cannot be read. */
export function templateProbe(
  release: unknown,
  container: string | undefined,
  kind: ProbeKind,
): ProbeValues | undefined {
  const parsed = template.safeParse(release)
  if (!parsed.success) return undefined
  const found = parsed.data.spec.containers.find(
    (c) => container === undefined || c.name === container,
  )?.[`${kind}Probe`]
  if (!found) return none
  const { httpGet, tcpSocket, exec, grpc } = found
  return {
    handler: httpGet ? "HTTPGet" : tcpSocket ? "TCPSocket" : exec ? "Exec" : grpc ? "GRPC" : "none",
    path: httpGet?.path ?? "",
    port: text((httpGet ?? tcpSocket ?? grpc)?.port),
    command: joinWords(exec?.command ?? []),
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
  const words = splitWords(command)
  return {
    port: handler !== "none" && handler !== "Exec" && !whole(port),
    command:
      handler === "Exec" && (words ? !words[0] && ("missing" as const) : ("unclosed" as const)),
    periodSeconds: handler !== "none" && !optional(periodSeconds),
    failureThreshold: handler !== "none" && !optional(failureThreshold),
  }
}

/** The edit from `before` to `after`, with only the fields that changed: `set` is `null` for a
 * check that is turned off. `undefined` when nothing changed. */
export function probeEdit(
  before: ProbeValues,
  after: ProbeValues,
): { set: Schemas.ProbeRequest | null } | undefined {
  const { handler } = after
  const other = handler !== before.handler
  if (handler === "none") return other ? { set: null } : undefined
  const changed = (key: keyof ProbeValues) => after[key].trim() !== before[key].trim()
  const set: Schemas.ProbeRequest = {}
  if (other) set.handler = handler
  if (handler === "Exec") {
    if (other || changed("command")) set.command = splitWords(after.command)
  } else {
    if (other || changed("port")) set.port = Number(after.port)
    if (handler === "HTTPGet" && (other || changed("path"))) set.path = after.path.trim() || "/"
  }
  for (const key of ["periodSeconds", "failureThreshold"] as const)
    if (changed(key)) set[key] = Number(after[key].trim() || probeDefaults[key])
  return Object.keys(set).length > 0 ? { set } : undefined
}
