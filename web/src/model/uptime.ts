import type { Schemas } from "@/api/client"

type Uptime = Pick<Schemas.ProjectUptime, "metricsError" | "health">
type Domain = Pick<Schemas.DomainUptime, "check" | "measured">

export type UptimeState = "off" | "up" | "down" | "waiting" | "unknown"

/** What a domain's check says: no check runs, nothing is known yet, or whether it answered. */
export function uptimeState(uptime: Uptime, { check, measured }: Domain): UptimeState {
  if (measured?.up != null) return measured.up ? "up" : "down"
  if (!check) return "off"
  return uptime.metricsError || uptime.health === "fail" || measured ? "unknown" : "waiting"
}
