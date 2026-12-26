// One request: a row that opens to its details, and the way to what the service wrote then.
import { Link } from "@tanstack/react-router"
import { useId, useState } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import { useI18n, useT } from "@/i18n"
import { formatSize } from "@/lib/format"
import { cn } from "@/lib/utils"
import { statusText, type ServiceRequest } from "@/model/request-log"
import { useDuration, useRequestTimes } from "@/routes/service/request-format"

import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Facts, Fact } from "@zeabur-oss/design-system/components/facts"
import {
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@zeabur-oss/design-system/components/table"

export function RequestHead({ dated }: { dated: boolean }) {
  const t = useT()
  return (
    <TableHeader sticky aria-hidden="true" className="max-sm:hidden">
      <TableRow>
        <TableHead className={dated ? "w-40" : "w-28"}>{t("requests.time")}</TableHead>
        <TableHead className="w-20">{t("requests.status")}</TableHead>
        <TableHead className="w-24">{t("requests.method")}</TableHead>
        <TableHead>{t("requests.url")}</TableHead>
        <TableHead className="w-28 text-right">{t("usage.latency")}</TableHead>
      </TableRow>
    </TableHeader>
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
    <TableBody role="listitem" className="max-sm:block">
      <TableRow className="relative max-sm:block">
        <TableCell className="max-sm:block">
          <button
            type="button"
            aria-expanded={open}
            aria-controls={open ? details : undefined}
            aria-label={[
              ended,
              socket ? "WebSocket" : status,
              socket ? undefined : method,
              host + path,
              duration(request.duration),
            ]
              .filter(Boolean)
              .join(" ")}
            onClick={() => setOpen(!open)}
            className="group flex w-full items-center gap-2 text-left after:absolute after:inset-0 focus-visible:after:ring-2 focus-visible:after:ring-inset focus-visible:after:ring-ring"
          >
            <CaretRightIcon
              aria-hidden="true"
              className="size-4 shrink-0 text-tertiary group-aria-expanded:rotate-90 max-sm:hidden"
            />
            <span className="font-mono text-secondary max-sm:hidden">{ended}</span>
            <span className="flex min-w-0 flex-1 flex-col justify-center gap-0.5 sm:hidden">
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
        </TableCell>
        {socket ? (
          <TableCell colSpan={2} className="max-sm:hidden">
            WebSocket
          </TableCell>
        ) : (
          <>
            <TableCell className="max-sm:hidden">
              <RequestStatus status={status} />
            </TableCell>
            <TableCell className="max-sm:hidden">
              <span className="block truncate font-mono text-secondary">{method}</span>
            </TableCell>
          </>
        )}
        <TableCell className="max-sm:hidden" translate="no" title={host + path}>
          <span className="flex min-w-0 font-mono">
            <span className="min-w-0 shrink-999 truncate text-tertiary">{host}</span>
            <span className="min-w-0 truncate">{path}</span>
          </span>
        </TableCell>
        <TableCell className="text-right max-sm:hidden">
          <span className="text-secondary tabular-nums">{duration(request.duration)}</span>
        </TableCell>
      </TableRow>
      {open ? (
        <TableRow className="max-sm:block">
          <TableCell colSpan={5} className="whitespace-normal max-sm:block">
            <Details id={details} request={request} />
          </TableCell>
        </TableRow>
      ) : null}
    </TableBody>
  )
}

function Details({ id, request }: { id: string; request: ServiceRequest }) {
  const t = useT()
  const { locale } = useI18n()
  const duration = useDuration()
  const time = useRequestTimes()
  const { startedAt, endedAt, status, method, path } = request
  return (
    <div id={id} className="flex flex-col gap-3">
      <p className="font-mono break-all select-all" translate="no">
        {request.host}
        {path}
      </p>
      <Facts>
        <Fact label={t("requests.started")}>{time("exact", startedAt)}</Fact>
        <Fact label={t("requests.ended")}>{time("exact", endedAt)}</Fact>
        {status == null ? (
          <Fact label={t("requests.connected")}>{duration(request.duration)}</Fact>
        ) : (
          <Fact label={t("requests.status")}>{statusText(status)}</Fact>
        )}
        <Fact label={t("requests.client")}>
          <span className="font-mono text-xs break-all" translate="no">
            {request.clientAddress}
          </span>
        </Fact>
        <Fact label={t("requests.received")}>{formatSize(request.requestBytes, locale)}</Fact>
        <Fact label={t("requests.sent")}>{formatSize(request.responseBytes, locale)}</Fact>
        <Fact label={t("requests.protocol")}>{request.protocol}</Fact>
      </Facts>
      <div>
        <Link
          from="/projects/$project/services/$kind/$name"
          to="."
          search={(search) => ({
            ...search,
            request: { startedAt, endedAt, status: status ?? undefined, method, path },
          })}
          className={buttonVariants({ variant: "secondary" })}
        >
          {t("requests.seeLogs")}
        </Link>
      </div>
    </div>
  )
}
