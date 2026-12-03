import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"
import CaretDownIcon from "~icons/ph/caret-down"

import { useLogsReadable } from "@/api/logs-access"
import { Ago } from "@/components/bits"
import { plainReason, StatusDot } from "@/components/status"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@zeabur-oss/design-system/components/popover"
import {
  SummaryCardCount,
  SummaryCardSince,
} from "@zeabur-oss/design-system/components/summary-card"
import { SwapText } from "@zeabur-oss/design-system/components/swap-text"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { useI18n, useT } from "@/i18n"
import { formatAgo, formatTime } from "@/lib/format"
import { podLogsLink, podObjectLink } from "@/lib/place"
import { cn } from "@/lib/utils"
import { podHealth, podReason, type Pod, type Service } from "@/model/service"

const cellColour = {
  fail: "bg-fail",
  warn: "bg-hatch bg-warn/30 text-warn",
  ok: "bg-ok/85",
  idle: "hairline-ring ring-idle ring-inset",
  progress: "bg-progress",
} as const

const cellBox = "size-2 rounded-xs"

function usePodLabel() {
  const t = useT()
  return (pod: Pod) => {
    const reason = podReason(pod)
    return [
      pod.name,
      reason ?? (pod.ready ? t("pod.ready") : t("pod.notReady")),
      t("pod.restarts", pod.restarts),
    ].join(t("common.sep"))
  }
}

/** The controller's count where there is one: during a rollout old and new pods overlap. */
export function replicaCounts(service: Service): {
  ready: number
  desired: number
} {
  return (
    service.replicas ?? {
      ready: service.pods.filter((pod) => pod.ready).length,
      desired: service.pods.length,
    }
  )
}

export function PodCells({
  service,
  project,
  max = 10,
}: {
  service: Service
  /** Given, each square links to the pod's logs. */
  project?: string
  max?: number
}) {
  const t = useT()
  const label = usePodLabel()
  const logs = useLogsReadable(project)
  const { ready, desired } = replicaCounts(service)
  if (service.pods.length === 0 && desired === 0)
    return <span className="text-xs text-muted-foreground">—</span>
  return (
    <span className="flex items-center gap-2">
      <span className={cn("tabular-nums", ready < desired && "text-warn-strong")}>
        {ready}/{desired}
      </span>
      <ul className="flex items-center gap-0.5" aria-label={t("pod.pods")}>
        {service.pods.slice(0, max).map((pod) => {
          const health = podHealth(pod)
          const className = cn(
            "inline-flex items-center justify-center",
            cellBox,
            cellColour[health],
          )
          return (
            <li key={pod.name} className="flex">
              {project && logs ? (
                <Tooltip content={label(pod)}>
                  <Link
                    {...podLogsLink(project, service, pod.name)}
                    aria-label={t("pod.logsOf", pod.name)}
                    className={className}
                    onClick={(event) => event.stopPropagation()}
                  />
                </Tooltip>
              ) : (
                <span className={className} title={label(pod)} />
              )}
            </li>
          )
        })}
        {service.pods.length > max ? (
          <li className="pl-0.5 type-micro text-muted-foreground">+{service.pods.length - max}</li>
        ) : null}
      </ul>
    </span>
  )
}

/** Each pod with its state, a logs button and a link to its YAML. */
export function PodList({
  project,
  pods,
  primary,
  onLogs,
}: {
  project: string
  pods: Pod[]
  /** The pod a database writes through. */
  primary?: string | null
  onLogs: (pod: string) => void
}) {
  const t = useT()
  const logs = useLogsReadable(project)
  if (pods.length === 0)
    return <p className="px-2 py-1.5 text-xs text-muted-foreground">{t("pod.none")}</p>
  return (
    <ul className="flex max-h-80 flex-col overflow-y-auto">
      {pods.map((pod) => {
        const health = podHealth(pod)
        const reason = plainReason(t, pod.cause) ?? (pod.ready ? t("pod.ready") : t("pod.notReady"))
        return (
          <li key={pod.name} className="flex flex-col gap-0.5 rounded px-2 py-1.5">
            <span className="flex min-w-0 items-center gap-2 text-xs">
              <StatusDot health={health} />
              <span className="min-w-0 flex-1 truncate font-mono" translate="no">
                {pod.name}
              </span>
              {pod.name === primary ? (
                <span className="shrink-0 type-meta text-muted-foreground">{t("pod.primary")}</span>
              ) : null}
              {logs ? (
                <button
                  type="button"
                  onClick={() => onLogs(pod.name)}
                  className="shrink-0 rounded px-1 text-muted-foreground hit-area hover:bg-muted hover:text-foreground"
                  aria-label={t("pod.logsOf", pod.name)}
                >
                  {t("tab.logs")}
                </button>
              ) : null}
              <Link
                {...podObjectLink(project, pod.name)}
                className="shrink-0 rounded px-1 text-muted-foreground hit-area hover:bg-muted hover:text-foreground"
                aria-label={t("yaml.label", pod.name)}
              >
                {t("pod.yaml")}
              </Link>
            </span>
            <span className="flex flex-wrap gap-x-2 pl-3.5 type-meta text-muted-foreground">
              <span className={health === "ok" ? undefined : "text-foreground"}>{reason}</span>
              {pod.node ? (
                <span className="font-mono" translate="no">
                  {pod.node}
                </span>
              ) : null}
              {pod.createdAt ? <Ago iso={pod.createdAt} /> : null}
              {pod.restarts > 0 ? <span>{t("pod.restarts", pod.restarts)}</span> : null}
            </span>
          </li>
        )
      })}
    </ul>
  )
}

/** The ready count beside a status word; it opens the replicas. */
export function ReplicaCount({
  project,
  pods,
  ready,
  desired,
  primary,
  onLogs,
  children,
}: {
  project: string
  pods: Pod[]
  ready: number
  desired: number
  primary?: string | null
  onLogs: (pod: string) => void
  /** Under the list, such as the way to the replica settings. */
  children?: ReactNode
}) {
  const t = useT()
  return (
    <Popover>
      <PopoverTrigger
        render={<SummaryCardCount aria-label={t("overview.replicas", ready, desired)} />}
      >
        <SwapText variant="number">{`${ready}/${desired}`}</SwapText>
        <CaretDownIcon aria-hidden="true" />
      </PopoverTrigger>
      <PopoverContent>
        <PodList project={project} pods={pods} primary={primary} onLogs={onLogs} />
        {children ? (
          <div className="mt-1 border-t border-v2-border px-2 pt-2 pb-1">{children}</div>
        ) : null}
      </PopoverContent>
    </Popover>
  )
}

/** When the newest replica started, or when the object was created before any did. */
export function Started({ pods, created }: { pods: Pod[]; created?: string | null }) {
  const t = useT()
  const { locale } = useI18n()
  const since =
    pods
      .map((pod) => pod.createdAt)
      .filter((at): at is string => !!at)
      .toSorted()
      .at(-1) ??
    created ??
    undefined
  if (!since) return null
  return (
    <SummaryCardSince>
      <Tooltip content={formatTime(since, locale)}>
        <time dateTime={since}>{t("overview.started", formatAgo(since, locale))}</time>
      </Tooltip>
    </SummaryCardSince>
  )
}
