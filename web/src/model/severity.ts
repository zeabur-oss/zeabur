// How loud each state is, by one rule (zeabur-notes, "Severity colours"): red when it is not
// doing its job and will not recover without someone acting, amber when it still serves but needs
// attention, progress while it is on its way. A service's own health comes from the server
// (`crates/zeabur-graph/src/health.rs`) by the same rule. A row has one mark: pill and dot share
// the tone.
import type { Schemas } from "@/api/client"
import { healthRank, type Health } from "@/model/service"

export const severity = {
  runFailed: "fail",
  crashing: "fail",
  imagePull: "fail",
  unschedulable: "fail",
  noneReady: "fail",
  unreachable: "fail",
  certificateFailed: "fail",
  errorLine: "fail",

  warningEvent: "warn",
  restarted: "warn",
  fewerReady: "warn",
  dnsElsewhere: "warn",
  dnsMissing: "warn",
  warningLine: "warn",

  deploying: "progress",
  issuingCertificate: "progress",
  scheduling: "progress",
} as const satisfies Record<string, Health>

/** The worst of several; `ok` for none. */
export function worstOf(healths: Iterable<Health>): Health {
  let worst: Health = "ok"
  for (const health of healths) if (healthRank[health] < healthRank[worst]) worst = health
  return worst
}

/** Whether people reach a domain, as Overview and Networking say it. */
export const reachHealth = {
  reachable: "ok",
  unreachable: severity.unreachable,
  unknown: "idle",
  invalid: severity.unreachable,
  elsewhere: severity.dnsElsewhere,
  issuing: severity.issuingCertificate,
} as const satisfies Record<string, Health>

/** An activity entry: a release, a write, a Kubernetes Warning event, or a container that ended
 * and was started again. What the service is now is said by its status, not its history. */
export const entryTone = {
  release: "brand",
  write: "idle",
  warning: severity.warningEvent,
  termination: severity.restarted,
} as const

/**
 * A Warning event is amber unless it says the service cannot work until someone acts: it keeps
 * crashing, cannot pull its image, or cannot be scheduled past the allowance. The service's
 * current `health` says whether the allowance has passed. The server says the same of the entries
 * of a timeline; an event list is read without the services.
 */
export function warningTone(variant: string | null | undefined, health?: Health): "fail" | "warn" {
  // Trouble of a service that works again is past.
  if (health === "ok") return severity.warningEvent
  if (variant === "crashLoop") return severity.crashing
  if (variant === "imagePull") return severity.imagePull
  if (variant?.startsWith("unschedulable") && health === "fail") return severity.unschedulable
  return severity.warningEvent
}

/** An activity entry's tone: how bad the server says it is for its service now, else its kind. */
export const activityTone = ({
  kind,
  severity: said,
}: Pick<Schemas.TimelineEntry, "kind" | "severity">): "fail" | "warn" | "brand" | "idle" =>
  said ?? entryTone[kind]

/** A log line by the level it names. */
export const logTone = {
  error: severity.errorLine,
  warn: severity.warningLine,
  info: undefined,
  debug: undefined,
} as const
