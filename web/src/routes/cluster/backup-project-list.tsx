// Every project, deleted ones too: the newest time it can be restored to, the data no backup
// holds, and Restore. A table, and on a narrow screen rows with the same facts.
import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"
import FolderIcon from "~icons/ph/folder-simple"

import type { Gate } from "@/components/gate"
import { ListRow } from "@/components/list-row"
import { StatusDot } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { formatDayTime } from "@/lib/format"
import { firstPoint, type ProjectRow } from "@/model/cluster-backup-page"
import type { Health } from "@/model/service"
import { Badge } from "@zeabur-oss/design-system/components/badge"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"
import {
  Table,
  TableBody,
  TableCell,
  TableContainer,
  TableHead,
  TableHeader,
  TableRow,
} from "@zeabur-oss/design-system/components/table"
import { toneDot } from "@zeabur-oss/design-system/variants/tone"

interface Props {
  rows: ProjectRow[]
  /** The cause above stops the backups of these. */
  stopped: boolean
  gate: Gate
  onRestore: (row: ProjectRow) => void
}

const health = (row: ProjectRow, stopped: boolean): Health => {
  if (row.deleted) return "idle"
  if (row.unread) return "idle"
  const failed = row.failed || row.failing.length > 0
  return stopped || failed || row.missing.length > 0 || !row.restorableTo ? "warn" : "ok"
}

function useWords(stopped: boolean) {
  const { t, locale } = useI18n()
  return {
    at(row: ProjectRow): string {
      if (row.restorableTo) return formatDayTime(row.restorableTo, locale)
      const partial = firstPoint(row.points)
      if (partial) return t("clusterBackups.table.partial", formatDayTime(partial.at, locale))
      return t(row.unread ? "clusterBackups.table.unread" : "clusterBackups.table.none")
    },
    missing(row: ProjectRow): string | undefined {
      if (row.missing.length > 0) return t("common.list", row.missing)
      return row.unread ? t("clusterBackups.table.unread") : undefined
    },
    failing(row: ProjectRow): string | undefined {
      if (row.failing.length > 0)
        return t("clusterBackups.table.failing", t("common.list", row.failing))
      // The cause above already says it when it stops the backups of every project.
      return row.failed && !stopped ? t("clusterBackups.table.failed") : undefined
    },
  }
}

function Name({ row, icon }: { row: ProjectRow; icon?: boolean }) {
  const t = useT()
  return (
    <span className="flex min-w-0 items-center gap-3 font-medium text-main">
      {icon ? <FolderIcon aria-hidden="true" className="size-4 shrink-0 text-secondary" /> : null}
      {row.deleted ? (
        <>
          <span className="min-w-0 truncate" translate="no">
            {row.project}
          </span>
          <Badge size="sm" variant="idle">
            {t("clusterBackups.table.deleted")}
          </Badge>
        </>
      ) : (
        <Link
          to="/projects/$project"
          params={{ project: row.project }}
          className="min-w-0 truncate hover:underline"
          translate="no"
        >
          {row.project}
        </Link>
      )}
    </span>
  )
}

function Restore({
  row,
  gate,
  onRestore,
}: Pick<Props, "gate" | "onRestore"> & { row: ProjectRow }) {
  const t = useT()
  if (!gate.open || row.points.length === 0) return null
  return (
    <Button
      variant="ghost"
      size="sm"
      aria-label={t("restore.title", row.project)}
      onClick={() => onRestore(row)}
    >
      {t("restore.action")}
    </Button>
  )
}

export function ProjectList({
  rows,
  stopped,
  gate,
  onRestore,
  children,
}: Props & { children?: ReactNode }) {
  const t = useT()
  const words = useWords(stopped)
  return (
    <section aria-label={t("clusterBackups.table.title")} className="flex flex-col gap-3">
      <SectionHeader title={t("clusterBackups.table.title")} />
      {rows.length === 0 ? (
        <p className="type-meta text-secondary">{t("clusterBackups.table.empty")}</p>
      ) : (
        <>
          <TableContainer className="max-lg:hidden">
            <Table variant="ruled">
              <TableHeader>
                <TableRow>
                  <TableHead>{t("clusterBackups.table.name")}</TableHead>
                  <TableHead>{t("clusterBackups.table.restorableTo")}</TableHead>
                  <TableHead>{t("clusterBackups.table.missing")}</TableHead>
                  <TableHead>
                    <span className="sr-only">{t("clusterBackups.table.actions")}</span>
                  </TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {rows.map((row) => (
                  <TableRow key={row.project}>
                    <TableCell>
                      <Name row={row} icon />
                    </TableCell>
                    <TableCell>
                      <span className="flex items-center gap-2 text-main">
                        <StatusDot health={health(row, stopped)} className="shrink-0" />
                        <span className="flex flex-col">
                          {words.at(row)}
                          <span className="type-meta text-warn-strong">{words.failing(row)}</span>
                        </span>
                      </span>
                    </TableCell>
                    <TableCell>
                      <span className="text-secondary">{words.missing(row) ?? "—"}</span>
                    </TableCell>
                    <TableCell className="text-right">
                      <Restore row={row} gate={gate} onRestore={onRestore} />
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </TableContainer>
          <Card variant="list" className="lg:hidden">
            <ul className="flex flex-col divide-y divide-main">
              {rows.map((row) => (
                <ListRow
                  key={row.project}
                  tone={health(row, stopped) as keyof typeof toneDot}
                  title={<Name row={row} />}
                  sub={
                    <span className="flex flex-col">
                      <span>
                        {row.restorableTo
                          ? t("clusterBackups.table.canRestoreTo", words.at(row))
                          : words.at(row)}
                      </span>
                      {row.missing.length > 0 ? (
                        <span>{t("clusterBackups.table.without", words.missing(row) ?? "")}</span>
                      ) : null}
                      {row.unread && (row.restorableTo || row.points.length > 0) ? (
                        <span>{t("clusterBackups.table.coverageUnknown")}</span>
                      ) : null}
                      <span className="text-warn-strong">{words.failing(row)}</span>
                    </span>
                  }
                >
                  <Restore row={row} gate={gate} onRestore={onRestore} />
                </ListRow>
              ))}
            </ul>
          </Card>
        </>
      )}
      {children}
    </section>
  )
}
