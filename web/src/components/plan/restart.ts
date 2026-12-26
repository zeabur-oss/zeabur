import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import type { PlanAsk } from "@/components/plan/planner"
import { replaceEffects } from "@/model/replace-effects"
import { serviceId } from "@/model/service"
import { restartable, type MenuService } from "@/model/service-actions"

export function restartAll(t: Translate, services: MenuService[], selected = false): PlanAsk {
  const targets = services.filter(restartable)
  const single = selected && services.length === 1 ? targets[0] : undefined
  const away = targets.filter((s) => "elsewhere" in s && s.elsewhere).map((s) => s.name)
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
        ? t("serviceMenu.restart", targets.length)
        : t("projectSettings.restartAll"),
    restartIfUninterrupted: !!single && !away.length,
    changes: targets.map((s) => ({
      op: "restart" as const,
      workload: { kind: s.kind, name: s.name },
    })),
    summary: {
      lines: [],
      intro: ({ rollouts }) => restartIntro(t, rollouts, away, !single),
      action: t("ops.restart"),
      rows: ({ rollouts }) => [...replaceEffects(t, rollouts), ...skipped],
    },
  }
}

export function restartIntro(
  t: Translate,
  rollouts: Schemas.Rollout[],
  away: string[],
  multiple = true,
) {
  return [
    multiple && rollouts.some((r) => r.downtime) ? t("restartAll.warning") : "",
    away.length ? t("server.services.elsewhere", t("common.list", away)) : "",
  ]
    .filter(Boolean)
    .join(t("common.gap"))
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
