import type { UseInfiniteQueryResult } from "@tanstack/react-query"
import type { ReactNode } from "react"

import type { Listed } from "@/api/file-pages"
import type { At, FileSource } from "@/components/files/source"
import { useSize } from "@/components/files/uploads"
import { useI18n, useT } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { join } from "@/lib/paths"
import { Button } from "@zeabur-oss/design-system/components/button"

export function StatusLine({ children, count }: { children: ReactNode; count?: ReactNode }) {
  return (
    <div className="flex min-h-9 flex-wrap items-center gap-x-4 gap-y-0.5 border-t border-main px-4 py-2 text-xs text-secondary">
      <span className="min-w-0 flex-1 basis-40">{children}</span>
      <output className="shrink-0 tabular-nums">{count}</output>
    </div>
  )
}

interface Read {
  list: Pick<UseInfiniteQueryResult, "hasNextPage" | "isFetchingNextPage" | "fetchNextPage">
  searching: boolean
  pending: boolean
  error: unknown
  total?: number
  cut: boolean
  partly: boolean
}

/** The line under the files: what is under way, what is left to read, or what becomes of a change
 * here; and how many files these are. */
export function Status({
  source,
  at: { folder, file },
  entry,
  chosen,
  shown,
  read,
  busy,
}: {
  source: FileSource
  at: At
  /** The open file, where its folder lists it. */
  entry?: Listed
  chosen: Listed[]
  shown: number
  read: Read
  busy?: string
}) {
  const t = useT()
  const more = file === undefined && read.list.hasNextPage && (!read.searching || read.partly)
  const said = (): ReactNode => {
    if (busy) return busy
    if (more)
      return (
        <span className="flex flex-wrap items-center gap-x-2">
          {t(read.searching ? "files.searchedLoaded" : "files.moreHere")}
          <Button
            variant="ghost"
            size="xs"
            disabled={read.list.isFetchingNextPage}
            onClick={() => void read.list.fetchNextPage()}
          >
            {t("files.loadMore")}
          </Button>
        </span>
      )
    if (file === undefined && read.cut) return t("files.foundFirst", shown)
    if (file === undefined && read.total !== undefined) return t("files.firstOf", shown, read.total)
    const [only] = chosen
    return source.note(
      file !== undefined ? join(folder, file) : chosen.length === 1 && only ? only.path : folder,
    )
  }
  return (
    <StatusLine
      count={
        file !== undefined ? (
          <About entry={entry} />
        ) : read.pending || read.error ? undefined : (
          <Count chosen={chosen} shown={shown} loaded={more && !read.searching} />
        )
      }
    >
      {said()}
    </StatusLine>
  )
}

function About({ entry }: { entry?: Listed }) {
  const t = useT()
  const { locale } = useI18n()
  const size = useSize()
  if (!entry) return null
  return t(
    "files.about",
    [
      entry.size === undefined ? undefined : size(entry.size),
      entry.modified && formatAgo(entry.modified, locale),
    ].filter((part) => part !== undefined),
  )
}

function Count({ chosen, shown, loaded }: { chosen: Listed[]; shown: number; loaded: boolean }) {
  const t = useT()
  const size = useSize()
  if (chosen.length === 0) return t(loaded ? "files.loaded" : "files.items", shown)
  const bytes = chosen.reduce((sum, e) => sum + (e.size ?? 0), 0)
  const whole = chosen.every((e) => !e.folder && e.size !== undefined)
  return whole
    ? t("files.selectedSize", chosen.length, size(bytes))
    : t("files.selected", chosen.length)
}
