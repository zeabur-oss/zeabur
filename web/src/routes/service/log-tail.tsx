// The last lines a failing service wrote: where most causes are said in its own words.
import { keepPreviousData, useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import CaretRightIcon from "~icons/ph/caret-right"

import { isUnread } from "@/api/client"
import { useLogsReadable } from "@/api/logs-access"
import { logsQuery } from "@/api/queries"
import { EmptyLine } from "@/components/empty-page"
import { OverviewPart } from "@/components/overview-card"
import { LoadingRows } from "@/components/page"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { cn } from "@/lib/utils"
import { failedRunOf } from "@/model/recent"
import type { Service } from "@/model/service"
import { parseLine } from "@/routes/service/log-lines"

import { buttonVariants } from "@zeabur-oss/design-system/components/button"

const LINES = 6

type Run = NonNullable<ReturnType<typeof failedRunOf>>

/** The failed run whose last lines tell why; nothing for a person who may not read logs. */
export function useFailedRun(project: string, service: Service): Run | undefined {
  const readable = useLogsReadable(project)
  return readable ? failedRunOf(service) : undefined
}

export function LogTail({
  project,
  service,
  run,
}: {
  project: string
  service: Service
  run: Run
}) {
  const t = useT()
  const previous = run.previous || undefined
  return (
    <OverviewPart
      id="log-tail"
      title={t("overview.lastLines")}
      aside={
        <Link
          {...serviceLink(project, service, {
            tab: "logs",
            pod: run.pod,
            container: run.container,
            previous,
          })}
          className={buttonVariants({ variant: "ghost", className: "-me-3" })}
        >
          {t("overview.seeAll")}
          <CaretRightIcon className="size-3.5" aria-hidden="true" />
        </Link>
      }
    >
      <Lines project={project} run={run} />
    </OverviewPart>
  )
}

function Lines({ project, run }: { project: string; run: Run }) {
  const t = useT()
  const query = logsQuery(project, run.pod, {
    container: run.container,
    tailLines: LINES,
    previous: run.previous,
    timestamps: false,
  })
  const logs = useQuery({
    ...query,
    queryKey: [...query.queryKey, run.stop],
    placeholderData: keepPreviousData,
  })
  if (logs.isPending)
    return (
      <div className="px-5 py-2.5">
        <LoadingRows label={t("common.loading")} rows={2} />
      </div>
    )
  if (isUnread(logs))
    return (
      <p className="flex items-center gap-2 px-5 py-2.5 type-body text-secondary">
        <StatusDot health="warn" />
        {t("overview.lastLinesFailed")}
      </p>
    )
  const lines = logs.data.lines.filter((line) => line.trim() !== "").slice(-LINES)
  if (lines.length === 0) return <EmptyLine>{t("overview.lastLinesNone")}</EmptyLine>
  return (
    <ol className="flex flex-col pt-1 pb-4 type-mono" translate="no">
      {lines.map((raw, i) => {
        const line = parseLine(raw)
        return (
          <li key={`${i}:${raw}`} className="flex min-w-0 px-5 py-0.5">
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
