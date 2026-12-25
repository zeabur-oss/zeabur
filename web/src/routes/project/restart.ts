// Restart all services: what it asks for, and what the server's answer says it interrupts.
import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import type { PlanAsk } from "@/components/plan/planner"
import type { Service } from "@/model/service"

export const restartable = (s: Service) =>
  s.kind === "Deployment" || s.kind === "StatefulSet" || s.kind === "DaemonSet"

/** The dialog's rows: who the server says may stop for a short time, and who does not. */
function restartRows(t: Translate, { rollouts }: Schemas.Preview) {
  const interrupted = rollouts.filter((r) => r.downtime).map((r) => r.workload.name)
  const waiting = rollouts.filter((r) => !r.downtime && r.strategy === "OnDelete")
  const rolling = rollouts.length - interrupted.length - waiting.length
  return [
    ...(interrupted.length > 0
      ? [{ title: t("restartAll.interrupts", t("common.list", interrupted)) }]
      : []),
    ...(rolling > 0
      ? [{ title: t(interrupted.length > 0 ? "restartAll.others" : "restartAll.rolling") }]
      : []),
    ...waiting.map((r) => ({ title: t("preview.roll.onDelete", r.workload.name) })),
  ]
}

export function restartAll(t: Translate, services: Service[]): PlanAsk {
  return {
    title: t("projectSettings.restartAll"),
    changes: services.map((s) => ({
      op: "restart" as const,
      workload: { kind: s.kind, name: s.name },
    })),
    summary: {
      lines: [t("restartAll.count", services.length)],
      action: t("ops.restart"),
      rows: (preview) => restartRows(t, preview),
    },
  }
}
