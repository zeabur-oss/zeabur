import { useState } from "react"

import { parentOf } from "@/api/paths"
import { idOf } from "@/components/files/entries"
import type { At } from "@/components/files/source"
import type { Placed } from "@/components/files/use-writes"

/** What is chosen and typed in the folder on screen; another folder starts afresh. */
interface State {
  folder: string
  /** Ids (`idOf`), the one the keyboard is at last. */
  selected: string[]
  /** Where a selection with Shift starts. */
  anchor?: string
  /** The search; absent while it is closed. */
  find?: string
  /** The id of the entry whose name is being typed. */
  naming?: string
  /** What is made once its name is typed. */
  draft?: Placed
  /** What was put here, which the pages read so far may not hold. */
  made: Placed[]
}

const blank = (folder: string): State => ({ folder, selected: [], made: [] })

const without = (made: Placed[], entries: Placed[]) =>
  made.filter((m) => !entries.some((e) => idOf(e) === idOf(m)))

export function usePane(folder: string) {
  const [pane, setPane] = useState(() => blank(folder))
  // Kept while its folder is on the way.
  const [arriving, setArriving] = useState<State>()
  if (pane.folder !== folder) {
    setPane(arriving?.folder === folder ? arriving : blank(folder))
    setArriving(undefined)
  }
  const set = (change: Partial<State>) =>
    setPane((now) => (now.folder === folder ? { ...now, ...change } : now))
  return {
    ...pane,
    set,
    /** Changes the pane of `other`, now or once it is on screen. */
    setIn: (other: string, change: Partial<State>) =>
      other === folder ? set(change) : setArriving({ ...blank(other), ...change }),
    /** Selects what was put in the folder, while it is on screen. */
    placed: (into: string, entries: Placed[]) =>
      setPane((now) =>
        now.folder === into
          ? {
              ...now,
              selected: entries.map(idOf),
              made: [...without(now.made, entries), ...entries],
            }
          : now,
      ),
    /** Forgets an entry that is no longer at its path; `to` is where it was moved. */
    gone: (entry: Placed, to?: string) =>
      setPane((now) => {
        const there = to && parentOf(to) === now.folder ? [{ path: to, folder: entry.folder }] : []
        return { ...now, made: [...without(now.made, [entry, ...there]), ...there] }
      }),
    clear: () => set({ selected: [], anchor: undefined }),
  }
}

export type Pane = ReturnType<typeof usePane>

export const sameAt = (a: At | undefined, b: At) => a?.folder === b.folder && a.file === b.file

/** The places visited, read from the address as it changes, so that the browser's own Back moves
 * along them too. */
export function useTrail(at: At) {
  const [{ places, here }, setTrail] = useState({ places: [at], here: 0 })
  // On its way here, which is a step ahead even when the place before was the same.
  const [next, setNext] = useState<At>()
  if (!sameAt(places[here], at)) {
    const ahead = sameAt(next, at)
    setNext(undefined)
    if (!ahead && sameAt(places[here - 1], at)) setTrail({ places, here: here - 1 })
    else if (!ahead && sameAt(places[here + 1], at)) setTrail({ places, here: here + 1 })
    else setTrail({ places: [...places.slice(0, here + 1), at], here: here + 1 })
  }
  return { back: places[here - 1], forward: places[here + 1], visit: setNext }
}
