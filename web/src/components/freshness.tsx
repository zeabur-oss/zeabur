import { useQuery } from "@tanstack/react-query"
import { useState } from "react"
import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"

import { isUnreachable } from "@/api/client"
import { clusterQuery } from "@/api/queries/cluster"
import { refreshProject } from "@/api/query-client"
import { refetchStale, useStaleSince } from "@/api/stale"
import { StatusDot } from "@/components/status"
import { Button } from "@zeabur-oss/design-system/components/button"
import { MenuItem } from "@zeabur-oss/design-system/components/menu"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { useI18n, useT } from "@/i18n"
import { formatTime, updatedWords } from "@/lib/format"
import { useNow } from "@/lib/page-visible"
import { usePlace } from "@/lib/place"
import { cn } from "@/lib/utils"

/** The time of a value that could not be read again. */
export function useAsOf() {
  const { t, locale, timeZone } = useI18n()
  const clock = new Intl.DateTimeFormat(locale, {
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
    timeZone,
  })
  return (since: number) => t("numbers.asOf", clock.format(since))
}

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

/** When the page last heard from the cluster, and a button that asks again. */
export function Freshness({ project, updatedAt }: { project: string; updatedAt: number }) {
  if (!updatedAt) return null
  return (
    <span className="flex items-center gap-1 type-meta text-muted-foreground">
      <UpdatedAt at={updatedAt} />
      <RefreshButton refresh={() => refreshProject(project, { logs: false })} />
    </span>
  )
}

/** Below the page's header bar while something on the page could not be read again: the page keeps
 * what it read before. The first read of a part says for itself why it failed (`isUnread`). */
export function StaleNotice() {
  const t = useT()
  const asOf = useAsOf()
  const since = useStaleSince()
  // Home and the cluster pages name the cluster that does not answer in their own banner.
  const { route } = usePlace()
  const cluster = route.startsWith("/cluster")
  const bannered = route === "/" || cluster
  const down = isUnreachable(useQuery(clusterQuery).error)
  const shown = since > 0 && !(bannered && down)
  return (
    <div role="status">
      {shown ? (
        <div className="flex flex-wrap items-center gap-x-2 border-b border-main px-4 py-1.5 type-meta text-secondary md:px-6">
          <StatusDot health="warn" />
          <span className="text-main">{t("freshness.failed")}</span>
          {cluster ? (
            <time dateTime={new Date(since).toISOString()}>{asOf(since)}</time>
          ) : (
            <UpdatedAt at={since} />
          )}
          <RefreshButton refresh={refetchStale} />
        </div>
      ) : null}
    </div>
  )
}

function RefreshButton({ refresh: ask }: { refresh: () => Promise<void> }) {
  const t = useT()
  const [refreshing, setRefreshing] = useState(false)
  const refresh = async () => {
    setRefreshing(true)
    const started = Date.now()
    try {
      await ask()
    } finally {
      const left = spinAtLeast - (Date.now() - started)
      if (left > 0) await new Promise((resolve) => window.setTimeout(resolve, left))
      setRefreshing(false)
    }
  }
  return (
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
