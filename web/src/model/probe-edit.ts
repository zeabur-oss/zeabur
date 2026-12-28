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

export function readinessOf(after: Schemas.KubeObject | null | undefined) {
  const spec = after?.spec
  if (!spec || typeof spec !== "object" || !("template" in spec)) return undefined
  const parsed = template.safeParse(spec.template)
  if (!parsed.success || !parsed.data.spec.containers.length) return undefined
  return parsed.data.spec.containers.some((c) => !!c.readinessProbe)
}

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

const changed = (before: ProbeValues, after: ProbeValues, key: keyof ProbeValues) =>
  after[key].trim() !== before[key].trim()

/** What the edit says of how the check is made: all of it for a new handler. */
function handlerEdit(
  before: ProbeValues,
  after: ProbeValues,
  handler: Schemas.ProbeHandler,
): Schemas.ProbeRequest {
  const other = handler !== before.handler
  const edited = (key: keyof ProbeValues) => other || changed(before, after, key)
  const set: Schemas.ProbeRequest = other ? { handler } : {}
  if (handler === "Exec") {
    if (edited("command")) set.command = splitWords(after.command)
    return set
  }
  if (edited("port")) set.port = Number(after.port)
  if (handler === "HTTPGet" && edited("path")) set.path = after.path.trim() || "/"
  return set
}

/** The timings that changed; a cleared one goes back to its default. */
function timingEdit(before: ProbeValues, after: ProbeValues): Schemas.ProbeRequest {
  const set: Schemas.ProbeRequest = {}
  for (const key of ["periodSeconds", "failureThreshold"] as const)
    if (changed(before, after, key)) set[key] = Number(after[key].trim() || probeDefaults[key])
  return set
}

/** The edit from `before` to `after`, with only the fields that changed: `set` is `null` for a
 * check that is turned off. `undefined` when nothing changed. */
export function probeEdit(
  before: ProbeValues,
  after: ProbeValues,
): { set: Schemas.ProbeRequest | null } | undefined {
  const { handler } = after
  if (handler === "none") return before.handler === "none" ? undefined : { set: null }
  const set = {
    ...handlerEdit(before, after, handler),
    ...timingEdit(before, after),
  }
  return Object.keys(set).length > 0 ? { set } : undefined
}
