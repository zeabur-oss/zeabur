import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import { serviceId } from "@/model/service"
import { menuName, type MenuService } from "@/model/service-actions"

export const nameOf = (s: MenuService) => ("canChange" in s ? s.namespace + "/" : "") + menuName(s)

function exclusions(plan?: Schemas.PlanResponse) {
  const reasons = new Map<string, "serviceMenu.noReplicas" | "serviceMenu.paused">()
  if (!plan) return reasons
  for (const r of plan.preview.rollouts)
    if (r.replicas === 0) reasons.set(serviceId(r.workload), "serviceMenu.noReplicas")
  for (const { target, before } of plan.objects) {
    const spec = before?.spec as { paused?: boolean } | undefined
    if (target.kind === "Deployment" && spec?.paused)
      reasons.set(serviceId(target), "serviceMenu.paused")
  }
  return reasons
}

export function restartAll(t: Translate, services: MenuService[], plan?: Schemas.PlanResponse) {
  const reasons = exclusions(plan)
  const skipped: { title: string; hint: string }[] = []
  const targets = services.filter((s) => {
    const reason =
      s.kind === "CronJob"
        ? "serviceMenu.scheduled"
        : s.kind === "Job"
          ? "serviceMenu.job"
          : reasons.get(serviceId(s))
    if (reason) skipped.push({ title: t("serviceMenu.skipped", nameOf(s)), hint: t(reason) })
    return !reason
  })
  const changes = targets.map(({ kind, name }) => ({
    op: "restart" as const,
    workload: { kind, name },
  }))
  return { targets, changes, skipped }
}

export function restartIntro(t: Translate, rollouts: Schemas.Rollout[], targets: MenuService[]) {
  const server = targets.filter((s) => "canChange" in s)
  const away = server.filter((s) => s.elsewhere).map(nameOf)
  return [
    targets.length > 1 && rollouts.some((r) => r.downtime) ? t("restartAll.warning") : "",
    away.length ? t("server.services.elsewhere", t("common.list", away)) : "",
    server.some((s) => s.elsewhere == null) ? t("server.services.mayRestart") : "",
  ]
    .filter(Boolean)
    .join(t("common.gap"))
}

export function uninterrupted(
  target: MenuService,
  plan: Pick<Schemas.PlanResponse, "preview" | "risk">,
) {
  const [roll] = plan.preview.rollouts
  return (
    (!("canChange" in target) || target.elsewhere === false) &&
    plan.risk.level !== "high" &&
    plan.preview.rollouts.length === 1 &&
    !!roll &&
    serviceId(roll.workload) === serviceId(target) &&
    roll.actions.includes("roll") &&
    roll.strategy !== "OnDelete" &&
    !roll.downtime
  )
}
