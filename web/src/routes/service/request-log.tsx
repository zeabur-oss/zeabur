// The requests that reached a service through its domains, one row each, in the Logs tab's frame.
import { keepPreviousData, useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useEffect, useState, type ReactNode } from "react"
import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"

import { toProblem, type Schemas } from "@/api/client"
import { capabilitiesQuery, refresh, requestLogQuery } from "@/api/queries"
import { Segmented } from "@/components/bits"
import { useOpenComponent } from "@/components/component-installs"
import { Problem } from "@/components/problem"
import { Refused } from "@/components/refused"
import { useI18n, useT } from "@/i18n"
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
  type RequestClass,
  type RequestSearch,
} from "@/model/request-log"
import type { Service } from "@/model/service"
import { ranges, type Range } from "@/model/usage"
import { useDuration, useRequestTimes } from "@/routes/service/request-format"
import { RequestHead, RequestRow } from "@/routes/service/request-row"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"
import { Illustration } from "@zeabur-oss/design-system/components/illustration"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Select } from "@zeabur-oss/design-system/components/select"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

type Change = (change: RequestSearch) => void

/** `time` holds the first list's time, so newer requests do not push out the earlier ones. */
type Asked = { filters: string; limit: number; time?: { from: string; to: string } }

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
  const t = useT()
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
  const error = log.isError ? undefined : unreadError(log.data?.requests)
  const unread = log.isError || error !== undefined
  return (
    <div className="flex min-h-105 flex-1 flex-col overflow-hidden rounded-xl border border-v2-border bg-card">
      <div className="flex flex-wrap items-center gap-2 border-b border-main p-3">
        {picker}
        {unread ? null : <Filters search={search} onSearch={onSearch} />}
      </div>
      {log.isError ? (
        <div className="flex-1 p-4">
          <Problem problem={toProblem(log.error)} />
        </div>
      ) : error && log.data ? (
        <Unread error={error} log={log.data} onRetry={() => void log.refetch()} />
      ) : (
        <>
          <StatusBar search={search} onSearch={onSearch} counts={log.data?.counts} />
          {log.data ? (
            <Listed
              project={project}
              service={service}
              log={log.data}
              search={search}
              onSearch={onSearch}
              stale={log.isPlaceholderData}
              onMore={more}
            />
          ) : (
            <div className="flex flex-1 p-3">
              <Skeleton className="min-h-80 flex-1" />
            </div>
          )}
          <Footer log={log.data}>
            <Button
              variant="ghost"
              size="xs"
              className="ml-auto"
              onClick={newest}
              disabled={log.isFetching}
            >
              <ArrowClockwiseIcon aria-hidden="true" data-icon="inline-start" />
              {t("logs.refresh")}
            </Button>
          </Footer>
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
    <Input
      type="search"
      size="sm"
      value={text}
      maxLength={170}
      onChange={(event) => setTyped({ ...typed, text: event.target.value })}
      aria-label={t("requests.search")}
      placeholder={t("requests.search")}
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
  stale,
  onMore,
}: {
  project: string
  service: Service
  log: Schemas.ServiceRequestLog
  search: RequestSearch
  onSearch: Change
  /** Of the filters chosen before, while the new ones are read. */
  stale: boolean
  onMore: (log: Schemas.ServiceRequestLog) => void
}) {
  const t = useT()
  const requests = listItems(log.requests) ?? []
  if (requests.length === 0 && !stale)
    return <NoRequests project={project} service={service} search={search} onSearch={onSearch} />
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

function Footer({ log, children }: { log?: Schemas.ServiceRequestLog; children: ReactNode }) {
  const t = useT()
  const count = listItems(log?.requests)?.length
  return (
    <div className="flex min-h-9 shrink-0 flex-wrap items-center gap-x-3 border-t border-main px-3 py-1 text-xs text-secondary tabular-nums">
      {count === undefined ? null : (
        <span>{t(log?.truncated ? "requests.latest" : "requests.count", count)}</span>
      )}
      <span>{t("requests.onlyDomains")}</span>
      {children}
    </div>
  )
}

function Message({
  title,
  text,
  picture,
  children,
}: {
  title: string
  text?: ReactNode
  picture?: "no-results" | "empty"
  children?: ReactNode
}) {
  return (
    <Empty className="flex-1">
      <EmptyHeader>
        {picture ? (
          <EmptyMedia>
            <Illustration kind={picture} seed="requests" className="w-24" />
          </EmptyMedia>
        ) : null}
        <EmptyTitle>{title}</EmptyTitle>
        {text ? <EmptyDescription>{text}</EmptyDescription> : null}
      </EmptyHeader>
      {children}
    </Empty>
  )
}

function NoRequests({
  project,
  service,
  search,
  onSearch,
}: {
  project: string
  service: Service
  search: RequestSearch
  onSearch: Change
}) {
  const t = useT()
  const { data: capabilities } = useQuery(capabilitiesQuery)
  const why = whyNoRequests(search, service, capabilities)
  const { from, range = "1h" } = search
  const none = from ? t("requests.noneThen") : t("requests.none", t(`usage.rangeLong.${range}`))
  switch (why) {
    case "no-match":
      return (
        <Message title={t("requests.noMatch")} picture="no-results">
          <Button
            variant="outline"
            size="sm"
            onClick={() =>
              onSearch({ status: undefined, search: undefined, slowerThan: undefined })
            }
          >
            {t("requests.clear")}
          </Button>
        </Message>
      )
    case "no-domain":
      return (
        <Message title={t("requests.noDomain")} text={t("requests.noDomainWhat")}>
          <Link
            {...serviceLink(project, service, { tab: "networking" })}
            className={buttonVariants({ variant: "outline", size: "sm" })}
          >
            {t("usage.setDomain")}
          </Link>
        </Message>
      )
    case "outdated":
      return (
        <Message title={none} text={t("requests.outdated")}>
          <ViewTraefik />
        </Message>
      )
    case "elsewhere":
      return (
        <Message title={t("requests.elsewhere")} text={t("requests.elsewhereWhat")}>
          <ViewTraefik />
        </Message>
      )
    case "none":
      return (
        <Message
          title={none}
          text={range === "7d" || from ? undefined : t("usage.noRequestsWhat")}
          picture="empty"
        />
      )
  }
}

function ViewTraefik() {
  const t = useT()
  const open = useOpenComponent()
  return (
    <Button variant="outline" size="sm" onClick={() => open("traefik")}>
      {t("usage.viewComponent")}
    </Button>
  )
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
  const open = useOpenComponent()
  if (isNotInstalled(error))
    return (
      <Message title={t("requests.needsStore")} text={t("requests.needsStoreWhat")}>
        <Button variant="outline" size="sm" onClick={() => open("victoria-logs")}>
          {t("requests.installStore")}
        </Button>
      </Message>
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
            {t(log.source.via === "zeabur-proxy" ? "logs.historyRoles" : "logs.historyProxyHint")}
          </p>
        </Refused>
      </div>
    )
  return (
    <Message
      title={t("logs.historyUnavailable")}
      text={
        <span className="font-mono break-words" translate="no">
          {log.source.service}: {error.message}
        </span>
      }
    >
      <Button variant="outline" size="sm" onClick={onRetry}>
        {t("logs.refresh")}
      </Button>
    </Message>
  )
}
