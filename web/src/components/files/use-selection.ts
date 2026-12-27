import type { MouseEvent } from "react"

import { rangeOf, toggled } from "@/components/row-selection"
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
      set({ selected: rangeOf(rows.map(idOf), anchor, idOf(row)) })
    } else set({ selected: [idOf(row)], anchor: idOf(row) })
    document.getElementById(rowId(index))?.scrollIntoView({ block: "nearest" })
  }

  const toggle = (entry: Listed) => {
    const id = idOf(entry)
    set({
      anchor: id,
      selected: toggled(selected, id),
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
