import type { MouseEvent } from "react"

import type { Listed } from "@/api/file-pages"
import type { Pane } from "@/components/files/use-pane"

/** Which rows are chosen, with the pointer or the keyboard. */
export function useSelection(pane: Pane, rows: Listed[], rowId: (index: number) => string) {
  const { selected, anchor, set } = pane

  const goTo = (index: number, extend = false) => {
    const row = rows[index]
    if (!row) return
    if (extend) {
      const start = rows.findIndex((r) => r.path === anchor)
      const ends = start < 0 ? [index, index] : [start, index].toSorted((a, b) => a - b)
      const range = rows.slice(ends[0], (ends[1] ?? index) + 1).map((r) => r.path)
      set({ selected: [...range.filter((p) => p !== row.path), row.path] })
    } else set({ selected: [row.path], anchor: row.path })
    document.getElementById(rowId(index))?.scrollIntoView({ block: "nearest" })
  }

  const toggle = ({ path }: Listed) =>
    set({
      anchor: path,
      selected: selected.includes(path) ? selected.filter((p) => p !== path) : [...selected, path],
    })

  return {
    chosen: rows.filter((r) => selected.includes(r.path)),
    /** The row the keyboard is at; -1 when none is. */
    cursor: rows.findIndex((r) => r.path === selected.at(-1)),
    goTo,
    choose: (entry: Listed, event: MouseEvent) => {
      if (event.metaKey || event.ctrlKey) toggle(entry)
      else goTo(rows.indexOf(entry), event.shiftKey)
    },
    all: () => set({ selected: rows.map((r) => r.path) }),
  }
}
