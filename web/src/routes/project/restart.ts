// Restart all services: what it asks for, and what the server's answer says it interrupts.
import type { Translate } from "@/i18n"
import type { PlanAsk } from "@/components/plan/planner"
import { replaceEffects } from "@/model/replace-effects"
import type { Service } from "@/model/service"

export const restartable = (s: Service) =>
  s.kind === "Deployment" || s.kind === "StatefulSet" || s.kind === "DaemonSet"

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
      rows: ({ rollouts }) => replaceEffects(t, rollouts).map((title) => ({ title })),
    },
  }
}
