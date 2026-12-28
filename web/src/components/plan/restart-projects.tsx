import { useMutation, useQuery } from "@tanstack/react-query"
import { useEffect, useRef, useState } from "react"
import { toast } from "sonner"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import type { Schemas } from "@/api/client"
import { nodeServicesQuery } from "@/api/node-services"
import { projectChanged, queryClient, reviewOnce } from "@/api/queries"
import { planProject } from "@/api/zeabur"
import { PlanFrame } from "@/components/cluster-plan"
import { Frame } from "@/components/members/frame"
import { RestartPending } from "@/components/plan/pending"
import { DataLosses, losesData } from "@/components/plan/preview"
import { nameOf, restartAll, restartIntro, uninterrupted } from "@/components/plan/restart"
import { SummaryRows } from "@/components/plan/summary-rows"
import type { Point } from "@/components/point-menu"
import { Problem } from "@/components/problem"
import { useT, type Translate } from "@/i18n"
import { serverServices } from "@/model/node-services"
import { applyPlan } from "@/model/apply"
import { plannedOf } from "@/components/plan/ops/objects"
import { readinessOf } from "@/model/probe-edit"
import { replaceEffects, scratchRows } from "@/model/replace-effects"
import { serviceId } from "@/model/service"
import { collidingNames, menuName, serviceKey, type MenuService } from "@/model/service-actions"

interface Request {
  services: MenuService[]
  point?: Point
  all?: boolean
  restarted?: (done: MenuService[]) => void
}
type Props = Request & { node?: string; close: () => void }

const keyOf = ({ services }: Request) => services.map(serviceKey).join(" ")

/** Each request has its own instance, because the page stays usable while a restart is planned. */
export function useRestart(node?: string) {
  const [requests, set] = useState<Request[]>([])
  return {
    open: (request: Request) =>
      set((all) => (all.some((r) => keyOf(r) === keyOf(request)) ? all : [...all, request])),
    dialog: requests.map((request) => (
      <RestartProjects
        key={keyOf(request)}
        {...request}
        node={node}
        close={() => set((all) => all.filter((r) => r !== request))}
      />
    )),
  }
}

async function placed(node: string, services: MenuService[]) {
  const data = await queryClient.query({ ...nodeServicesQuery(node), staleTime: 0 })
  const remaining = new Set(services.map(serviceKey))
  return serverServices(data).flatMap(({ actions: service }) => {
    return service && remaining.has(serviceKey(service)) ? [service] : []
  })
}

async function review(t: Translate, services: MenuService[], signal: AbortSignal) {
  const plans = []
  const skipped = []
  const groups = new Map<string, MenuService[]>()
  for (const service of services) {
    const targets = groups.get(service.namespace) ?? []
    targets.push(service)
    groups.set(service.namespace, targets)
  }
  for (const [project, group] of groups) {
    let ask = restartAll(t, group)
    skipped.push(...ask.skipped)
    while (ask.targets.length) {
      const { targets, changes } = ask
      const plan = await planProject(project, { changes }, { signal })
      ask = restartAll(t, targets, plan)
      if (!ask.skipped.length) {
        plans.push({ project, targets, changes, plan })
        break
      }
      skipped.push(...ask.skipped)
    }
  }
  return { plans, skipped, targets: plans.flatMap((p) => p.targets) }
}
type Review = Awaited<ReturnType<typeof review>>

async function restart({ plans }: Review, restarted: Request["restarted"]) {
  for (const [index, { project, changes, plan, targets }] of plans.entries()) {
    const ending = await applyPlan(project, changes, plan)
    void projectChanged(project)
    if (ending.end === "done") {
      restarted?.(targets)
      continue
    }
    const { problem } = ending
    const done = new Set(problem.applied?.map(serviceId))
    restarted?.(targets.filter((s) => done.has(serviceId(s))))
    const waiting = targets.filter((s) => !done.has(serviceId(s)))
    const uncertain = waiting.filter(
      (s) =>
        ending.end === "unknown" ||
        (problem.unknown && serviceId(s) === serviceId(problem.unknown)),
    )
    const later = plans.slice(index + 1).flatMap((p) => p.targets)
    return {
      problem,
      uncertain,
      remaining: [...waiting.filter((s) => !uncertain.includes(s)), ...later],
    }
  }
}

function ReviewRows({ data }: { data: Review }) {
  const t = useT()
  const previews = data.plans.map(({ project, targets, plan }) => {
    const names = new Map(targets.map((s) => [serviceId(s), nameOf(s)]))
    const named = (w: Schemas.WorkloadRef) => ({ ...w, name: names.get(serviceId(w)) ?? w.name })
    return {
      project,
      ...plan.preview,
      rollouts: plan.preview.rollouts.map((r) => ({
        ...r,
        workload: named(r.workload),
        readiness: readinessOf(plannedOf(plan, r.workload.kind, r.workload.name)?.after),
      })),
      dataLoss: plan.preview.dataLoss.map((loss) => ({
        ...loss,
        workload: loss.workload && named(loss.workload),
      })),
    }
  })
  const rollouts = previews.flatMap((p) => p.rollouts)
  const intro = restartIntro(t, data.targets)
  return (
    <>
      {intro ? <p>{intro}</p> : null}
      <SummaryRows
        rows={[
          ...replaceEffects(t, rollouts),
          ...scratchRows(
            t,
            previews.flatMap((p) => p.dataLoss),
          ),
          ...data.skipped,
        ]}
      />
      {previews.map((preview) => (
        <DataLosses key={preview.project} preview={preview} scratch={false} />
      ))}
    </>
  )
}

function useReview({ services, node, restarted, close, all }: Props) {
  const t = useT()
  const [{ remaining, attempt, uncertain }, set] = useState(() => {
    const collision = collidingNames(services)
    return {
      remaining: all ? services.map((s) => ({ ...s, showKind: collision(s) })) : services,
      attempt: 0,
      uncertain: [] as MenuService[],
    }
  })
  const [accepted, accept] = useState(false)
  const plan = useQuery({
    queryKey: ["restart", node, remaining.map(serviceKey), attempt],
    queryFn: async ({ signal }) =>
      review(
        t,
        node && attempt && remaining.length ? await placed(node, remaining) : remaining,
        signal,
      ),
    ...reviewOnce,
  })
  const apply = useMutation({
    mutationFn: (data: Review) => restart(data, restarted),
    onSuccess: (result, data) => {
      if (!result) {
        const description = data.targets.some((s) => s.showKind)
          ? t("common.list", data.targets.map(nameOf))
          : undefined
        toast.success(t("toast.applied"), { description })
        close()
      } else if (result.problem.kind === "changed") {
        accept(false)
        set({
          remaining: result.remaining,
          attempt: attempt + 1,
          uncertain: [...uncertain, ...result.uncertain],
        })
      }
    },
  })
  const failed = apply.data?.problem.kind === "changed" ? undefined : apply.data
  const unknown = [...uncertain, ...(failed?.uncertain ?? [])]
  const loss = !failed && plan.data?.plans.some((p) => losesData(p.plan))
  const count = plan.data?.targets.length ?? remaining.length
  const single = services.length === 1 ? services[0] : undefined
  return { remaining, attempt, accepted, accept, plan, apply, failed, unknown, loss, count, single }
}

function useImmediate(single: MenuService | undefined, review: ReturnType<typeof useReview>) {
  const { plan, attempt, loss, apply, failed } = review
  const first = plan.data?.plans[0]
  const immediate = !!single && !attempt && !!first && !loss && uninterrupted(single, first.plan)
  const started = useRef(false)
  const { mutate } = apply
  useEffect(() => {
    if (!immediate || started.current || !plan.data) return
    started.current = true
    mutate(plan.data)
  }, [immediate, mutate, plan.data])
  return single && !attempt && (plan.isPending || (immediate && !failed))
}

function Outcome({ review }: { review: ReturnType<typeof useReview> }) {
  const t = useT()
  const { attempt, unknown, failed, plan, remaining, count } = review
  const missed = failed?.remaining ?? remaining
  return (
    <>
      {attempt > 0 && count > 0 ? <p role="alert">{t("plan.replanned")}</p> : null}
      {unknown.length ? (
        <p>{t("server.services.unknown", t("common.list", unknown.map(nameOf)))}</p>
      ) : null}
      {(failed || plan.isError) && missed.length ? (
        <p>{t("serviceMenu.failed", t("common.list", missed.map(nameOf)))}</p>
      ) : null}
    </>
  )
}

function titleOf(
  t: Translate,
  { count, single, failed }: ReturnType<typeof useReview>,
  all?: boolean,
) {
  const one = single ? t("title.restart", menuName(single)) : t("serviceMenu.restart", count)
  const title = all ? t("projectSettings.restartAll") : one
  return failed ? t("effects.title", title) : title
}

function RestartProjects(props: Props) {
  const t = useT()
  const { point, all, close } = props
  const review = useReview(props)
  const { accepted, accept, plan, apply, failed, loss, count, single } = review
  if (useImmediate(all ? undefined : single, review)) return <RestartPending point={point} />
  const title = titleOf(t, review, all)
  if (plan.isError || !count)
    return (
      <Frame title={plan.isError ? title : t("serviceMenu.nothing")} onClose={close} footer={null}>
        <Outcome review={review} />
        {plan.isError ? (
          <Problem error={plan.error} />
        ) : (
          <SummaryRows rows={plan.data?.skipped ?? []} />
        )}
      </Frame>
    )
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
      {(data) => (
        <>
          <Outcome review={review} />
          {failed ? <Problem problem={failed.problem} /> : <ReviewRows data={data} />}
          {loss ? (
            <label className="flex items-start gap-2.5">
              <Checkbox checked={accepted} onCheckedChange={accept} />
              {t("plan.loss.understood")}
            </label>
          ) : null}
        </>
      )}
    </PlanFrame>
  )
}
