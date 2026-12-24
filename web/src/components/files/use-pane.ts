import { useState } from "react"

import type { At } from "@/components/files/source"
import type { Placed } from "@/components/files/use-writes"

/** What is chosen and typed in the folder on screen; another folder starts afresh. */
interface Pane {
  folder: string
  /** Paths, the one the keyboard is at last. */
  selected: string[]
  /** Where a selection with Shift starts. */
  anchor?: string
  /** The search; absent while it is closed. */
  find?: string
  /** The entry whose name is being typed. */
  naming?: string
  /** What was put here, which the pages read so far may not hold. */
  made: Placed[]
}

const blank = (folder: string): Pane => ({ folder, selected: [], made: [] })

export function usePane(folder: string) {
  const [pane, setPane] = useState(() => blank(folder))
  // Kept while its folder is on the way.
  const [arriving, setArriving] = useState<Pane>()
  if (pane.folder !== folder) {
    setPane(arriving?.folder === folder ? arriving : blank(folder))
    setArriving(undefined)
  }
  const set = (change: Partial<Pane>) =>
    setPane((now) => (now.folder === folder ? { ...now, ...change } : now))
  return {
    ...pane,
    set,
    /** Changes the pane of `other`, now or once it is on screen. */
    setIn: (other: string, change: Partial<Pane>) =>
      other === folder ? set(change) : setArriving({ ...blank(other), ...change }),
    /** Selects what was put in the folder. */
    placed: (entries: Placed[]) =>
      setPane((now) =>
        now.folder === folder
          ? { ...now, selected: entries.map((e) => e.path), made: [...now.made, ...entries] }
          : now,
      ),
    clear: () => set({ selected: [], anchor: undefined }),
  }
}

const same = (a: At | undefined, b: At) => a?.folder === b.folder && a.file === b.file

/** The places visited, read from the address as it changes, so that the browser's own Back moves
 * along them too. */
export function useTrail(at: At) {
  const [trail, setTrail] = useState({ places: [at], here: 0 })
  const { places, here } = trail
  if (!same(places[here], at)) {
    if (same(places[here - 1], at)) setTrail({ places, here: here - 1 })
    else if (same(places[here + 1], at)) setTrail({ places, here: here + 1 })
    else setTrail({ places: [...places.slice(0, here + 1), at], here: here + 1 })
  }
  return { back: places[here - 1], forward: places[here + 1] }
}
