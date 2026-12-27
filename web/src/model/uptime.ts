import type { Schemas } from "@/api/client"

type Uptime = Pick<Schemas.ProjectUptime, "metricsError" | "health" | "historyUnavailable">
type Domain = Pick<Schemas.DomainUptime, "check" | "measured">

export type UptimeState = "off" | "up" | "down" | "waiting" | "unknown"

/** What a domain's check says: no check runs, nothing is known yet, or whether it answered. */
export function uptimeState(uptime: Uptime, { check, measured }: Domain): UptimeState {
  if (measured?.up != null) return measured.up ? "up" : "down"
  if (!check) return "off"
  return (uptime.historyUnavailable && uptime.historyUnavailable !== "empty") ||
    uptime.metricsError ||
    uptime.health === "fail" ||
    measured
    ? "unknown"
    : "waiting"
}

export type UptimeRange = "24h" | "7d"

/** A time the domain was down or not checked. Without a start it began before what is kept, and
 * without an end it lasts. */
export interface CheckEvent {
  kind: "down" | "unchecked"
  start?: string | null
  end?: string | null
  reason?: Schemas.OutageReason | null
}

/** Outages and gaps in the checks as one list, newest first. */
export function checkEvents({
  outages,
  unchecked,
}: Pick<Schemas.UptimeHistory, "outages" | "unchecked">): CheckEvent[] {
  const at = ({ start }: CheckEvent) => (start ? Date.parse(start) : 0)
  return [
    ...outages.map((outage) => ({ kind: "down" as const, ...outage })),
    ...unchecked.map((gap) => ({ kind: "unchecked" as const, ...gap })),
  ].toSorted((a, b) => at(b) - at(a))
}
