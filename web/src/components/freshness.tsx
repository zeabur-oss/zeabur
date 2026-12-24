import { useState } from "react"
import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"

import { refreshProject } from "@/api/queries"
import { StatusDot } from "@/components/status"
import { Button } from "@zeabur-oss/design-system/components/button"
import { MenuItem } from "@zeabur-oss/design-system/components/menu"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { useI18n, useT } from "@/i18n"
import { formatTime, updatedWords } from "@/lib/format"
import { useNow } from "@/lib/page-visible"
import { cn } from "@/lib/utils"

const spinAtLeast = 400

/** "Updated 3m ago", kept current, with the exact time in its tooltip. */
export function UpdatedAt({ at }: { at: number }) {
  const t = useT()
  const { locale } = useI18n()
  const now = useNow(15_000)
  const iso = new Date(at).toISOString()
  return (
    <Tooltip content={formatTime(iso, locale)}>
      <time dateTime={iso} className="whitespace-nowrap">
        {updatedWords(t, at, Math.max(now, at))}
      </time>
    </Tooltip>
  )
}

/**
 * When the page last heard from the cluster, and a button that asks again. A failed refresh says
 * so instead of looking current, and the button stays to try again.
 */
export function Freshness({
  project,
  updatedAt,
  failed,
}: {
  project: string
  updatedAt: number
  failed: boolean
}) {
  const t = useT()
  const [refreshing, setRefreshing] = useState(false)
  if (!updatedAt) return null
  const refresh = async () => {
    setRefreshing(true)
    const started = Date.now()
    try {
      await refreshProject(project, { logs: false })
    } finally {
      const left = spinAtLeast - (Date.now() - started)
      if (left > 0) await new Promise((resolve) => window.setTimeout(resolve, left))
      setRefreshing(false)
    }
  }
  return (
    <span role="status" className="flex items-center gap-1 type-meta text-muted-foreground">
      {failed ? (
        <span className="flex items-center gap-1.5 text-warn-strong">
          <StatusDot health="warn" />
          {t("freshness.failed")}
        </span>
      ) : null}
      <UpdatedAt at={updatedAt} />
      <Tooltip content={t("freshness.refresh")}>
        <Button
          variant="ghost"
          size="icon-xs"
          onClick={() => void refresh()}
          disabled={refreshing}
          aria-busy={refreshing}
          aria-label={t("freshness.refresh")}
        >
          <ArrowClockwiseIcon
            aria-hidden="true"
            className={cn(refreshing && "motion-safe:animate-spin motion-reduce:animate-pulse")}
          />
        </Button>
      </Tooltip>
    </span>
  )
}

/** "Refresh" in a page's ⋯ menu, with when the page last heard from the cluster. The menu stays open,
 * so the new time shows. */
export function RefreshItem({ project, updatedAt }: { project: string; updatedAt: number }) {
  const t = useT()
  return (
    <MenuItem closeOnClick={false} onClick={() => void refreshProject(project, { logs: false })}>
      <ArrowClockwiseIcon aria-hidden="true" />
      {t("freshness.refresh")}
      {updatedAt ? (
        <span className="ml-auto pl-4 type-meta text-tertiary">
          <UpdatedAt at={updatedAt} />
        </span>
      ) : null}
    </MenuItem>
  )
}
