import type { MouseEvent } from "react"

import type { Listed } from "@/api/file-pages"
import { idOf } from "@/components/files/entries"
import type { Pane } from "@/components/files/use-pane"

/** Which rows are chosen, with the pointer or the keyboard. */
export function useSelection(pane: Pane, rows: Listed[], rowId: (index: number) => string) {
  const { selected, anchor, set } = pane

  const goTo = (index: number, extend = false) => {
    const row = rows[index]
    if (!row) return
    if (extend) {
      const start = rows.findIndex((r) => idOf(r) === anchor)
      const ends = start < 0 ? [index, index] : [start, index].toSorted((a, b) => a - b)
      const range = rows.slice(ends[0], (ends[1] ?? index) + 1).map(idOf)
      set({ selected: [...range.filter((id) => id !== idOf(row)), idOf(row)] })
    } else set({ selected: [idOf(row)], anchor: idOf(row) })
    document.getElementById(rowId(index))?.scrollIntoView({ block: "nearest" })
  }

  const toggle = (entry: Listed) => {
    const id = idOf(entry)
    set({
      anchor: id,
      selected: selected.includes(id) ? selected.filter((s) => s !== id) : [...selected, id],
    })
  }

  return {
    chosen: rows.filter((r) => selected.includes(idOf(r))),
    /** The row the keyboard is at; -1 when none is. */
    cursor: rows.findIndex((r) => idOf(r) === selected.at(-1)),
    goTo,
    choose: (entry: Listed, event: MouseEvent) => {
      if (event.metaKey || event.ctrlKey) toggle(entry)
      else goTo(rows.indexOf(entry), event.shiftKey)
    },
    all: () => set({ selected: rows.map(idOf) }),
  }
}
