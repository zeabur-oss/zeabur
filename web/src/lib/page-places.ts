// The places on a service's, database's and object store's page: tabs, their views and the parts
// of Settings.

/** A service's tabs, in their order. */
export const serviceTabs = [
  "overview",
  "logs",
  "deployments",
  "usage",
  "networking",
  "variables",
  "files",
  "settings",
] as const
export type ServiceTab = (typeof serviceTabs)[number]

/** Second views of a tab, in `?mode=`: what security checks found, and the YAML of a service for
 * people who know Kubernetes, which leads to the Objects page. */
const serviceModes = { findings: "overview", yaml: "settings" } as const
export type ServiceMode = keyof typeof serviceModes
export const modeIn = (tab: ServiceTab = "overview", mode?: ServiceMode | "events") =>
  mode && mode !== "events" && serviceModes[mode] === tab ? mode : undefined

/** The parts of Settings, each an anchor. */
const settingsParts = [
  "display-name",
  "build",
  "images",
  "updates",
  "schedule",
  "storage",
  "compute",
  "health-checks",
  "security",
  "tasks",
] as const
export type SettingsPart = (typeof settingsParts)[number]

/** The parts a pending edit can belong to. */
export type DraftPart = "variables" | "networking" | SettingsPart

/** A place on a service's page: a tab, the events on Logs, a view, or a part of Settings. */
export type ServicePlace = ServiceTab | "events" | ServiceMode | SettingsPart

/** Where a place is: the tab, its view, and the part of Settings (the hash). */
export function servicePlace(place?: ServicePlace): {
  tab?: ServiceTab
  source?: "events"
  mode?: ServiceMode
  hash?: SettingsPart
} {
  switch (place) {
    case undefined:
    case "overview":
      return {}
    case "findings":
      return { mode: place }
    case "events":
      return { tab: "logs", source: place }
    case "yaml":
      return { tab: "settings", mode: place }
    case "display-name":
    case "build":
    case "images":
    case "updates":
    case "schedule":
    case "storage":
    case "compute":
    case "health-checks":
    case "security":
    case "tasks":
      return { tab: "settings", hash: place }
    default:
      return { tab: place }
  }
}

/** A database's tabs, in their order. */
export const databaseTabs = [
  "overview",
  "logs",
  "connection",
  "backups",
  "files",
  "settings",
] as const
export type DatabaseTab = (typeof databaseTabs)[number]

export const objectStorageTabs = ["overview", "logs", "connection", "files", "settings"] as const
export type ObjectStorageTab = (typeof objectStorageTabs)[number]

/** The tabs that show one replica. */
export const keepsPod = (tab: string | undefined) => tab === "logs" || tab === "files"

/** The search of a page with a service's tabs once `next` is open: the pod stays on the tabs that
 * show one. */
export const tabSearch =
  <Tab extends string>(next: Tab) =>
  (previous: { pod?: string }) => ({
    tab: next === "overview" ? undefined : next,
    pod: keepsPod(next) ? previous.pod : undefined,
  })

export const sourceSearch =
  (source?: "events") =>
  <S extends object>(previous: S) => ({ ...previous, source })

export const podSearch =
  (pod?: string) =>
  <S extends { pod?: string }>(search: S) => ({
    ...search,
    pod: pod || undefined,
    previous: undefined,
    container: undefined,
  })

export const previousSearch =
  (on?: boolean) =>
  <S extends object>(search: S) => ({ ...search, previous: on })
