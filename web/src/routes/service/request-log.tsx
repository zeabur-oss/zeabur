// The requests that reached a service through its domains, one row each, in the Logs tab's frame.
import { keepPreviousData, useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useEffect, useState, type ReactNode } from "react"
import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"
import GlobeIcon from "~icons/ph/globe"
import ListIcon from "~icons/ph/list-bullets"
import WarningIcon from "~icons/ph/warning"

import { isUnread, toProblem, type Schemas } from "@/api/client"
import { capabilitiesQuery } from "@/api/queries/cluster"
import { refresh } from "@/api/query-client"
import { requestLogQuery } from "@/api/queries/usage"
import { Segmented } from "@/components/bits"
import { EmptyPage, NothingFound } from "@/components/empty-page"
import { Problem } from "@/components/problem"
import { Refused } from "@/components/refused"
import { useI18n, useT } from "@/i18n"
import { HistoryOff } from "@/components/history-off"
import { serviceLink } from "@/lib/place"
import { isNotInstalled, isRefused, listItems, resourceOf, unreadError } from "@/lib/status"
import { cn } from "@/lib/utils"
import {
  listParams,
  MOST,
  PAGE,
  requestClasses,
  slowerThan,
  whyNoRequests,
  type NoRequests as NoRequestsReason,
  type RequestClass,
  type RequestSearch,
} from "@/model/request-log"
import type { Service } from "@/model/service"
import { ranges, type Range } from "@/model/usage"
import { ComponentAction } from "@/components/component-action"
import { useDuration, useRequestTimes } from "@/components/logs/request-format"
import { RequestHead, RequestRow } from "@/routes/service/request-row"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { FilterField } from "@/components/filter-field"
import { Select } from "@zeabur-oss/design-system/components/select"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

type Change = (change: RequestSearch) => void

/** `time` holds the first list's time, so newer requests do not push out the earlier ones. */
type Asked = { filters: string; limit: number; time?: { from: string; to: string } }

/** Nothing is written to the list, so no filter changes it. */
const isUnrecorded = (log: Schemas.ServiceRequestLog | undefined, why: NoRequestsReason) =>
  listItems(log?.requests)?.length === 0 && why !== "no-match" && why !== "none"

/** The requests of `search`, with more of them or newer ones on request. */
function useRequestList(project: string, service: Service, search: RequestSearch) {
  // More requests are asked for one list; another filter or time starts over.
  const filters = JSON.stringify(listParams(search, 0))
  const [asked, setAsked] = useState<Asked>({ filters, limit: PAGE })
  const { limit, time } = asked.filters === filters ? asked : { limit: PAGE }
  const queryOf = (chosen: RequestSearch) =>
    requestLogQuery(project, service.kind, service.name, listParams(chosen, limit))
  const log = useQuery({
    ...queryOf({ ...search, ...time }),
    placeholderData: keepPreviousData,
  })
  const more = ({ start, end }: Schemas.ServiceRequestLog) =>
    setAsked({
      filters,
      limit: Math.min(limit + PAGE, MOST),
      time: { from: start, to: end },
    })
  const newest = () => {
    setAsked({ filters, limit })
    void refresh(queryOf(search), true)
  }
  return { log, more, newest }
}

/** What stands in for the list when there is none to show. */
function insteadOfList(log: ReturnType<typeof useRequestList>["log"]): ReactNode {
  if (log.data?.historyUnavailable === "disabled-by-admin")
    return (
      <div className="p-4">
        <HistoryOff />
      </div>
    )
  if (isUnread(log))
    return (
      <div className="flex-1 p-4">
        <Problem problem={toProblem(log.error)} />
      </div>
    )
  const error = unreadError(log.data?.requests)
  if (error && log.data)
    return <Unread error={error} log={log.data} onRetry={() => void log.refetch()} />
  return undefined
}

export function RequestLog({
  project,
  service,
  picker,
  search,
  onSearch,
}: {
  project: string
  service: Service
  picker: ReactNode
  search: RequestSearch
  onSearch: Change
}) {
  const { log, more, newest } = useRequestList(project, service, search)
  const instead = insteadOfList(log)
  const { data: capabilities } = useQuery(capabilitiesQuery)
  const why = whyNoRequests(search, service, capabilities)
  const unrecorded = isUnrecorded(log.data, why)
  return (
    <div className="flex min-h-105 flex-1 flex-col overflow-hidden rounded-xl border border-v2-border bg-card">
      <div className="flex flex-wrap items-center gap-2 border-b border-main p-3">
        {picker}
        {instead || unrecorded ? null : <Filters search={search} onSearch={onSearch} />}
      </div>
      {instead ?? (
        <>
          {unrecorded ? null : (
            <StatusBar search={search} onSearch={onSearch} counts={log.data?.counts} />
          )}
          <Listed
            project={project}
            service={service}
            log={log.data}
            search={search}
            onSearch={onSearch}
            why={why}
            stale={log.isPlaceholderData}
            onMore={more}
          />
          <Footer log={log.data} busy={log.isFetching} onRefresh={newest} />
        </>
      )}
    </div>
  )
}

function Filters({ search, onSearch }: { search: RequestSearch; onSearch: Change }) {
  return (
    <>
      <TimePicker search={search} onSearch={onSearch} />
      <SearchText value={search.search ?? ""} onChange={(text) => onSearch({ search: text })} />
      <DurationPicker search={search} onSearch={onSearch} />
    </>
  )
}

function TimePicker({ search, onSearch }: { search: RequestSearch; onSearch: Change }) {
  const t = useT()
  const time = useRequestTimes()
  const { from, to, range = "1h" } = search
  const times: { value: Range | "point"; label: string }[] = ranges.map((value) => ({
    value,
    label: t("logs.run.last", t(`usage.rangeLong.${value}`)),
  }))
  if (from && to) {
    const format = isRecent(from) ? "minute" : "datedMinute"
    times.unshift({
      value: "point",
      label: t("requests.between", time(format, from), time(format, to)),
    })
  }
  return (
    <Select
      size="sm"
      aria-label={t("requests.time")}
      value={from && to ? "point" : range}
      onValueChange={(value) => {
        if (value !== "point") onSearch({ range: value, from: undefined, to: undefined })
      }}
      items={times}
    />
  )
}

function DurationPicker({ search, onSearch }: { search: RequestSearch; onSearch: Change }) {
  const t = useT()
  const duration = useDuration()
  return (
    <Select
      size="sm"
      aria-label={t("usage.latency")}
      value={String(search.slowerThan ?? "any")}
      onValueChange={(value) =>
        onSearch({ slowerThan: slowerThan.find((choice) => String(choice) === value) })
      }
      items={[
        { value: "any", label: t("requests.anyDuration") },
        ...slowerThan.map((choice) => ({
          value: String(choice),
          label: t("requests.slowerThan", duration(choice / 1000)),
        })),
      ]}
    />
  )
}

const isRecent = (iso: string) => Date.now() - Date.parse(iso) < 12 * 3_600_000

/** Searches once the typing pauses. */
function SearchText({
  value,
  onChange,
}: {
  value: string
  onChange: (value: string | undefined) => void
}) {
  const t = useT()
  // `sent` is what this field asked for last: when it arrives, what was typed since stays.
  const [typed, setTyped] = useState<{ from: string; text: string; sent?: string }>({
    from: value,
    text: value,
  })
  if (typed.from !== value)
    setTyped({ from: value, text: typed.sent === value ? typed.text : value })
  const text = typed.text
  useEffect(() => {
    const next = text.trim()
    if (next === value) return
    const timer = window.setTimeout(() => {
      setTyped((now) => ({ ...now, sent: next }))
      onChange(next || undefined)
    }, 300)
    return () => window.clearTimeout(timer)
  })
  return (
    <FilterField
      wide
      value={text}
      maxLength={170}
      onChange={(text) => setTyped({ ...typed, text })}
      label={t("requests.search")}
      className="min-w-36 flex-1"
    />
  )
}

const dots: Record<RequestClass, string> = {
  "2xx": "bg-ok",
  "3xx": "bg-foreground/30",
  "4xx": "bg-warn",
  "5xx": "bg-fail",
}

function StatusBar({
  search,
  onSearch,
  counts,
}: {
  search: RequestSearch
  onSearch: Change
  counts?: Schemas.RequestCounts | null
}) {
  const t = useT()
  const { locale } = useI18n()
  // A phone has room for the counts of what failed only.
  const number = (n?: number, failed = false) =>
    n === undefined ? null : (
      <span
        className={cn(
          "font-normal text-tertiary tabular-nums",
          failed ? undefined : "max-sm:hidden",
        )}
      >
        {n.toLocaleString(locale)}
      </span>
    )
  return (
    <div className="flex shrink-0 overflow-x-auto border-b border-main px-3 py-2">
      <Segmented
        label={t("requests.status")}
        value={search.status ?? "all"}
        onChange={(status) => onSearch({ status: status === "all" ? undefined : status })}
        options={[
          {
            value: "all",
            label: (
              <>
                {t("requests.all")}
                {number(counts?.all)}
              </>
            ),
          },
          ...requestClasses.map((status) => ({
            value: status,
            label: (
              <>
                <span className={cn("size-1.5 rounded-xs", dots[status])} aria-hidden="true" />
                {status}
                {number(counts?.[status], status === "4xx" || status === "5xx")}
              </>
            ),
          })),
        ]}
      />
    </div>
  )
}

function Listed({
  project,
  service,
  log,
  search,
  onSearch,
  why,
  stale,
  onMore,
}: {
  project: string
  service: Service
  /** Undefined until the first read ends. */
  log?: Schemas.ServiceRequestLog
  search: RequestSearch
  onSearch: Change
  /** Why there is no request, when there is none. */
  why: NoRequestsReason
  /** Of the filters chosen before, while the new ones are read. */
  stale: boolean
  onMore: (log: Schemas.ServiceRequestLog) => void
}) {
  const t = useT()
  if (!log)
    return (
      <div className="flex flex-1 p-3">
        <Skeleton className="min-h-80 flex-1" />
      </div>
    )
  const requests = listItems(log.requests) ?? []
  if (requests.length === 0 && !stale)
    return (
      <NoRequests
        project={project}
        service={service}
        search={search}
        onSearch={onSearch}
        why={why}
      />
    )
  const dated = Date.parse(log.end) - Date.parse(log.start) > 12 * 3_600_000 || !isRecent(log.start)
  return (
    <div
      aria-busy={stale}
      className={cn(
        "min-h-0 flex-1 basis-0 overflow-y-auto max-lg:basis-auto",
        stale && "opacity-60",
      )}
    >
      <RequestHead dated={dated} />
      <ul aria-label={t("usage.requests")} className="divide-y divide-main">
        {requests.map((request) => (
          <RequestRow
            key={`${request.startedAt} ${request.clientAddress} ${request.method} ${request.host}${request.path}`}
            request={request}
            dated={dated}
          />
        ))}
      </ul>
      {log.truncated ? (
        <div className="flex justify-center border-t border-main p-3 text-sm text-secondary">
          {log.limit < MOST ? (
            <Button variant="outline" size="sm" onClick={() => onMore(log)} disabled={stale}>
              {t("requests.earlier")}
            </Button>
          ) : (
            <p>{t("requests.most", MOST)}</p>
          )}
        </div>
      ) : null}
    </div>
  )
}

function Footer({
  log,
  busy,
  onRefresh,
}: {
  log?: Schemas.ServiceRequestLog
  busy: boolean
  onRefresh: () => void
}) {
  const t = useT()
  const count = listItems(log?.requests)?.length
  return (
    <div className="flex min-h-9 shrink-0 flex-wrap items-center gap-x-3 border-t border-main px-3 py-1 text-xs text-secondary tabular-nums">
      {count === undefined ? null : (
        <span>{t(log?.truncated ? "requests.latest" : "requests.count", count)}</span>
      )}
      <span>{t("requests.onlyDomains")}</span>
      <Button variant="ghost" size="xs" className="ml-auto" onClick={onRefresh} disabled={busy}>
        <ArrowClockwiseIcon aria-hidden="true" data-icon="inline-start" />
        {t("logs.refresh")}
      </Button>
    </div>
  )
}

function NoRequests({
  project,
  service,
  search,
  onSearch,
  why,
}: {
  project: string
  service: Service
  search: RequestSearch
  onSearch: Change
  why: NoRequestsReason
}) {
  const t = useT()
  const { from, range = "1h" } = search
  const none = from ? t("requests.noneThen") : t("requests.none", t(`usage.rangeLong.${range}`))
  switch (why) {
    case "no-match":
      return (
        <NothingFound
          title={t("requests.noMatch")}
          query={search.search}
          clear={t("common.clearFilters")}
          onClear={() => onSearch({ status: undefined, search: undefined, slowerThan: undefined })}
          framed
        />
      )
    case "no-domain":
      return (
        <EmptyPage
          framed
          icon={GlobeIcon}
          title={t("requests.noDomain")}
          text={t("requests.noDomainWhat")}
        >
          <Link
            {...serviceLink(project, service, { tab: "networking" })}
            className={buttonVariants({ variant: "outline", size: "sm" })}
          >
            {t("usage.setDomain")}
          </Link>
        </EmptyPage>
      )
    case "outdated":
      return (
        <EmptyPage framed icon={ListIcon} title={none} text={t("requests.outdated")}>
          <ViewTraefik />
        </EmptyPage>
      )
    case "elsewhere":
      return (
        <EmptyPage
          framed
          icon={ListIcon}
          title={t("requests.elsewhere")}
          text={t("requests.elsewhereWhat")}
        >
          <ViewTraefik />
        </EmptyPage>
      )
    case "none":
      return (
        <EmptyPage
          framed
          icon={ListIcon}
          title={none}
          text={range === "7d" || from ? undefined : t("usage.noRequestsWhat")}
        />
      )
  }
}

function ViewTraefik() {
  const t = useT()
  return <ComponentAction id="traefik">{t("usage.viewComponent")}</ComponentAction>
}

function Unread({
  error,
  log,
  onRetry,
}: {
  error: Schemas.Status
  log: Schemas.ServiceRequestLog
  onRetry: () => void
}) {
  const t = useT()
  if (isNotInstalled(error))
    return (
      <EmptyPage
        framed
        icon={ListIcon}
        title={t("requests.needsStore")}
        text={t("requests.needsStoreWhat")}
      >
        <ComponentAction id="victoria-logs">{t("requests.installStore")}</ComponentAction>
      </EmptyPage>
    )
  if (isRefused(error))
    return (
      <div className="p-4">
        <Refused
          refusal="unreadable"
          what={t("requests.whatRead")}
          missing={[`get ${resourceOf(error)}`]}
        >
          <p className="type-meta text-muted-foreground">
            {t(log.source.via === "project-member" ? "logs.historyRoles" : "logs.historyProxyHint")}
          </p>
        </Refused>
      </div>
    )
  return (
    <EmptyPage
      framed
      icon={WarningIcon}
      title={t(error.code === 400 ? "logs.queryRejected" : "logs.historyUnavailable")}
      text={
        <span className="font-mono break-words" translate="no">
          {error.details ? error.message : `${log.source.service}: ${error.message}`}
        </span>
      }
    >
      <Button variant="outline" size="sm" onClick={onRetry}>
        {t("logs.refresh")}
      </Button>
    </EmptyPage>
  )
}
