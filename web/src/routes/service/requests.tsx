// The requests to a service: how many, the share answered with a 5xx, and how fast. Without them,
// what is missing and the way to get it.
import { useQuery } from "@tanstack/react-query"
import { Link, useNavigate } from "@tanstack/react-router"
import type { ReactNode } from "react"
import WarningIcon from "~icons/ph/warning"

import { capabilitiesQuery, requestsQuery } from "@/api/queries"
import { OpenComponentButton, useOpenComponent } from "@/components/component-installs"
import { useI18n, useT } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { unreadError } from "@/lib/status"
import { slowest, stepBefore, type RequestSearch } from "@/model/request-log"
import {
  requestSeries,
  requestState,
  stoppedAt,
  type RequestState,
  type ServiceRequests,
} from "@/model/requests"
import type { Service } from "@/model/service"
import type { Range, ServiceMetrics } from "@/model/usage"
import { useDuration } from "@/routes/service/request-format"
import { Trend, TrendCard } from "@/routes/service/trend"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Container } from "@zeabur-oss/design-system/components/container"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

const COMPONENT = "request-metrics"

interface RequestHistory {
  state: RequestState
  data?: ServiceRequests
  range: Range
}

export function useRequests(
  project: string,
  service: Service,
  range: Range,
  enabled: boolean,
): RequestHistory {
  const { data, isError } = useQuery({
    ...requestsQuery(project, service.kind, service.name, range),
    enabled,
  })
  return { state: requestState(data, isError, service), data, range }
}

export function Requests({
  project,
  service,
  requests: { state, data, range },
  restarts,
  sayUnreadable,
}: {
  project: string
  service: Service
  requests: RequestHistory
  restarts: ServiceMetrics["restarts"]
  /** False while the tab already says that the store cannot be read. */
  sayUnreadable: boolean
}) {
  const t = useT()
  const stopped = data && stoppedAt(data)
  switch (state) {
    case "loading":
      return (
        <Cards>
          {(["usage.requests", "usage.errorRate", "usage.latency"] as const).map((title) => (
            <TrendCard key={title} title={t(title)} note="">
              <Skeleton className="h-44 w-full" />
            </TrendCard>
          ))}
        </Cards>
      )
    case "unreadable":
      return sayUnreadable ? <Unreadable data={data} /> : null
    case "counted":
      return (
        <>
          {stopped ? <StoppedAlert at={stopped} /> : null}
          {data ? (
            <RequestCards project={project} service={service} data={data} restarts={restarts} />
          ) : null}
        </>
      )
    case "no-domain":
      return (
        <Missing title={t("usage.noDomain")} text={t("usage.noDomainWhat")}>
          <Link
            {...serviceLink(project, service, { tab: "networking" })}
            className={buttonVariants({ variant: "outline", size: "sm" })}
          >
            {t("usage.setDomain")}
          </Link>
        </Missing>
      )
    case "missing":
      return <NotCounted />
    case "idle":
      return stopped ? (
        <Stopped at={stopped} />
      ) : (
        <Missing
          title={t("usage.noRequests", t(`usage.rangeLong.${range}`))}
          text={range === "7d" ? undefined : t("usage.noRequestsWhat")}
        />
      )
  }
}

const Cards = ({ children }: { children: ReactNode }) => (
  <div className="grid grid-cols-1 gap-5 xl:grid-cols-3">{children}</div>
)

function useRequestFormat() {
  const { locale } = useI18n()
  const t = useT()
  const one = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 })
  const share = new Intl.NumberFormat(locale, { style: "percent", maximumFractionDigits: 1 })
  return {
    number: (n: number) => one.format(n),
    average: (n: number) => one.format(n < 10 ? n : Math.round(n)),
    times: (n: number) => t("usage.times", one.format(n)),
    /** A share that is not zero never reads as zero. */
    share: (n: number) => (n > 0 && n < 0.001 ? `<${share.format(0.001)}` : share.format(n)),
    duration: useDuration(),
  }
}

/** The service's requests, with the filters of `search`. */
const requestsLink = (
  project: string,
  service: { kind: string; name: string },
  search: RequestSearch,
) => ({
  ...serviceLink(project, service),
  search: { ...search, tab: "logs" as const, source: "requests" as const },
})

/** Opens the requests behind a point of a chart. */
function usePick(project: string, service: Service, data: ServiceRequests) {
  const t = useT()
  const navigate = useNavigate()
  return (filter?: (seconds: number) => RequestSearch) => ({
    hint: t("usage.openRequests"),
    open: (seconds: number) =>
      void navigate(
        requestsLink(project, service, {
          range: data.range,
          ...stepBefore(seconds, data.step),
          ...filter?.(seconds),
        }),
      ),
  })
}

function RequestCards({
  project,
  service,
  data,
  restarts,
}: {
  project: string
  service: Service
  data: ServiceRequests
  restarts: ServiceMetrics["restarts"]
}) {
  const t = useT()
  const f = useRequestFormat()
  const series = requestSeries(data)
  const long = t(`usage.rangeLong.${data.range}`)
  const { p95 } = data.latency
  const pick = usePick(project, service, data)
  return (
    <Cards>
      <TrendCard
        title={t("usage.requests")}
        figure={f.times(series.requests)}
        note={t("usage.perMinute", f.average(series.average))}
      >
        <Trend
          times={series.times}
          lines={[
            {
              id: "requests",
              name: t("usage.requestsLine"),
              values: series.perMinute,
              colour: "var(--progress)",
            },
          ]}
          guides={[]}
          marks={[]}
          format={f.number}
          tick={f.number}
          pick={pick()}
          // Half of an axis rounded to fours is a whole number.
          unit={4}
          label={t("usage.chartLabel", t("usage.requests"), long)}
        />
      </TrendCard>
      <TrendCard
        title={t("usage.errorRate")}
        figure={f.share(series.serverErrors / series.requests)}
        note={
          series.serverErrors > 0 ? (
            <Link
              {...requestsLink(project, service, { range: data.range, status: "5xx" })}
              className="underline underline-offset-2"
            >
              {t("usage.serverErrors", f.number(series.serverErrors))}
            </Link>
          ) : (
            t("usage.serverErrors", f.number(0))
          )
        }
      >
        <Trend
          times={series.times}
          lines={[
            {
              id: "errors",
              name: t("usage.errorLine"),
              values: series.failed,
              colour: "var(--fail)",
            },
          ]}
          guides={[]}
          marks={(restarts ?? []).map((r) => ({
            id: r.pod,
            at: r.at,
            kind: r.oomKilled ? "oom" : "restart",
          }))}
          format={f.share}
          tick={f.share}
          unit={0.01}
          most={1}
          pick={pick(() => ({ status: "5xx" }))}
          label={t("usage.chartLabel", t("usage.errorRate"), long)}
        />
      </TrendCard>
      <TrendCard
        title={t("usage.latency")}
        figure={p95 == null ? undefined : f.duration(p95)}
        note={t("usage.p95Note")}
      >
        <Trend
          times={series.times}
          lines={[
            { id: "p95", name: t("usage.p95"), values: series.p95, colour: "var(--chart-1)" },
            { id: "p50", name: t("usage.p50"), values: series.p50, colour: "var(--chart-2)" },
          ]}
          guides={[]}
          marks={[]}
          format={f.duration}
          tick={f.duration}
          unit={0.002}
          pick={pick((at) => ({ slowerThan: slowest(series.p95[series.times.indexOf(at)]) }))}
          label={t("usage.chartLabel", t("usage.latency"), long)}
        />
      </TrendCard>
    </Cards>
  )
}

function Missing({
  title,
  text,
  children,
}: {
  title: string
  text?: ReactNode
  children?: ReactNode
}) {
  const t = useT()
  return (
    <Container title={t("usage.requests")} aria-label={t("usage.requests")}>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex flex-col gap-0.5">
          <p className="type-body font-medium text-main">{title}</p>
          {text ? <p className="type-body text-secondary">{text}</p> : null}
        </div>
        {children}
      </div>
    </Container>
  )
}

/** With the store's answer; without one when Zeabur itself did not answer. */
function Unreadable({ data }: { data?: ServiceRequests }) {
  const t = useT()
  const error = unreadError(data?.points)
  return (
    <Missing
      title={t("usage.requestsUnreadable")}
      text={
        data && error ? (
          <span className="font-mono break-words" translate="no">
            {data.source.service}: {error.message}
          </span>
        ) : undefined
      }
    />
  )
}

/** Nothing was counted yet: the component is not installed, or was a moment ago. */
function NotCounted() {
  const t = useT()
  const open = useOpenComponent()
  const { data } = useQuery(capabilitiesQuery)
  const installed = data?.items
    .flatMap((c) => c.installations)
    .some((i) => i.component === COMPONENT)
  if (installed)
    return (
      <Missing title={t("usage.requestsSoon")} text={t("usage.requestsSoonWhat")}>
        <Button variant="outline" size="sm" onClick={() => open(COMPONENT)}>
          {t("usage.viewComponent")}
        </Button>
      </Missing>
    )
  return (
    <Missing title={t("usage.needsRequestMetrics")} text={t("usage.needsRequestMetricsWhat")}>
      <Button variant="outline" size="sm" onClick={() => open(COMPONENT)}>
        {t("usage.installRequestMetrics")}
      </Button>
    </Missing>
  )
}

function useStopped(at: string) {
  const t = useT()
  const { locale, timeZone } = useI18n()
  const time = new Intl.DateTimeFormat(locale, {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
    timeZone,
  }).format(new Date(at))
  return t("usage.requestsStopped", time)
}

function Stopped({ at }: { at: string }) {
  const t = useT()
  const open = useOpenComponent()
  return (
    <Missing title={useStopped(at)} text={t("usage.requestsStoppedWhat")}>
      <Button variant="outline" size="sm" onClick={() => open(COMPONENT)}>
        {t("usage.viewComponent")}
      </Button>
    </Missing>
  )
}

/** The same above the charts, which still show what was counted before. */
function StoppedAlert({ at }: { at: string }) {
  const t = useT()
  return (
    <Alert variant="warn">
      <WarningIcon aria-hidden="true" />
      <AlertDescription>
        {useStopped(at)} {t("usage.requestsStoppedWhat")}{" "}
        <OpenComponentButton id={COMPONENT} className="underline underline-offset-2">
          {t("usage.viewComponent")}
        </OpenComponentButton>
      </AlertDescription>
    </Alert>
  )
}
