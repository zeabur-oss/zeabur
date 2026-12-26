// What was found wrong with a service, in its images and in what it does, and which comes first.
import type { Schemas } from "@/api/client"
import { alertHealth, type Alert } from "@/model/alerts"
import type { Health } from "@/model/service"
import { countsOf, severityHealth, totalOf, worstOf } from "@/model/vulnerabilities"

/** The counts of one service's findings, as the cluster's list has them. */
export type Findings = Pick<Schemas.ServiceFindings, "alerts" | "vulnerabilities" | "secrets">

/** From the most serious one. */
const severities: Schemas.FalcoSeverity[] = ["critical", "high", "medium", "low", "info"]

export function findingsOf(
  alerts: Alert[],
  found: Pick<Schemas.ServiceVulnerabilities, "vulnerabilities" | "secrets"> | undefined,
): Findings {
  const recent = alerts.some((alert) => alert.recent)
  const severity = severities.find((s) =>
    alerts.some((alert) => alert.severity === s && alert.recent === recent),
  )
  return {
    ...(severity && { alerts: { count: alerts.length, recent, severity } }),
    vulnerabilities: countsOf(found?.vulnerabilities ?? []),
    secrets: countsOf(found?.secrets ?? []),
  }
}

/** The most serious of `alerts`, and the newest of those. */
export const worstAlert = (alerts: Alert[]): Alert | undefined =>
  alerts.toSorted(
    (a, b) =>
      severities.indexOf(a.severity) - severities.indexOf(b.severity) ||
      (b.happenedAt ?? "").localeCompare(a.happenedAt ?? ""),
  )[0]

/** Something it did is at least a warning, whatever Falco's severity: it happened. */
export const behaviorHealth = (severity: Schemas.FalcoSeverity): Health =>
  alertHealth[severity] === "fail" ? "fail" : "warn"

/** How serious the worst of them is; undefined when nothing was found. What it did more than 7 days
 * ago is only worth a mention: nobody can mark it as seen. */
export function healthOf({ alerts, vulnerabilities, secrets }: Findings): Health | undefined {
  const worst = worstOf(vulnerabilities, secrets)
  const healths = [
    alerts ? (alerts.recent ? behaviorHealth(alerts.severity) : "idle") : undefined,
    worst ? severityHealth[worst] : undefined,
  ]
  return (["fail", "warn", "idle"] as const).find((health) => healths.includes(health))
}

/** What to do something about first. `fixable`: how many vulnerabilities a newer version fixes. */
export function firstOf({ alerts, vulnerabilities, secrets }: Findings, fixable: number) {
  if (alerts?.recent) return "behavior"
  if (totalOf(secrets) > 0) return "secrets"
  if (fixable > 0) return "fix"
  if (totalOf(vulnerabilities) > 0) return "noFix"
  return alerts ? "behavior" : undefined
}

/** Why a source has no answer about a service, or that it has one. `failed`: the request did. */
export function sourceState(
  data: { error?: Schemas.Status | null; errors: Schemas.Status[] } | undefined,
  failed = false,
): "loading" | "read" | "partial" | "absent" | "unread" {
  if (!data) return failed ? "unread" : "loading"
  if (data.error) return data.error.code === 404 ? "absent" : "unread"
  return data.errors.length > 0 ? "partial" : "read"
}
