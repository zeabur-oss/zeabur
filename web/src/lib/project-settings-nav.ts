import { store } from "@/lib/stores"
import type { ProjectPart } from "@/model/project"

// The mounted page owns the list, including sections that arrive after the initial load.
export const settingsNav = store<{ parts: ProjectPart[]; current?: ProjectPart }>({ parts: [] })

export function watchSettings(container: HTMLElement, parts: ProjectPart[]) {
  const main = container.closest("main")
  if (!main) return
  const sections = parts.map((id) => ({ id, node: document.getElementById(id) }))
  function update() {
    if (!main) return
    const top = main.getBoundingClientRect().top
    const atEnd = main.scrollTop > 0 && main.scrollTop + main.clientHeight >= main.scrollHeight - 1
    // Several short sections can share the last scroll position. Prefer the requested one.
    const current = atEnd
      ? (sections.find(
          ({ id, node }) =>
            location.hash === "#" + id && node && node.getBoundingClientRect().top >= top - 1,
        )?.id ?? parts.at(-1))
      : (sections.findLast(({ node }) => node && node.getBoundingClientRect().top <= top + 32)
          ?.id ?? parts[0])
    const previous = settingsNav.get()
    if (previous.parts !== parts || previous.current !== current)
      settingsNav.set({ parts, current })
  }
  const observer = new ResizeObserver(update)
  observer.observe(main)
  observer.observe(container)
  main.addEventListener("scroll", update)
  window.addEventListener("hashchange", update)
  update()
  return () => {
    observer.disconnect()
    main.removeEventListener("scroll", update)
    window.removeEventListener("hashchange", update)
    settingsNav.set({ parts: [] })
  }
}
