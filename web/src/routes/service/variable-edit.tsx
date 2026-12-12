import type { ReactNode } from "react"
import ArrowCounterClockwiseIcon from "~icons/ph/arrow-counter-clockwise"

import { Button } from "@zeabur-oss/design-system/components/button"
import { Input } from "@zeabur-oss/design-system/components/input"
import { useT } from "@/i18n"
import { cn } from "@/lib/utils"
import { rowState, type EnvRow } from "@/model/env-edit"

/** A row's value, to edit. A row that reads a key shows the key's value, dots for a Secret's
 * until shown, and names the key below with a link to edit it there. */
export function ValueCell({
  row,
  label,
  known,
  move,
  source,
  reveal,
  onChange,
}: {
  row: EnvRow
  label: string
  known?: string
  move: ReactNode
  source: ReactNode
  reveal: ReactNode
  onChange: (row: EnvRow) => void
}) {
  const t = useT()
  const readOnly = row.from !== undefined && !row.moved
  return (
    <span className="col-span-2 -ml-2.25 flex min-w-0 flex-col gap-0.5 sm:col-span-1">
      <span className="flex min-h-8 min-w-0 items-center gap-1">
        {readOnly ? (
          <span className="min-w-0 flex-1 truncate pl-2.25 font-mono text-xs" translate="no">
            {known ?? "••••••••"}
          </span>
        ) : (
          <Input
            size="sm"
            mono
            className="min-w-0 flex-1"
            aria-label={t("vars.valueOf", label || t("vars.name"))}
            value={row.value}
            onChange={(event) => onChange({ ...row, value: event.target.value })}
          />
        )}
        {readOnly && known === undefined ? reveal : null}
        {move}
      </span>
      {source ? <span className="flex min-w-0 pl-1">{source}</span> : null}
    </span>
  )
}

export function DotenvHint({ rows }: { rows: readonly EnvRow[] }) {
  const t = useT()
  return (
    <p className="text-xs text-secondary">
      {t("vars.dotenvHint")}
      {rows.some((r) => r.from) ? ` ${t("vars.dotenvRefs")}` : null}
    </p>
  )
}

export function RemovedRow({ row, onUndo }: { row: EnvRow; onUndo: () => void }) {
  const t = useT()
  return (
    <li className="grid grid-cols-2 items-center gap-x-4 gap-y-1 py-2 sm:grid-cols-variable-edit">
      <span
        className="col-span-2 truncate font-mono text-xs text-tertiary line-through sm:col-span-1"
        translate="no"
      >
        {row.was?.name}
      </span>
      <span
        className="col-span-2 truncate font-mono text-xs text-tertiary line-through sm:col-span-1"
        translate="no"
      >
        {row.was?.from?.kind === "Secret" ? "••••••••" : row.was?.value}
      </span>
      <span className="type-meta text-fail-strong">{t("vars.state.removed")}</span>
      <Button
        variant="ghost"
        size="xs"
        className="justify-self-end sm:justify-self-auto"
        onClick={onUndo}
      >
        <ArrowCounterClockwiseIcon aria-hidden="true" data-icon="inline-start" />
        {t("vars.undo")}
      </Button>
    </li>
  )
}

/** Whether a row is added or changed. */
export function StateMark({ row }: { row: EnvRow }) {
  const t = useT()
  const state = rowState(row)
  return (
    <span
      className={cn(
        "self-center type-meta sm:self-start sm:pt-1",
        state === "added" ? "text-ok-strong" : state === "changed" ? "text-warn-strong" : "",
      )}
    >
      {state === "added" && (row.name || row.value)
        ? t("vars.state.added")
        : state === "changed"
          ? t("vars.state.changed")
          : null}
    </span>
  )
}
