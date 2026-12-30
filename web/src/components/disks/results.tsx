import type { ReactNode } from "react"
import HardDriveIcon from "~icons/ph/hard-drive"

import { EmptyPage, NothingFound } from "@/components/empty-page"
import { useT } from "@/i18n"

/** The list, or why there is none: no disk at all, or none that matches. */
export function DiskResults({
  total,
  found,
  complete,
  none,
  query,
  onClear,
  children,
}: {
  total: number
  found: number
  /** A list that misses some is not said to be empty. */
  complete: boolean
  /** What to say where there is no disk at all. */
  none: { title: string; text?: string }
  /** What was searched for. */
  query?: string
  onClear: () => void
  children: ReactNode
}) {
  const t = useT()
  if (total === 0) return complete ? <EmptyPage icon={HardDriveIcon} {...none} /> : null
  if (found === 0) return <NothingFound title={t("data.noMatch")} query={query} onClear={onClear} />
  return children
}
