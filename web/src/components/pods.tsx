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
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { useT } from "@/i18n"
import { podLogsLink, podObjectLink } from "@/lib/place"
import { cn } from "@/lib/utils"
import { podHealth, podReason, type Health, type Pod } from "@/model/service"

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

export function PodCells({
  pods,
  counts: { ready, desired },
  logsOf,
  max = 10,
}: {
  pods: Pod[]
  counts: { ready: number; desired: number }
  /** Given, each square links to the pod's logs on this service. */
  logsOf?: { project: string; service: { kind: string; name: string } }
  max?: number
}) {
  const t = useT()
  const label = usePodLabel()
  const logs = useLogsReadable(logsOf?.project)
  if (pods.length === 0 && desired === 0)
    return <span className="text-xs text-muted-foreground">—</span>
  return (
    <span className="flex items-center gap-2">
      <span className={cn("tabular-nums", ready < desired && "text-warn-strong")}>
        {ready}/{desired}
      </span>
      <ul className="flex items-center gap-0.5" aria-label={t("pod.pods")}>
        {pods.slice(0, max).map((pod) => {
          const health = podHealth(pod)
          const className = cn(
            "inline-flex items-center justify-center",
            cellBox,
            cellColour[health],
          )
          return (
            <li key={pod.name} className="flex">
              {logsOf && logs ? (
                <Tooltip content={label(pod)}>
                  <Link
                    {...podLogsLink(logsOf.project, logsOf.service, pod.name)}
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
        {pods.length > max ? (
          <li className="pl-0.5 type-micro text-muted-foreground">+{pods.length - max}</li>
        ) : null}
      </ul>
    </span>
  )
}

/** Each pod with its state, a logs button and a link to its YAML. */
function PodList({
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

/** How many replicas are ready, as a fact's value; it opens the replicas. */
export function ReplicaCount({
  project,
  health,
  pods,
  ready,
  desired,
  primary,
  onLogs,
  children,
}: {
  project: string
  health: Health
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
      <PopoverTrigger>
        <span className="-mx-1.5 flex min-w-0 items-center gap-2 rounded-md px-1.5 py-1 text-left text-sm text-main transition-colors hover:bg-v2-surface-hover">
          <StatusDot health={health} />
          {t("overview.replicasReady", ready, desired)}
          <CaretDownIcon aria-hidden="true" className="size-3.5 shrink-0 text-secondary" />
        </span>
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
