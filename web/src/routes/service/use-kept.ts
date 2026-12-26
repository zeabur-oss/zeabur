import { useState } from "react"

/** What an answer holds, as long as a later one can't be read: then `since` is its time.
 * `ok` tells whether an answer could be read. */
export function useKept<T>(
  { data, isError, dataUpdatedAt }: { data?: T; isError: boolean; dataUpdatedAt: number },
  ok: (data: T) => boolean = () => true,
): { data?: T; since?: number } {
  const [kept, setKept] = useState<{ data: T; at: number }>()
  const read = data !== undefined && ok(data)
  if (read && kept?.data !== data) setKept({ data, at: dataUpdatedAt })
  if (read) return { data, since: isError ? dataUpdatedAt : undefined }
  return kept ? { data: kept.data, since: kept.at } : {}
}
