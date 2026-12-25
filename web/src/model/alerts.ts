import type { Schemas } from "@/api/client"
import type { Health, Service } from "@/model/service"

export type Alert = Schemas.FalcoAlert

type Named = Pick<Service, "kind" | "name">

/** Whether the server found the alert's pod to be one of `service`. */
export const isAbout = ({ service: of }: Alert, service: Named) =>
  of?.kind === service.kind && of.name === service.name

export interface Folded {
  alert: Alert
  /** How many times it fired; `alert` is the newest. */
  count: number
}

/** The same rule on the same container running the same command, once, newest first. */
export function folded(alerts: Alert[]): Folded[] {
  const seen = new Map<string, Folded>()
  for (const alert of alerts) {
    const key = [alert.rule, alert.pod, alert.container, alert.command].join("\u0000")
    const known = seen.get(key)
    if (known) known.count += 1
    else seen.set(key, { alert, count: 1 })
  }
  return [...seen.values()]
}

export const severityHealth: Record<Alert["severity"], Health> = {
  critical: "fail",
  high: "fail",
  medium: "warn",
  low: "idle",
  info: "idle",
}

/** Whether a reading of the reports has alerts to list or fields that did not read. */
export const hasNews = (data: Pick<Schemas.RuntimeAlerts, "items" | "errors">) =>
  data.items.length > 0 || data.errors.length > 0
