import type { ReactNode } from "react"

import { useI18n, useT } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { useQuantityFormat as useFormat } from "@/lib/quantity"
import { shortPodName, type Service } from "@/model/service"
import type { Amount, Measured, Note } from "@/model/usage"
import { UsageBar } from "@/routes/service/usage-bar"

import { Badge } from "@zeabur-oss/design-system/components/badge"
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@zeabur-oss/design-system/components/table"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

export function ReplicaTable({
  service,
  rows,
  requests,
  limits,
}: {
  service: Service
  rows: { row: Measured; notes: Note[] }[]
  requests: Amount
  limits: Amount
}) {
  const t = useT()
  const f = useFormat()
  const pair = (
    request: number | undefined,
    limit: number | undefined,
    fmt: (v: number) => string,
  ) => `${request !== undefined ? fmt(request) : "—"} / ${limit !== undefined ? fmt(limit) : "—"}`
  return (
    <Table>
      <TableHeader>
        <TableRow>
          <TableHead>{t("usage.replica")}</TableHead>
          <TableHead className="sm:w-1/4">
            {t("resources.cpu")}
            <span className="ml-1.5 font-normal tabular-nums max-sm:hidden">
              {pair(requests.cpu, limits.cpu, f.millicores)}
            </span>
          </TableHead>
          <TableHead className="sm:w-1/4">
            {t("resources.memory")}
            <span className="ml-1.5 font-normal tabular-nums max-sm:hidden">
              {pair(requests.memory, limits.memory, f.memory)}
            </span>
          </TableHead>
          <TableHead>
            <span className="sr-only">{t("usage.notes")}</span>
          </TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        {rows.map(({ row, notes }) => (
          <TableRow key={row.pod.name}>
            <TableCell className="w-1/3 max-w-0" translate="no" title={row.pod.name}>
              <span className="block truncate font-mono">{shortPodName(service, row.pod)}</span>
            </TableCell>
            <TableCell>
              <Cell
                value={row.cpu}
                text={row.cpu !== undefined ? f.millicores(row.cpu) : undefined}
                request={requests.cpu}
                limit={limits.cpu}
                label={`${t("resources.cpu")} ${row.pod.name}`}
              />
            </TableCell>
            <TableCell>
              <Cell
                value={row.memory}
                text={row.memory !== undefined ? f.memory(row.memory) : undefined}
                request={requests.memory}
                limit={limits.memory}
                label={`${t("resources.memory")} ${row.pod.name}`}
              />
            </TableCell>
            <TableCell>
              <span className="flex flex-wrap justify-end gap-1">
                {notes.map((note) => (
                  <NotePill key={note.kind} note={note} />
                ))}
              </span>
            </TableCell>
          </TableRow>
        ))}
      </TableBody>
    </Table>
  )
}

function Cell({
  value,
  text,
  request,
  limit,
  label,
}: {
  value?: number
  text?: string
  request?: number
  limit?: number
  label: string
}) {
  return (
    <span className="flex items-center gap-2">
      <span className="shrink-0 whitespace-nowrap tabular-nums sm:w-18 sm:text-right">
        {text ?? <span className="text-secondary">—</span>}
      </span>
      <span className="min-w-0 flex-1 max-sm:hidden">
        <UsageBar used={value} request={request} limit={limit} label={label} />
      </span>
    </span>
  )
}

function NotePill({ note }: { note: Note }) {
  const { t, locale } = useI18n()
  const pill = (tone: "warn" | "fail" | "plain", word: string, hint: ReactNode) => (
    <Tooltip content={hint}>
      <Badge variant={tone === "plain" ? "neutral" : tone} tabIndex={0} className="hit-area">
        {word}
      </Badge>
    </Tooltip>
  )
  switch (note.kind) {
    case "oom":
      return pill(
        "fail",
        t("usage.note.oom"),
        note.at ? t("usage.note.oomHintAt", formatAgo(note.at, locale)) : t("usage.note.oomHint"),
      )
    case "memory-over-request":
      return pill("plain", t("usage.note.overRequest"), t("usage.note.overRequestHint"))
    case "no-sample":
      return pill("plain", t("usage.note.noSample"), t("usage.note.noSampleHint"))
  }
}
