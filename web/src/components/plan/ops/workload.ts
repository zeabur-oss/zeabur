import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import { fixed, type Change, type OpsOf } from "@/components/plan/ops/op"
import { fieldsOf } from "@/components/plan/ops/objects"
import { plainAmount } from "@/lib/quantity"
import { windowText } from "@/model/image-updates"
import { imageDifference } from "@/model/service"
import type { PodsOf } from "@/model/undo"

type WorkloadRef = Schemas.WorkloadRef

/** How a workload's replicas are replaced. The plan's rollout tells a strategy that does not go one
 * replica at a time. */
export function rolling(
  t: Translate,
  workload: WorkloadRef,
  podsOf: PodsOf,
  restart: boolean,
  plan?: { preview?: Schemas.Preview },
): string {
  const rollout = plan?.preview?.rollouts.find(
    (r) => r.workload.kind === workload.kind && r.workload.name === workload.name,
  )
  if (rollout?.strategy === "OnDelete") return t("preview.roll.onDelete", workload.name)
  if (rollout?.strategy === "Recreate")
    return t("common.sentences", [
      t("preview.roll.recreate", workload.name),
      rollout.downtime ? t("preview.downtime") : undefined,
    ])
  const pods = podsOf(workload)
  const ready = pods?.ready ?? 0
  if (ready >= 2) return t("confirm.rolling", workload.name, ready)
  if (ready === 1 || pods?.desired === 1) {
    const onlyOneReady = (pods?.desired ?? 1) > 1
    return restart
      ? t("confirm.restartSingle", workload.name, onlyOneReady)
      : t("confirm.rollingSingle", workload.name, onlyOneReady)
  }
  return restart ? t("confirm.restartNone", workload.name) : t("confirm.rollingNone", workload.name)
}

/** Unset timings are Kubernetes' defaults
 * (https://kubernetes.io/docs/tasks/configure-pod-container/configure-liveness-readiness-startup-probes/#configure-probes). */
function probeSentence(
  t: Translate,
  service: string,
  probe: Schemas.ProbeKind,
  set: Schemas.ProbeRequest | undefined,
): string {
  if (!set) return t(`confirm.probeRemoved.${probe}`, service)
  const port = String(set.port ?? "")
  const checks: Record<Schemas.ProbeHandler, () => string> = {
    HTTPGet: () => t("confirm.check.http", port, set.path ?? "/"),
    TCPSocket: () => t("confirm.check.tcp", port),
    GRPC: () => t("confirm.check.grpc", port),
    Exec: () => t("confirm.check.exec", (set.command ?? []).join(" ")),
  }
  const check = checks[set.handler]()
  const period = set.periodSeconds ?? 10
  const failures = set.failureThreshold ?? 3
  return t(`confirm.probeSet.${probe}`, service, check, period, failures)
}

const resourceLabels = (t: Translate): Record<string, [string, string]> => ({
  cpu: [t("form.cpuRequest"), t("form.cpuLimit")],
  memory: [t("form.memoryRequest"), t("form.memoryLimit")],
})

type Bound = "requests" | "limits"

/** The pairs of one bound: each value set with what it was, then each one the change drops. */
function boundPairs(
  t: Translate,
  bound: Bound,
  values: Record<string, string>,
  fields: readonly Schemas.FieldChange[],
): [string, string][] {
  const label = (resource: string) =>
    resourceLabels(t)[resource]?.[bound === "requests" ? 0 : 1] ?? resource
  const amount = (resource: string, raw: string) =>
    plainAmount(t, raw, resource === "cpu" ? "cpu" : "bytes")
  const before = (resource: string) =>
    fields.find((f) => f.path.endsWith(`.resources.${bound}.${resource}`))?.before ?? undefined
  const set = Object.entries(values).map(([resource, value]): [string, string] => {
    const was = before(resource)
    return [
      label(resource),
      was && was !== value
        ? `${amount(resource, was)} → ${amount(resource, value)}`
        : amount(resource, value),
    ]
  })
  const dropped = fields.flatMap((field): [string, string][] => {
    const resource = new RegExp(`\\.resources\\.${bound}\\.([^.]+)$`).exec(field.path)?.[1]
    if (!resource || resource in values || typeof field.after === "string") return []
    if (typeof field.before !== "string") return []
    return [[label(resource), `${amount(resource, field.before)} → ${t("form.notSet")}`]]
  })
  return [...set, ...dropped]
}

/** Each value set, with what it was ("0.1 cores → 0.25 cores"); one the change drops, as no longer set. */
function resourcesSentence(
  t: Translate,
  service: string,
  requests: Record<string, string> = {},
  limits: Record<string, string> = {},
  fields: readonly Schemas.FieldChange[] = [],
): string {
  return t("confirm.resources", service, [
    ...boundPairs(t, "requests", requests, fields),
    ...boundPairs(t, "limits", limits, fields),
  ])
}

/** A service's new image, with the one it replaces when the plan knows it. */
function imageSentence(
  t: Translate,
  service: string,
  before: string | null | undefined,
  after: string,
): string {
  const { from, to } = imageDifference(before ?? undefined, after)
  return from ? t("confirm.image", service, from, to) : t("confirm.imageTo", service, to)
}

function autoUpdateSentence(t: Translate, service: string, update: Schemas.Update): string {
  switch (update.type) {
    case "off":
      return t("confirm.autoUpdateOff", service)
    case "newBuilds":
      return t("confirm.autoUpdateOn", service)
    default:
      return t(
        "confirm.imageUpdates",
        service,
        update.policy,
        update.window ? windowText(t, update.window) : undefined,
      )
  }
}

function scaleAction(t: Translate, replicas: number, changes: readonly Change[]): string {
  const count = changes.length
  if (changes.every((c) => c.op === "scale" && c.replicas === 0))
    return count > 1 ? t("action.pauseMany", count) : t("action.pause")
  return count > 1 ? t("action.scaleMany", count) : t("action.scale", replicas)
}

export const workloadOps: OpsOf<
  | "restart"
  | "restartRoot"
  | "rollback"
  | "scale"
  | "image"
  | "autoUpdate"
  | "setServiceDisplayName"
  | "group"
  | "resources"
  | "probe"
  | "port"
  | "configReload"
  | "securityProfile"
  | "debugContainer"
  | "clusterTools"
> = {
  restart: {
    sentence: (t, c, podsOf, plan) => rolling(t, c.workload, podsOf, true, plan),
    action: (t, _, changes) =>
      changes.length > 1 ? t("action.restartMany", changes.length) : t("action.restart"),
  },
  restartRoot: {
    sentence: (t, c) => t("confirm.restartRoot", c.name),
    action: (t) => t("action.restart"),
  },
  rollback: {
    sentence: (t, c) => t("confirm.rollback", c.revision),
    action: (t, c) => t("action.rollback", c.revision),
  },
  scale: {
    sentence: (t, c, podsOf) => {
      if (c.replicas === 0) return t("confirm.scaleZero", c.workload.name)
      const from = podsOf(c.workload)?.desired
      return from === undefined
        ? t("confirm.scaleTo", c.workload.name, c.replicas)
        : t("confirm.scale", c.workload.name, from, c.replicas)
    },
    action: (t, c, changes) => scaleAction(t, c.replicas, changes),
  },
  image: {
    sentence: (t, c, _, plan) =>
      imageSentence(
        t,
        c.workload.name,
        fieldsOf(plan, c.workload.kind, c.workload.name).find(
          (f) =>
            f.path.endsWith(".image") &&
            f.after === c.image &&
            (!c.container || f.path.includes(`[name=${c.container}]`)),
        )?.before,
        c.image,
      ),
    action: (t) => t("action.deploy"),
  },
  autoUpdate: {
    sentence: (t, c) => autoUpdateSentence(t, c.workload.name, c.update),
    action: (t, c) => {
      switch (c.update.type) {
        case "off":
          return t("action.autoUpdateOff")
        case "newBuilds":
          return t("action.autoUpdateOn")
        default:
          return t("action.save")
      }
    },
  },
  setServiceDisplayName: {
    sentence: (t, c) =>
      c.displayName
        ? t("confirm.serviceName", c.workload.name, c.displayName)
        : t("confirm.resetServiceName", c.workload.name),
    action: (t) => t("action.save"),
  },
  group: {
    sentence: (t, c) =>
      c.group
        ? t("confirm.group", c.workload.name, c.group)
        : t("confirm.ungroup", c.workload.name),
    action: (t) => t("action.saveGroup"),
  },
  resources: {
    sentence: (t, c, _, plan) =>
      resourcesSentence(
        t,
        c.workload.name,
        c.requests ?? undefined,
        c.limits ?? undefined,
        fieldsOf(plan, c.workload.kind, c.workload.name),
      ),
    action: (t) => t("action.saveResources"),
  },
  probe: {
    sentence: (t, c) => probeSentence(t, c.workload.name, c.probe, c.set ?? undefined),
    action: (t) => t("action.saveHealthChecks"),
  },
  port: {
    sentence: (t, c) => t("confirm.port", c.workload.name, c.from, c.to),
    action: (t) => t("action.save"),
  },
  configReload: {
    sentence: (t, c) =>
      t(c.enabled ? "confirm.configReloadOn" : "confirm.configReloadOff", c.workload.name),
    action: (t, c) => (c.enabled ? t("action.turnOn") : t("action.turnOff")),
  },
  securityProfile: {
    sentence: (t, c) =>
      t(
        c.profile === "restricted" ? "confirm.securityRestricted" : "confirm.securityBaseline",
        c.workload.name,
      ),
    action: (t, c) =>
      c.profile === "restricted" ? t("action.makeStrict") : t("action.makeCompatible"),
  },
  debugContainer: {
    sentence: (t, c) => t("confirm.debugContainer", c.pod),
    action: (t) => t("action.openDebugTerminal"),
  },
  clusterTools: fixed("confirm.clusterTools", "action.openToolsTerminal"),
}
