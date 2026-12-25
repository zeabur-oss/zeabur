import type { ReactNode } from "react"

import type { Listed } from "@/api/file-pages"
import type { At, FileSource } from "@/components/files/source"
import { useSize } from "@/components/files/uploads"
import type { Read } from "@/components/files/use-entries"
import { useI18n, useT } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { join } from "@/api/paths"
import { Button } from "@zeabur-oss/design-system/components/button"

function StatusLine({ children, count }: { children: ReactNode; count?: ReactNode }) {
  return (
    <div className="flex min-h-9 flex-wrap items-center gap-x-4 gap-y-0.5 border-t border-main px-4 py-2 text-xs text-secondary">
      <span className="min-w-0 flex-1 basis-40">{children}</span>
      <output className="shrink-0 tabular-nums">{count}</output>
    </div>
  )
}

/** What is left to read of the folder or the search. */
function Unread({ read, shown }: { read: Read; shown: number }) {
  const t = useT()
  const { list } = read
  if (read.cut) return t("files.foundFirst", shown)
  if (read.total !== undefined) return t("files.firstOf", shown, read.total)
  return (
    <span className="flex flex-wrap items-center gap-x-2">
      {t(read.searching ? "files.searchedLoaded" : "files.moreHere")}
      <Button
        variant="ghost"
        size="xs"
        disabled={list.isFetchingNextPage}
        onClick={() => void list.fetchNextPage()}
      >
        {t("files.loadMore")}
      </Button>
    </span>
  )
}

/** Whether something is left to read, which the line says. */
const unread = (read: Read) =>
  read.cut === true ||
  read.total !== undefined ||
  (read.searching ? read.partly === true : read.list.hasNextPage)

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
  const path = file === undefined ? folder : join(folder, file)
  const about = chosen.length === 1 ? (chosen[0]?.path ?? path) : path
  if (file !== undefined)
    return <StatusLine count={<About entry={entry} />}>{busy ?? source.note(path)}</StatusLine>
  return (
    <StatusLine
      count={
        read.pending || read.error ? undefined : <Count chosen={chosen} shown={shown} read={read} />
      }
    >
      {busy ?? (unread(read) ? <Unread read={read} shown={shown} /> : source.note(about))}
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

function Count({ chosen, shown, read }: { chosen: Listed[]; shown: number; read: Read }) {
  const t = useT()
  const size = useSize()
  const loaded = !read.searching && read.list.hasNextPage
  if (chosen.length === 0) return t(loaded ? "files.loaded" : "files.items", shown)
  const bytes = chosen.reduce((sum, e) => sum + (e.size ?? 0), 0)
  const whole = chosen.every((e) => !e.folder && e.size !== undefined)
  return whole
    ? t("files.selectedSize", chosen.length, size(bytes))
    : t("files.selected", chosen.length)
}
