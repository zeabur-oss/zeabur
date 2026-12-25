import { useSyncExternalStore } from "react"
import * as z from "zod/mini"

export function store<T>(initial: T) {
  let value = initial
  const listeners = new Set<() => void>()
  const subscribe = (listener: () => void) => {
    listeners.add(listener)
    return () => {
      listeners.delete(listener)
    }
  }
  const get = () => value
  return {
    get,
    set: (next: T) => {
      value = next
      for (const listener of listeners) listener()
    },
    useValue: () => useSyncExternalStore(subscribe, get, get),
  }
}

function load(key: string): string | null {
  try {
    return window.localStorage.getItem(key)
  } catch {
    return null
  }
}

function save(key: string, value: string) {
  try {
    window.localStorage.setItem(key, value)
  } catch {
    // Storage unavailable: the choice lasts this visit.
  }
}

/** A store kept in `localStorage` as JSON; `initial` when nothing is saved or it does not parse. */
export function persisted<T>(key: string, schema: z.ZodMiniType<T>, initial: T) {
  const read = (): T => {
    try {
      const saved = load(key)
      if (saved === null) return initial
      const parsed = schema.safeParse(JSON.parse(saved))
      return parsed.success ? parsed.data : initial
    } catch {
      return initial
    }
  }
  const value = store(read())
  return {
    ...value,
    set: (next: T) => {
      value.set(next)
      save(key, JSON.stringify(next))
    },
  }
}

export const palette = store(false)
export const mobileNav = store(false)

/** `initial` until the person opens or closes it. */
export const remembered = (key: string, initial: boolean) => persisted(key, z.boolean(), initial)

export const projectsAsList = remembered("zeabur.projects.list", false)

/** The projects opened last in this browser, newest first. */
export const openedProjects = persisted<string[]>("zeabur.projects.opened", z.array(z.string()), [])

export function rememberProject(name: string) {
  openedProjects.set([name, ...openedProjects.get().filter((n) => n !== name)].slice(0, 12))
}

/** The finished restores whose steps the person put away. */
export const hiddenRestores = persisted<string[]>("zeabur.restores.hidden", z.array(z.string()), [])

export function hideRestore(key: string) {
  hiddenRestores.set([key, ...hiddenRestores.get().filter((k) => k !== key)].slice(0, 100))
}

const projectViews = new Map<string, ReturnType<typeof viewStore>>()
const viewStore = (project: string) =>
  persisted(`zeabur.project.view.${project}`, z.optional(z.enum(["map", "list"])), undefined)

/** The view last chosen for a project, map or list; absent until the person picks one there. */
export const projectView = {
  get: (project: string) => projectViewStore(project).get(),
  set: (project: string, view: "map" | "list") => projectViewStore(project).set(view),
}

function projectViewStore(project: string) {
  let found = projectViews.get(project)
  if (!found) {
    found = viewStore(project)
    projectViews.set(project, found)
  }
  return found
}

const recents = z.array(
  z.object({ id: z.string(), label: z.string(), hint: z.string(), href: z.string() }),
)

export type Recent = z.output<typeof recents>[number]

export const recent = persisted<Recent[]>("zeabur.recent", recents, [])

export function remember(item: Recent) {
  recent.set([item, ...recent.get().filter((r) => r.id !== item.id)].slice(0, 5))
}

// Pinned kinds, as `<group>/<resource>`.
export const pinnedKinds = persisted<string[]>("zeabur.objects.pinned", z.array(z.string()), [])

export function togglePinnedKind(key: string) {
  const current = pinnedKinds.get()
  pinnedKinds.set(current.includes(key) ? current.filter((k) => k !== key) : [...current, key])
}

export interface Viewport {
  x: number
  y: number
  k: number
}

const viewports = new Map<string, Viewport>()

export const canvasViewport = {
  get: (project: string) => viewports.get(project),
  set: (project: string, view: Viewport) => void viewports.set(project, view),
}

/** The time zone the person reads times in: the browser's, or UTC as kubectl and most logs print
 * them. */
export const timeZoneChoice = persisted<"browser" | "utc">(
  "zeabur.timeZone",
  z.enum(["browser", "utc"]),
  "browser",
)

/** The `timeZone` of `Intl.DateTimeFormat` for a choice; `undefined` is the browser's. */
export const zoneOf = (choice: "browser" | "utc"): string | undefined =>
  choice === "utc" ? "UTC" : undefined

export const shownZone = (): string | undefined => zoneOf(timeZoneChoice.get())
