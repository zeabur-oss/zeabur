import type { ComponentType, ReactNode, SVGProps } from "react"
import { Button } from "@zeabur-oss/design-system/components/button"
import ArchiveIcon from "~icons/ph/archive"
import ClockIcon from "~icons/ph/clock-counter-clockwise"
import PlugsIcon from "~icons/ph/plugs"
import TrashIcon from "~icons/ph/trash"

import type { Schemas } from "@/api/client"
import type { PlanAsk } from "@/components/plan/planner"
import { useI18n, useT, type Translate } from "@/i18n"
import { formatDayTime } from "@/lib/format"

const icons = { gone: TrashIcon, affected: PlugsIcon, kept: ArchiveIcon } as const

/** The newest backup of a disk or a database. One that did not read is never "no backup". */
export function backupText(t: Translate, locale: string, last: Schemas.LastBackup): string {
  switch (last.type) {
    case "restorable":
      return t("deletionRow.lastBackup", formatDayTime(last.at, locale))
    case "finished":
      return t("deletionRow.lastRun", formatDayTime(last.at, locale))
    case "none":
      return t("deletionRow.noBackup")
    case "unread":
      return t("deletionRow.backupUnread")
  }
}

/** What a deletion takes, who it affects, what stays, and the backups of the data that goes. */
export function DeletionRows({
  rows,
  data = [],
  first,
}: {
  rows: { row: keyof typeof icons; said: ReactNode }[]
  data?: Schemas.DataFacts[]
  /** What to do before, such as a backup. */
  first?: PlanAsk["first"]
}) {
  const t = useT()
  const { locale } = useI18n()
  // A disk of a database is backed up with it, so its row would say nothing.
  const backed = data.flatMap(({ lastBackup, ...rest }) =>
    lastBackup ? [{ ...rest, lastBackup }] : [],
  )
  if (rows.length + backed.length === 0) return null
  return (
    <dl className="flex flex-col divide-y divide-main">
      {rows.map(({ row, said }) => (
        <Row key={row} icon={icons[row]} label={t(`deletionRow.${row}`)}>
          {said}
        </Row>
      ))}
      {backed.map(({ object, size, lastBackup }) => (
        <Row
          key={`${object.kind}/${object.name}`}
          icon={ClockIcon}
          label={t("deletionRow.backup")}
          action={
            first ? (
              <Button variant="outline" size="xs" onClick={first.onClick}>
                {first.label}
              </Button>
            ) : null
          }
        >
          <span
            className={
              lastBackup.type === "none" || lastBackup.type === "unread"
                ? "text-warn-strong"
                : undefined
            }
          >
            {backupText(t, locale, lastBackup)}
          </span>
          <span className="block text-secondary" translate="no">
            {[backed.length > 1 ? object.name : undefined, size]
              .filter(Boolean)
              .join(t("common.sep"))}
          </span>
        </Row>
      ))}
    </dl>
  )
}

function Row({
  icon: Icon,
  label,
  action,
  children,
}: {
  icon: ComponentType<SVGProps<SVGSVGElement>>
  label: string
  action?: ReactNode
  children: ReactNode
}) {
  return (
    <div className="flex items-start gap-3 py-2.5 text-sm first:pt-0 last:pb-0">
      <dt className="flex w-24 shrink-0 items-center gap-2 text-secondary">
        <Icon aria-hidden="true" className="size-4 shrink-0" />
        {label}
      </dt>
      <dd className="min-w-0 flex-1 wrap-anywhere">{children}</dd>
      {action}
    </div>
  )
}
