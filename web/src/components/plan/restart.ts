import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import type { PlanAsk } from "@/components/plan/planner"
import { replaceEffects } from "@/model/replace-effects"
import { serviceId, type Service } from "@/model/service"
import { restartable } from "@/model/service-actions"

export function restartAll(t: Translate, services: Service[], selected = false): PlanAsk {
  const targets = services.filter(restartable)
  const single = selected && services.length === 1 ? targets[0] : undefined
  const skipped = services
    .filter((s) => !restartable(s))
    .map((s) => ({
      title: t("serviceMenu.skipped", s.name),
      hint: t(
        s.kind === "CronJob"
          ? "serviceMenu.scheduled"
          : s.kind === "Job"
            ? "serviceMenu.job"
            : "serviceMenu.paused",
      ),
    }))
  return {
    title: single
      ? t("title.restart", single.name)
      : selected
        ? t("serviceMenu.restart")
        : t("projectSettings.restartAll"),
    restartIfUninterrupted: !!single,
    changes: targets.map((s) => ({
      op: "restart" as const,
      workload: { kind: s.kind, name: s.name },
    })),
    summary: {
      lines: [t("restartAll.count", targets.length)],
      action: t("ops.restart"),
      rows: ({ rollouts }) => [
        ...replaceEffects(t, rollouts).map((title) => ({ title })),
        ...skipped,
      ],
    },
  }
}

export function uninterrupted(ask: PlanAsk, plan: Pick<Schemas.PlanResponse, "preview" | "risk">) {
  const [one] = ask.changes
  if (
    !ask.restartIfUninterrupted ||
    ask.resume ||
    ask.changes.length !== 1 ||
    one?.op !== "restart" ||
    plan.risk.level === "high"
  )
    return false
  const [roll] = plan.preview.rollouts
  return (
    plan.preview.rollouts.length === 1 &&
    !!roll &&
    serviceId(roll.workload) === serviceId(one.workload) &&
    roll.actions.includes("roll") &&
    !roll.downtime
  )
}
