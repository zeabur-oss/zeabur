import type { ReactNode } from "react"

import { useI18n, useT } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { useQuantityFormat as useFormat } from "@/lib/quantity"
import { cn } from "@/lib/utils"
import { shortPodName, type Service } from "@/model/service"
import type { Amount, Measured, Note } from "@/model/usage"
import { UsageBar } from "@/routes/service/usage-bar"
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
    <table className="w-full text-xs">
      <thead>
        <tr className="border-b text-left text-muted-foreground">
          <th className="px-4 py-2 font-medium">{t("usage.replica")}</th>
          <th className="px-2 py-2 sm:w-1/4 font-medium whitespace-nowrap">
            {t("resources.cpu")}
            <span className="ml-1.5 font-normal tabular-nums max-sm:hidden">
              {pair(requests.cpu, limits.cpu, f.millicores)}
            </span>
          </th>
          <th className="px-2 py-2 sm:w-1/4 font-medium whitespace-nowrap">
            {t("resources.memory")}
            <span className="ml-1.5 font-normal tabular-nums max-sm:hidden">
              {pair(requests.memory, limits.memory, f.memory)}
            </span>
          </th>
          <th className="px-2 py-2 pr-4 font-medium">
            <span className="sr-only">{t("usage.notes")}</span>
          </th>
        </tr>
      </thead>
      <tbody className="divide-y">
        {rows.map(({ row, notes }) => (
          <tr key={row.pod.name}>
            <td
              className="max-w-0 truncate w-1/3 px-4 py-2 font-mono"
              translate="no"
              title={row.pod.name}
            >
              {shortPodName(service, row.pod)}
            </td>
            <td className="px-2 py-2">
              <Cell
                value={row.cpu}
                text={row.cpu !== undefined ? f.millicores(row.cpu) : undefined}
                request={requests.cpu}
                limit={limits.cpu}
                label={`${t("resources.cpu")} ${row.pod.name}`}
              />
            </td>
            <td className="px-2 py-2">
              <Cell
                value={row.memory}
                text={row.memory !== undefined ? f.memory(row.memory) : undefined}
                request={requests.memory}
                limit={limits.memory}
                label={`${t("resources.memory")} ${row.pod.name}`}
              />
            </td>
            <td className="px-2 py-2 pr-4">
              <span className="flex flex-wrap justify-end gap-1">
                {notes.map((note) => (
                  <NotePill key={note.kind} note={note} />
                ))}
              </span>
            </td>
          </tr>
        ))}
      </tbody>
    </table>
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
        {text ?? <span className="text-muted-foreground">—</span>}
      </span>
      <span className="min-w-0 flex-1 max-sm:hidden">
        <UsageBar used={value} request={request} limit={limit} label={label} size="sm" />
      </span>
    </span>
  )
}

function NotePill({ note }: { note: Note }) {
  const { t, locale } = useI18n()
  const pill = (tone: "warn" | "fail" | "plain", word: string, hint: ReactNode) => (
    <Tooltip content={hint}>
      <span
        tabIndex={0}
        className={cn(
          "rounded px-1.5 py-px font-medium whitespace-nowrap hit-area",
          tone === "warn" && "bg-warn-soft text-warn-strong",
          tone === "fail" && "bg-fail-soft text-fail-strong",
          tone === "plain" && "bg-muted text-muted-foreground",
        )}
      >
        {word}
      </span>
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

export function TemplateLine({
  requests,
  limits,
  replicas,
}: {
  requests: Amount
  limits: Amount
  replicas: number
}) {
  const t = useT()
  const f = useFormat()
  const cell = (value: number | undefined, fmt: (v: number) => string) =>
    value !== undefined ? fmt(value) : "—"
  return (
    <p className="type-meta text-secondary tabular-nums">
      {t(
        "usage.perPodTemplate",
        replicas,
        `${cell(requests.cpu, f.millicores)} / ${cell(limits.cpu, f.millicores)}`,
        `${cell(requests.memory, f.memory)} / ${cell(limits.memory, f.memory)}`,
      )}
    </p>
  )
}
