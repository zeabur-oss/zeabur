// What happened lately, newest first: the same list for a service, a schedule and a database.
import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"
import CheckIcon from "~icons/ph/check"
import RocketLaunchIcon from "~icons/ph/rocket-launch"
import WarningIcon from "~icons/ph/warning"

import { useLogsReadable } from "@/api/logs-access"
import { OverviewPart } from "@/components/overview-card"
import { StatusDot } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { capitalized, formatMoment, formatTime } from "@/lib/format"
import type { Icon } from "@/lib/icon"
import { podLogsLink } from "@/lib/place"
import { cn } from "@/lib/utils"
import { lastStops, type Stop } from "@/model/recent"
import type { Pod } from "@/model/service"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

export interface Happened {
  id: string
  /** Unset when the cluster does not say when. */
  at?: string
  title: string
  meta?: ReactNode
  kind: "deployed" | "done" | "warn" | "fail"
}

const looks: Record<Happened["kind"], { icon: Icon; className?: string }> = {
  deployed: { icon: RocketLaunchIcon },
  done: { icon: CheckIcon },
  warn: { icon: WarningIcon, className: "text-warn-strong" },
  fail: { icon: WarningIcon, className: "text-fail-strong" },
}

const SHOWN = 5

export function Activity({
  items,
  loading = false,
  failed,
  empty,
  note,
  action,
  className,
}: {
  items: Happened[]
  loading?: boolean
  /** A list that could not be read, which is not the same as empty. */
  failed?: string
  empty: string
  /** What the list can't say. */
  note?: string
  /** Where the rest is. */
  action?: ReactNode
  className?: string
}) {
  const t = useT()
  const shown = items.toSorted((a, b) => (b.at ?? "").localeCompare(a.at ?? "")).slice(0, SHOWN)
  return (
    <OverviewPart id="recent" title={t("recent.title")} aside={action} className={className}>
      {failed ? (
        <p className="flex items-center gap-2 px-5 py-2.5 text-sm text-secondary">
          <StatusDot health="warn" />
          {failed}
        </p>
      ) : null}
      {shown.length > 0 ? (
        <ol className="flex flex-col px-5 pt-2 pb-4">
          {shown.map((item) => (
            <Row key={item.id} item={item} />
          ))}
        </ol>
      ) : loading || failed ? null : (
        <p className="px-5 pt-2 pb-4 text-sm text-secondary">{empty}</p>
      )}
      {note ? <p className="px-5 pb-4 text-xs text-secondary">{note}</p> : null}
    </OverviewPart>
  )
}

function Row({ item: { at, title, meta, kind } }: { item: Happened }) {
  const { locale } = useI18n()
  const { icon: KindIcon, className } = looks[kind]
  return (
    <li className="group/row relative flex min-w-0 gap-3 pb-4 last:pb-0">
      <span className="w-20 shrink-0 pt-0.5 text-xs leading-5 text-secondary tabular-nums">
        {at ? (
          <Tooltip content={formatTime(at, locale)}>
            <time dateTime={at}>{capitalized(formatMoment(at, locale))}</time>
          </Tooltip>
        ) : null}
      </span>
      <span
        aria-hidden="true"
        className="relative flex w-6 shrink-0 justify-center before:absolute before:top-6 before:-bottom-4 before:border-l before:border-main group-last/row:before:hidden"
      >
        <span
          className={cn(
            "flex size-6 items-center justify-center rounded-full border border-main bg-card text-secondary",
            className,
          )}
        >
          <KindIcon className="size-3.5" />
        </span>
      </span>
      <span className="flex min-w-0 flex-1 flex-col pt-0.5">
        <span className="text-sm font-medium wrap-anywhere text-main">{title}</span>
        {meta ? <span className="text-xs text-secondary tabular-nums">{meta}</span> : null}
      </span>
    </li>
  )
}

/** The replicas' last stops. While the service keeps failing, one line for all of them. */
export function useStops(
  project: string,
  owner: { kind: string; name: string },
  pods: Pod[],
  { failing = false, linked = true } = {},
): Happened[] {
  const t = useT()
  const logs = useLogsReadable(project) && linked
  const stops = lastStops(pods)
  const why = ({ outOfMemory, exitCode }: Stop) =>
    outOfMemory ? t("usage.markerOom") : t("recent.exitCode", exitCode)
  const link = (stop: Stop) =>
    logs ? (
      <Link
        {...podLogsLink(project, owner, stop.pod, { previous: true, container: stop.container })}
        className="ml-2 rounded-sm font-medium hover:text-main hover:underline"
        aria-label={t("pod.logsOf", stop.pod)}
      >
        {t("tab.logs")}
      </Link>
    ) : null
  const [last] = stops
  if (failing && last)
    return [
      {
        id: "stops",
        at: last.at,
        title: t(
          "recent.keepsStopping",
          stops.reduce((sum, stop) => sum + stop.restarts, 0),
        ),
        meta: (
          <>
            {why(last)}
            {link(last)}
          </>
        ),
        kind: "fail",
      },
    ]
  return stops.map((stop) => {
    const ready = pods.find((pod) => pod.name === stop.pod)?.ready
    return {
      id: `${stop.pod}/${stop.container}`,
      at: stop.at,
      title: t("recent.restarted"),
      meta: (
        <>
          {t("common.clauses", [why(stop), ...(ready ? [t("recent.recovered")] : [])])}
          {link(stop)}
        </>
      ),
      kind: "warn",
    }
  })
}
