import { useInfiniteQuery, useQuery, type UseInfiniteQueryResult } from "@tanstack/react-query"
import { useDeferredValue } from "react"

import { unreadWhy, shownData } from "@/api/client"
import { nothingFound, type Listed } from "@/api/file-pages"
import { nameOf } from "@/api/paths"
import { idOf } from "@/components/files/entries"
import type { FileSource } from "@/components/files/source"
import type { Placed } from "@/components/files/use-writes"

interface Shown {
  find?: string
  /** Put here by hand; the pages read so far may leave it out. */
  made: Placed[]
  /** Being named, and not made yet. */
  draft?: Placed
}

export interface Read {
  list: Pick<UseInfiniteQueryResult, "hasNextPage" | "isFetchingNextPage" | "fetchNextPage">
  entries: Listed[]
  pending: boolean
  error: unknown
  searching: boolean
  /** The folder's size when only its first entries are read. */
  total?: number
  /** The search stopped early. */
  cut?: boolean
  /** Only the pages read so far are searched. */
  partly?: boolean
}

const asListed = (e: Placed): Listed => ({ ...e, name: nameOf(e.path), opens: true })

/** The folder's entries, and the search of them or of what is below the folder. */
export function useEntries(source: FileSource, folder: string, { find, made, draft }: Shown): Read {
  const text = useDeferredValue(find?.trim() ?? "")
  const list = useInfiniteQuery(source.list(folder))
  const below = useQuery({
    ...(source.find && text ? source.find(folder, text) : nothingFound),
    enabled: source.find !== undefined && text !== "",
  })
  const pages = shownData(list)?.pages ?? []
  const read = pages.flatMap((page) => page.items)
  const known = new Set(read.map(idOf))
  const total = pages.at(-1)?.total
  const partial = list.hasNextPage || total !== undefined
  const added = [...(partial ? made : []), ...(draft ? [draft] : [])]
  const here = [...read, ...added.filter((e) => !known.has(idOf(e))).map(asListed)]
  const whole = { list, entries: here, pending: list.isPending, error: unreadWhy(list) }
  if (!text) return { ...whole, searching: false, total }
  if (source.find)
    return {
      list,
      entries: shownData(below)?.items ?? [],
      pending: below.isPending,
      error: unreadWhy(below),
      searching: true,
      cut: below.data?.more,
    }
  return {
    ...whole,
    entries: here.filter((e) => e.name.toLowerCase().includes(text.toLowerCase())),
    searching: true,
    partly: list.hasNextPage,
  }
}
