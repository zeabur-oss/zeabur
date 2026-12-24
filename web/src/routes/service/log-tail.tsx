// The last lines a failing service wrote: where most causes are said in its own words.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import CaretRightIcon from "~icons/ph/caret-right"

import { useLogsReadable } from "@/api/logs-access"
import { logsQuery } from "@/api/queries"
import { LoadingRows } from "@/components/page"
import { Section } from "@/components/section"
import { StatusDot } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { cn } from "@/lib/utils"
import { failedRunOf } from "@/model/recent"
import type { Service } from "@/model/service"
import { parseLine } from "@/routes/service/logs"

const LINES = 6

export function LogTail({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const run = failedRunOf(service)
  const readable = useLogsReadable(project)
  if (!run || !readable) return null
  const previous = run.previous || undefined
  return (
    <Section
      id="log-tail"
      title={t("overview.lastLines")}
      description={t(run.previous ? "overview.lastLinesBefore" : "overview.lastLinesOf", run.pod)}
      action={
        <Link
          {...serviceLink(project, service, { tab: "logs", pod: run.pod, previous })}
          className="flex items-center gap-0.5 rounded text-xs font-medium text-secondary hover:text-main"
        >
          {t("common.all")}
          <CaretRightIcon className="size-3.5" aria-hidden="true" />
        </Link>
      }
    >
      <Lines project={project} run={run} />
    </Section>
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
  const logs = useQuery(
    logsQuery(project, run.pod, {
      container: run.container,
      tailLines: LINES,
      previous: run.previous,
      timestamps: true,
    }),
  )
  if (logs.isPending)
    return (
      <div className="px-5 py-3">
        <LoadingRows label={t("common.loading")} rows={2} />
      </div>
    )
  if (logs.isError)
    return (
      <p className="flex items-center gap-2 px-5 py-3 type-body text-secondary">
        <StatusDot health="warn" />
        {t("overview.lastLinesFailed")}
      </p>
    )
  const lines = logs.data.lines.filter((line) => line.trim() !== "").slice(-LINES)
  if (lines.length === 0)
    return <p className="px-5 py-3 type-body text-secondary">{t("overview.lastLinesNone")}</p>
  const clock = new Intl.DateTimeFormat(locale, {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
    timeZone,
  })
  return (
    <ol className="flex flex-col gap-1.5 px-5 py-3 type-mono" translate="no">
      {lines.map((raw, i) => {
        const line = parseLine(raw)
        return (
          <li key={`${i}:${raw}`} className="flex min-w-0 gap-x-4 max-sm:flex-col">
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
