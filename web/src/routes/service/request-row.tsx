// One request: a row that opens to its details, and the way to what the service wrote then.
import { Link } from "@tanstack/react-router"
import { useId, useState, type ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import { useI18n, useT } from "@/i18n"
import { formatSize } from "@/lib/format"
import { cn } from "@/lib/utils"
import { statusText, type ServiceRequest } from "@/model/request-log"
import { useDuration, useRequestTimes } from "@/routes/service/request-format"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"

/** The columns; `dated` leaves room for the day. */
const grid = (dated: boolean) =>
  cn(
    "hidden items-center gap-x-3 px-3 sm:grid",
    dated ? "grid-cols-request-dated" : "grid-cols-request",
  )

export function RequestHead({ dated }: { dated: boolean }) {
  const t = useT()
  return (
    <div
      aria-hidden="true"
      className={cn(
        grid(dated),
        "sticky top-0 z-1 border-b border-main bg-card py-2 text-xs text-secondary",
      )}
    >
      <span />
      <span>{t("requests.time")}</span>
      <span>{t("requests.status")}</span>
      <span>{t("requests.method")}</span>
      <span>{t("requests.url")}</span>
      <span className="text-right">{t("usage.latency")}</span>
    </div>
  )
}

const tone = (status: number) =>
  status >= 500 ? "text-fail" : status >= 400 ? "text-warn-strong" : "text-main"

/** The status code; a WebSocket connection has none. */
export function RequestStatus({ status }: { status?: number | null }) {
  if (status == null) return null
  return <span className={cn("font-medium", tone(status))}>{status}</span>
}

export function RequestRow({ request, dated }: { request: ServiceRequest; dated: boolean }) {
  const [open, setOpen] = useState(false)
  const details = useId()
  const duration = useDuration()
  const time = useRequestTimes()
  const { status, method, host, path } = request
  const ended = time(dated ? "dated" : "clock", request.endedAt)
  const socket = status == null
  return (
    <li>
      <button
        type="button"
        aria-expanded={open}
        aria-controls={open ? details : undefined}
        onClick={() => setOpen(!open)}
        className="group w-full text-left text-sm focus-inset hover:bg-hover aria-expanded:bg-hover"
      >
        <span className={cn(grid(dated), "min-h-9 py-1.5 font-mono text-xs")}>
          <CaretRightIcon
            aria-hidden="true"
            className="size-3.5 text-tertiary group-aria-expanded:rotate-90"
          />
          <span className="text-secondary">{ended}</span>
          {socket ? (
            <span className="col-span-2 text-secondary">WebSocket</span>
          ) : (
            <>
              <RequestStatus status={status} />
              <span className="truncate text-secondary">{method}</span>
            </>
          )}
          <span className="flex min-w-0" title={host + path} translate="no">
            <span className="min-w-0 shrink-999 truncate text-secondary">{host}</span>
            <span className="min-w-0 truncate">{path}</span>
          </span>
          <span className="text-right font-sans text-secondary tabular-nums">
            {duration(request.duration)}
          </span>
        </span>
        <span className="flex min-h-14 flex-col justify-center gap-0.5 px-3 py-2 sm:hidden">
          <span className="flex min-w-0 items-baseline gap-2 font-mono text-xs">
            <RequestStatus status={status} />
            <span className="text-secondary">{socket ? "WebSocket" : method}</span>
            <span className="truncate" translate="no">
              {path}
            </span>
          </span>
          <span className="flex min-w-0 items-baseline gap-2 text-xs text-secondary tabular-nums">
            <span className="shrink-0">{ended}</span>
            <span className="truncate" translate="no">
              {host}
            </span>
            <span className="ml-auto shrink-0">{duration(request.duration)}</span>
          </span>
        </span>
      </button>
      {open ? <Details id={details} request={request} /> : null}
    </li>
  )
}

function Fact({ name, children }: { name: string; children: ReactNode }) {
  return (
    <div className="flex min-w-0 flex-col gap-0.5">
      <dt className="type-meta text-secondary">{name}</dt>
      <dd className="text-sm break-words text-main tabular-nums">{children}</dd>
    </div>
  )
}

function Details({ id, request }: { id: string; request: ServiceRequest }) {
  const t = useT()
  const { locale } = useI18n()
  const duration = useDuration()
  const time = useRequestTimes()
  const { startedAt, endedAt, status, method, path } = request
  return (
    <div
      id={id}
      className="flex flex-col gap-4 border-t border-main bg-surface-page px-3 py-4 sm:pl-9.5"
    >
      <p className="font-mono text-xs break-all text-main select-all" translate="no">
        {request.host}
        {path}
      </p>
      <dl className="grid grid-cols-2 gap-x-4 gap-y-3 sm:grid-cols-request-facts">
        <Fact name={t("requests.started")}>{time("exact", startedAt)}</Fact>
        <Fact name={t("requests.ended")}>{time("exact", endedAt)}</Fact>
        {status == null ? (
          <Fact name={t("requests.connected")}>{duration(request.duration)}</Fact>
        ) : (
          <Fact name={t("requests.status")}>{statusText(status)}</Fact>
        )}
        <Fact name={t("requests.client")}>
          <span className="font-mono text-xs break-all" translate="no">
            {request.clientAddress}
          </span>
        </Fact>
        <Fact name={t("requests.received")}>{formatSize(request.requestBytes, locale)}</Fact>
        <Fact name={t("requests.sent")}>{formatSize(request.responseBytes, locale)}</Fact>
        <Fact name={t("requests.protocol")}>{request.protocol}</Fact>
      </dl>
      <div>
        <Link
          from="/projects/$project/services/$kind/$name"
          to="."
          search={(search) => ({
            ...search,
            request: { startedAt, endedAt, status: status ?? undefined, method, path },
          })}
          className={buttonVariants({ variant: "outline", size: "sm" })}
        >
          {t("requests.seeLogs")}
        </Link>
      </div>
    </div>
  )
}
