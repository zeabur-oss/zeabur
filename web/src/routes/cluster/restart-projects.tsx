import { useMutation, useQuery } from "@tanstack/react-query"
import { useState } from "react"
import { toast } from "sonner"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import { Frame } from "@/components/members/frame"
import { DataLosses, losesData } from "@/components/plan/preview"
import { projectChanged, reviewOnce } from "@/api/queries"
import { planProject } from "@/api/zeabur"
import { PlanFrame } from "@/components/cluster-plan"
import { restartAll, restartIntro } from "@/components/plan/restart"
import { SummaryRows } from "@/components/plan/summary-rows"
import { Problem } from "@/components/problem"
import { useT, type Translate } from "@/i18n"
import { applyPlan } from "@/model/apply"
import type { Unfinished } from "@/model/effects"
import { replaceEffects, scratchRows } from "@/model/replace-effects"
import { serviceId } from "@/model/service"
import type { MenuService } from "@/model/service-actions"

const nameOf = (s: MenuService) => s.namespace + "/" + s.name
async function review(t: Translate, services: MenuService[], signal: AbortSignal) {
  const groups = new Map<string, MenuService[]>()
  for (const service of services) {
    const targets = groups.get(service.namespace) ?? []
    targets.push(service)
    groups.set(service.namespace, targets)
  }
  const plans = []
  for (const [project, targets] of groups) {
    const { changes } = restartAll(t, targets)
    const plan = await planProject(project, { changes }, { signal })
    plans.push({ project, changes, plan, targets })
  }
  return plans
}
type Plans = Awaited<ReturnType<typeof review>>

async function restart(plans: Plans) {
  for (const [index, { project, changes, plan, targets }] of plans.entries()) {
    const ending = await applyPlan(project, changes, plan)
    void projectChanged(project)
    if (ending.end !== "done") {
      const later = plans.slice(index + 1).flatMap((p) => p.targets)
      return { ending, targets, later }
    }
  }
}

function Failure({
  ending,
  targets,
  later,
}: {
  ending: Unfinished
  targets: MenuService[]
  later: MenuService[]
}) {
  const t = useT()
  const { problem } = ending
  const done = new Set(problem.applied?.map(serviceId))
  const waiting = targets.filter((s) => !done.has(serviceId(s)))
  const uncertain = waiting.filter(
    (s) =>
      ending.end === "unknown" || (problem.unknown && serviceId(s) === serviceId(problem.unknown)),
  )
  const missed = [...waiting.filter((s) => !uncertain.includes(s)), ...later]
  return (
    <>
      {missed.length ? (
        <p>{t("serviceMenu.failed", t("common.list", missed.map(nameOf)))}</p>
      ) : null}
      {uncertain.length ? (
        <p>{t("server.services.unknown", t("common.list", uncertain.map(nameOf)))}</p>
      ) : null}
      <Problem problem={problem} />
    </>
  )
}

function Review({ plans }: { plans: Plans }) {
  const t = useT()
  const rollouts = plans.flatMap(({ project, plan }) =>
    plan.preview.rollouts.map((r) => ({
      ...r,
      workload: { ...r.workload, name: project + "/" + r.workload.name },
    })),
  )
  const losses = plans.flatMap(({ project, plan }) =>
    plan.preview.dataLoss.map((loss) => ({
      ...loss,
      workload: loss.workload && { ...loss.workload, name: project + "/" + loss.workload.name },
    })),
  )
  const away = plans
    .flatMap((p) => p.targets)
    .filter((s) => "elsewhere" in s && s.elsewhere)
    .map(nameOf)
  const intro = restartIntro(t, rollouts, away)
  return (
    <>
      {intro ? <p>{intro}</p> : null}
      <SummaryRows rows={[...replaceEffects(t, rollouts), ...scratchRows(t, losses)]} />
      {plans.map(({ project, plan }) =>
        losesData(plan) ? (
          <div key={project}>
            <p translate="no">{project}</p>
            <DataLosses preview={plan.preview} scratch={false} />
          </div>
        ) : null,
      )}
    </>
  )
}

export function RestartProjects({
  services,
  close,
}: {
  services: MenuService[]
  close: () => void
}) {
  const t = useT()
  const [{ remaining, attempt }, set] = useState({ remaining: services, attempt: 0 })
  const [accepted, accept] = useState(false)
  const plan = useQuery({
    queryKey: ["restart", remaining.map((s) => s.id), attempt],
    queryFn: ({ signal }) => review(t, remaining, signal),
    ...reviewOnce,
  })
  const apply = useMutation({
    mutationFn: restart,
    onSuccess: (result) => {
      if (!result) {
        toast.success(t("toast.applied"))
        close()
      } else if (result.ending.end === "changed") {
        accept(false)
        set({ remaining: [...result.targets, ...result.later], attempt: attempt + 1 })
      }
    },
  })
  const failed = apply.data?.ending.end === "changed" ? undefined : apply.data
  const title = t("serviceMenu.restart", remaining.length)
  if (plan.isError)
    return (
      <Frame title={title} onClose={close} footer={null}>
        <p>{t("serviceMenu.failed", t("common.list", remaining.map(nameOf)))}</p>
        <Problem error={plan.error} />
      </Frame>
    )
  const loss = plan.data?.some((p) => losesData(p.plan))
  return (
    <PlanFrame
      title={title}
      plan={plan}
      apply={apply}
      wide={false}
      action={t("ops.restart")}
      destructive={loss}
      ready={(data) => !!data && !failed && (!loss || accepted)}
      onClose={() => {
        if (!apply.isPending) close()
      }}
    >
      {(plans) =>
        failed ? (
          <Failure {...failed} />
        ) : (
          <>
            {attempt > 0 ? <p role="alert">{t("plan.replanned")}</p> : null}
            <Review plans={plans} />
            {loss ? (
              <label className="flex items-start gap-2.5">
                <Checkbox checked={accepted} onCheckedChange={accept} />
                {t("plan.loss.understood")}
              </label>
            ) : null}
          </>
        )
      }
    </PlanFrame>
  )
}
