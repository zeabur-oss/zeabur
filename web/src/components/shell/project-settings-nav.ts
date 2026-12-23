import { watchParts } from "@/components/part-nav"
import { store } from "@/lib/stores"
import type { ProjectPart } from "@/model/project"

// The mounted page owns the list, including sections that arrive after the initial load.
export const settingsNav = store<{ parts: ProjectPart[]; current?: ProjectPart }>({ parts: [] })

export function watchSettings(container: HTMLElement, parts: ProjectPart[]) {
  const stop = watchParts(container, parts, (_, current) => {
    const previous = settingsNav.get()
    if (previous.parts !== parts || previous.current !== current)
      settingsNav.set({ parts, current })
  })
  return () => {
    stop?.()
    settingsNav.set({ parts: [] })
  }
}
