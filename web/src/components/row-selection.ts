const elsewhere = "input, textarea, [contenteditable=true], [role=dialog], [role=menu]"

export const inside = (target: EventTarget, places: string) =>
  target instanceof Element && target.closest(places) !== null

export const editing = (target: EventTarget) => inside(target, elsewhere)

export function rangeOf(ids: string[], anchor: string | undefined, id: string) {
  const start = anchor === undefined ? -1 : ids.indexOf(anchor)
  const end = ids.indexOf(id)
  if (start < 0 || end < 0) return [id]
  return [
    ...ids.slice(Math.min(start, end), Math.max(start, end) + 1).filter((key) => key !== id),
    id,
  ]
}

export const toggled = (selected: string[], id: string) =>
  selected.includes(id) ? selected.filter((s) => s !== id) : [...selected, id]
