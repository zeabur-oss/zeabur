// The last lines a failing service wrote: where most causes are said in its own words.
import { keepPreviousData, useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import CaretRightIcon from "~icons/ph/caret-right"

import { isUnread } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { logsQuery } from "@/api/queries"
import { EmptyLine } from "@/components/empty-page"
import { LoadingRows } from "@/components/page"
import { StatusDot } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { cn } from "@/lib/utils"
import { failedRunOf } from "@/model/recent"
import type { Service } from "@/model/service"
import { Group } from "@/components/group"
import { parseLine } from "@/routes/service/log-lines"

const LINES = 6

export function LogTail({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const run = failedRunOf(service)
  const readable = useLogsReadable(project)
  if (!run || !readable) return null
  const previous = run.previous || undefined
  return (
    <Group
      id="log-tail"
      title={t("overview.lastLines")}
      action={
        <Link
          {...serviceLink(project, service, {
            tab: "logs",
            pod: run.pod,
            container: run.container,
            previous,
          })}
          className="flex items-center gap-0.5 rounded text-xs font-medium text-secondary hover:text-main"
        >
          {t("overview.seeAll")}
          <CaretRightIcon className="size-3.5" aria-hidden="true" />
        </Link>
      }
    >
      <Lines project={project} run={run} />
    </Group>
  )
}

function Lines({
  project,
  run,
}: {
  project: string
  run: NonNullable<ReturnType<typeof failedRunOf>>
}) {
  const t = useT()
  const { locale, timeZone } = useI18n()
  const query = logsQuery(project, run.pod, {
    container: run.container,
    tailLines: LINES,
    previous: run.previous,
    timestamps: true,
  })
  const logs = useQuery({
    ...query,
    queryKey: [...query.queryKey, run.stop],
    placeholderData: keepPreviousData,
  })
  if (logs.isPending)
    return (
      <div className="px-4 py-3">
        <LoadingRows label={t("common.loading")} rows={2} />
      </div>
    )
  if (isUnread(logs))
    return (
      <p className="flex items-center gap-2 px-4 py-3 type-body text-secondary">
        <StatusDot health="warn" />
        {t("overview.lastLinesFailed")}
      </p>
    )
  const lines = logs.data.lines.filter((line) => line.trim() !== "").slice(-LINES)
  if (lines.length === 0) return <EmptyLine>{t("overview.lastLinesNone")}</EmptyLine>
  const clock = new Intl.DateTimeFormat(locale, {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
    timeZone,
  })
  return (
    <ol className="flex flex-col py-2 type-mono" translate="no">
      {lines.map((raw, i) => {
        const line = parseLine(raw)
        return (
          <li key={`${i}:${raw}`} className="flex min-w-0 gap-4 px-4 py-1">
            {line.time === undefined ? null : (
              <span className="shrink-0 text-tertiary tabular-nums">{clock.format(line.time)}</span>
            )}
            <span
              className={cn(
                "min-w-0 wrap-anywhere",
                line.severity === "error" ? "text-fail-strong" : "text-main",
              )}
            >
              {line.text}
            </span>
          </li>
        )
      })}
    </ol>
  )
}
