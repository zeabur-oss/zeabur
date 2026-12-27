// What Trivy Operator found in a service's images, counted by severity.
import type { Schemas } from "@/api/client"
import type { Health } from "@/model/service"

export type Counts = Schemas.TrivyCounts
export type Severity = keyof Counts

const severities = ["critical", "high", "medium", "low", "unknown"] as const

const severityOf = {
  CRITICAL: "critical",
  HIGH: "high",
  MEDIUM: "medium",
  LOW: "low",
  UNKNOWN: "unknown",
} as const satisfies Record<Schemas.TrivySeverity, Severity>

export const severityHealth: Record<Severity, Health> = {
  critical: "fail",
  high: "warn",
  medium: "idle",
  low: "idle",
  unknown: "idle",
}

export const severityIn = (finding: { severity: Schemas.TrivySeverity }) =>
  severityOf[finding.severity]

export function countsOf(findings: { severity: Schemas.TrivySeverity }[]): Counts {
  const counts = { critical: 0, high: 0, medium: 0, low: 0, unknown: 0 }
  for (const finding of findings) counts[severityIn(finding)] += 1
  return counts
}

/** The severities that occur, the most serious first. */
export const occurring = (counts: Counts) => severities.filter((severity) => counts[severity] > 0)

/** What an answer without a finding does not cover; undefined when all of it was checked. */
export function missedIn(found: Schemas.ServiceVulnerabilities) {
  if (found.complete) return undefined
  if (found.error) return "unread"
  if (found.errors.length > 0) return "partly"
  return found.scannedAt ? "unscanned" : "notScanned"
}

export const totalOf = (counts: Counts) =>
  severities.reduce((sum, severity) => sum + counts[severity], 0)

/** The most serious severity that any of them has. */
export const worstOf = (...counts: Counts[]) =>
  severities.find((severity) => counts.some((c) => c[severity] > 0))
