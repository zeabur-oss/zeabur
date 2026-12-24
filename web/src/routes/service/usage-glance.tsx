import { useQuery } from "@tanstack/react-query"
import type { ReactNode } from "react"

import { usageQuery } from "@/api/queries"
import { Explain } from "@/components/section"
import { useT } from "@/i18n"
import { useQuantityFormat as useFormat } from "@/lib/quantity"
import { listItems } from "@/lib/status"
import type { Service } from "@/model/service"
import { measured, sumUsage, templateAmounts } from "@/model/usage"
import { UsageBar } from "@/routes/service/usage-bar"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

/** Live CPU and memory beside the service's address; its place is kept while metrics-server answers. */
export function UsageGlance({
  project,
  service,
  action,
}: {
  project: string
  service: Service
  action: ReactNode
}) {
  const t = useT()
  const usage = useQuery(usageQuery(project))
  const pending = usage.isPending && service.pods.some((pod) => pod.ready)
  if (!pending && !listItems(usage.data?.pods)) return null
  const { requests, limits } = templateAmounts(service)
  const sum = usage.data ? sumUsage(measured(service, usage.data)) : undefined
  if (!pending && !sum?.pods) return null
  const pods = sum?.pods ?? service.pods.length
  const scale = (value?: number) => (value === undefined ? undefined : value * pods)
  const replicas = service.pods.length
  return (
    <div className="flex min-w-0 flex-col gap-5 border-t border-v2-border px-5 py-5 @3xl:w-72 @3xl:shrink-0 @3xl:border-t-0 @3xl:border-l">
      <div className="flex items-center justify-between gap-2">
        <span className="type-meta text-muted-foreground">
          {t("usage.title")}
          {replicas > 1 ? ` ${t("usage.acrossPods", replicas)}` : ""}
        </span>
        {action}
      </div>
      {(["cpu", "memory"] as const).map((kind) => (
        <TotalBlock
          key={kind}
          title={t(kind === "cpu" ? "resources.cpu" : "resources.memory")}
          means={t(kind === "cpu" ? "explain.cpu" : "explain.memory")}
          used={sum?.[kind]}
          request={scale(requests[kind])}
          limit={scale(limits[kind])}
          kind={kind}
          replicas={replicas}
          measuredPods={pods}
          pending={pending}
        />
      ))}
    </div>
  )
}

function TotalBlock({
  title,
  means,
  used,
  request,
  limit,
  kind,
  replicas,
  measuredPods,
  pending,
}: {
  title: string
  /** What the resource is, for a page a first-time user reads. */
  means: string
  used?: number
  request?: number
  limit?: number
  kind: "cpu" | "memory"
  replicas: number
  measuredPods: number
  pending: boolean
}) {
  const t = useT()
  const f = useFormat()
  const fmt = kind === "cpu" ? f.cpu : f.memory
  const label = [
    title,
    used !== undefined ? t("usage.usedWord", fmt(used)) : "",
    request !== undefined ? t("usage.reservedWord", fmt(request)) : "",
    limit !== undefined ? t("usage.maxWord", fmt(limit)) : t("usage.noMax"),
  ]
    .filter(Boolean)
    .join(t("common.sep"))
  return (
    <div className="flex min-w-0 flex-col gap-2">
      <div className="flex items-baseline justify-between gap-2">
        <span className="type-meta text-muted-foreground">
          <Explain means={means}>{title}</Explain>
        </span>
        <TotalFigure pending={pending} used={used} limit={limit} fmt={fmt} />
      </div>
      <UsageBar used={used} request={pending ? undefined : request} limit={limit} label={label} />
      <TotalFoot
        request={request}
        limit={limit}
        fmt={fmt}
        sampled={measuredPods < replicas ? [measuredPods, replicas] : undefined}
      />
    </div>
  )
}

/** A total's figure: what was used and its share of the maximum. */
function TotalFigure({
  pending,
  used,
  limit,
  fmt,
}: {
  pending: boolean
  used?: number
  limit?: number
  fmt: (value: number) => string
}) {
  const t = useT()
  const f = useFormat()
  if (pending)
    return (
      <span key="pending" className="type-figure">
        <Skeleton className="inline-block h-5 w-16" />
      </span>
    )
  if (used === undefined) return null
  return (
    <span className="flex items-baseline gap-1.5">
      <span className="type-figure tabular-nums">{fmt(used)}</span>
      {limit ? (
        <span className="type-meta text-muted-foreground tabular-nums">
          {t("usage.ofMax", f.percent(used / limit))}
        </span>
      ) : null}
    </span>
  )
}

/** A total's reserved and maximum amounts, and how many replicas were sampled. */
function TotalFoot({
  request,
  limit,
  fmt,
  sampled,
}: {
  request?: number
  limit?: number
  fmt: (value: number) => string
  sampled?: [number, number]
}) {
  const t = useT()
  return (
    <span className="flex flex-wrap gap-x-3 type-meta text-muted-foreground tabular-nums">
      <span>
        {request !== undefined ? t("usage.reservedWord", fmt(request)) : t("usage.noReserved")}
      </span>
      <span>{limit !== undefined ? t("usage.maxWord", fmt(limit)) : t("usage.noMax")}</span>
      {sampled ? <span>{t("usage.sampledOf", ...sampled)}</span> : null}
    </span>
  )
}
